//! The running war: the world behind a lock, the 20 Hz step, the 1 Hz meter, one task per troop,
//! and one task per viewer.

use std::collections::HashMap;
use std::f64::consts::TAU;
use std::net::IpAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::{Duration, Instant};

use axum::extract::ws::{CloseFrame, Message, WebSocket, close_code};
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use tokio::sync::{Notify, mpsc, watch};
use tokio::time::{MissedTickBehavior, timeout};

use super::battle::Clock;
use super::bots::BOT_WANDER_TIME;
use super::engine::{NotAdded, Sides, TICK_RATE, World};
use super::peer::count;
use super::view::View;
use super::{
    Battle, Faction, LinkMessage, Map, Meter, PROTOCOL_VERSION, ServerMessage, Troop, ViewerMessage, arena_for,
    decode_link_tick, encode_frame, encode_minimap,
};

/// A socket's message budget is a bucket of `MESSAGE_BURST` messages that refills at
/// `MESSAGES_PER_SECOND`, well above the client's 10 views a second.
const MESSAGES_PER_SECOND: f64 = 60.0;
const MESSAGE_BURST: f64 = 200.0;
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
const HELLO_TIMEOUT: Duration = Duration::from_secs(5);
const PING_INTERVAL: Duration = Duration::from_secs(1);
/// How many frames a second a viewer gets; the battlefield steps at `TICK_RATE`.
const FRAME_RATE: u32 = 10;
/// A link peer this many messages behind loses the link, and the reconnect resynchronizes it.
const LINK_BACKLOG: usize = 64;
/// The shortest window a CPU reading covers. Over a few milliseconds, a burst of work elsewhere in
/// the process reads as several CPUs' worth.
const MIN_CPU_WINDOW: Duration = Duration::from_millis(100);
/// The compiler that built this binary, such as `rust1.100.1`, recorded by build.rs.
const RUNTIME: &str = concat!("rust", env!("RUSTC_VERSION"));

/// How the war is sized.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// The troops Crustaceanz always keeps alive.
    pub base_troops: usize,
    /// The cap on troops alive at once; viewers add reinforcements up to it.
    pub max_troops: usize,
    /// The viewer sockets one IP address may hold at once.
    pub max_per_address: usize,
    /// The viewer sockets open at once.
    pub max_viewers: usize,
}

/// Why `admit` refused a viewer socket.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    #[error("the address holds too many sockets")]
    Address,
    #[error("the server holds all the viewers it can")]
    Viewers,
}

#[derive(Debug, Default)]
struct Sockets {
    total: usize,
    by_address: HashMap<IpAddr, usize>,
}

#[derive(Debug)]
struct Readings {
    measured_at: Instant,
    cpu: Duration,
    latest: Option<Meter>,
    battle: Option<Battle>,
    /// The minimap and the battle message viewers get once a second.
    summary: Arc<[Message]>,
}

/// The live link session: its outbox, and the signal that ends its task.
#[derive(Debug)]
struct Link {
    session: u64,
    out: mpsc::Sender<Message>,
    stop: Arc<Notify>,
}

/// The Crustaceanz side of the war, registered as a singleton.
#[derive(Debug)]
pub struct Game {
    world: RwLock<World>,
    ticks: watch::Sender<u32>,
    limits: Limits,
    sockets: Mutex<Sockets>,
    steps: AtomicU64,
    step_nanos: AtomicU64,
    bytes: AtomicU64,
    readings: Mutex<Readings>,
    link: Mutex<Option<Link>>,
    sessions: AtomicU64,
}

impl Game {
    /// Builds the battlefield from the shared map. Troops arrive on the first step.
    ///
    /// # Errors
    ///
    /// Returns an error when `protocol/map.json` does not parse.
    pub fn new(limits: Limits, clock: Clock) -> serde_json::Result<Self> {
        let sides = Sides {
            base: limits.base_troops,
            max: limits.max_troops,
        };

        Ok(Self {
            world: RwLock::new(World::new(Map::load(arena_for(clock.hour()))?, sides, clock)),
            ticks: watch::channel(0).0,
            limits,
            sockets: Mutex::default(),
            steps: AtomicU64::new(0),
            step_nanos: AtomicU64::new(0),
            bytes: AtomicU64::new(0),
            readings: Mutex::new(Readings {
                measured_at: Instant::now(),
                cpu: process_cpu_time(),
                latest: None,
                battle: None,
                summary: Arc::new([]),
            }),
            link: Mutex::default(),
            sessions: AtomicU64::new(0),
        })
    }

    fn read(&self) -> RwLockReadGuard<'_, World> {
        self.world.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn write(&self) -> RwLockWriteGuard<'_, World> {
        self.world.write().unwrap_or_else(PoisonError::into_inner)
    }

    fn readings(&self) -> std::sync::MutexGuard<'_, Readings> {
        self.readings.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Moves the battlefield forward by the time since the previous step, starting the next battle
    /// on the hour, then starts a task for each new troop and wakes every troop and viewer.
    pub fn step(self: &Arc<Self>) {
        let started = Instant::now();
        let meter = self.meter().unwrap_or_default();
        let (spawned, tick, messages) = {
            let mut world = self.write();
            let dt = world.stepped_at.map_or(1.0 / f64::from(TICK_RATE), |at| {
                started.duration_since(at).as_secs_f64()
            });
            world.stepped_at = Some(started);

            let mut messages = Vec::new();
            if let Some(stats) = world.next_battle(meter)
                && let Ok(text) = serde_json::to_string(&LinkMessage::Stats(Box::new(stats)))
            {
                messages.push(Message::text(text));
            }
            let spawned = world.advance(dt);
            if world.linked() {
                messages.push(Message::binary(world.tick_message()));
            }
            (spawned, world.tick, messages)
        };
        for message in messages {
            self.send_link(message);
        }
        for id in spawned {
            laravel::task::spawn(Arc::clone(self).run_bot(id));
        }
        self.ticks.send_replace(tick);

        self.steps.fetch_add(1, Ordering::Relaxed);
        let took = u64::try_from(started.elapsed().as_nanos()).unwrap_or(u64::MAX);
        self.step_nanos.fetch_add(took, Ordering::Relaxed);
    }

    /// Adds a troop to Crustaceanz for a viewer at `address` and starts its task.
    ///
    /// # Errors
    ///
    /// Returns why no troop was added: the address added one of the class within the class's wait,
    /// the side is at its cap, or it has its most Heavies.
    pub fn reinforce(self: &Arc<Self>, address: IpAddr, class: u8) -> Result<Troop, NotAdded> {
        let troop = self.write().reinforce(address, class)?;
        laravel::task::spawn(Arc::clone(self).run_bot(troop.id));

        Ok(troop)
    }

    /// Refreshes the meter, tells the peer our totals, and builds the battle so far for viewers
    /// and `GET /stats`. A tick runs it once a second.
    ///
    /// # Errors
    ///
    /// Returns an error when the messages cannot be encoded.
    pub fn measure(&self) -> serde_json::Result<()> {
        let now = Instant::now();
        let cpu = process_cpu_time();
        let (measured_at, last_cpu) = {
            let readings = self.readings();
            (readings.measured_at, readings.cpu)
        };
        let steps = self.steps.swap(0, Ordering::Relaxed);
        let step_nanos = self.step_nanos.swap(0, Ordering::Relaxed);
        let window = now.duration_since(measured_at);
        let elapsed = window.as_secs_f64().max(0.001);

        let mut meter = Meter {
            runtime: RUNTIME.to_owned(),
            rss_bytes: resident_bytes(),
            cpu_percent: 0.0,
            step_micros: 0.0,
            tasks: tokio::runtime::Handle::try_current().map_or(0, |handle| handle.metrics().num_alive_tasks() as u64),
            bytes_per_second: (self.bytes.swap(0, Ordering::Relaxed) as f64 / elapsed) as u64,
            troops: 0,
            viewers: 0,
        };
        if window >= MIN_CPU_WINDOW {
            meter.cpu_percent = 100.0 * cpu.saturating_sub(last_cpu).as_secs_f64() / window.as_secs_f64();
        }
        if steps > 0 {
            meter.step_micros = step_nanos as f64 / steps as f64 / 1000.0;
        }

        let (battle, minimap, link_stats) = {
            let mut world = self.write();
            meter.troops = count(world.alive());
            meter.viewers = count(world.viewers);
            world.battle.sample(&meter);
            if world.linked()
                && let Some(rtt) = world.peer.rtt_millis
            {
                world.battle.rtt_sum += rtt;
                world.battle.rtt_samples += 1;
            }
            world.check_veterans();
            let link_stats = world.linked().then(|| world.link_stats(false, meter.clone()));
            let battle = world.merged(Some(meter.clone()));
            world.battle.ace_id = battle.ace.as_ref().map_or(0, |ace| ace.id);
            world.battle.veteran_id = battle.veteran.as_ref().map_or(0, |veteran| veteran.id);
            let mut minimap = Vec::new();
            encode_minimap(&mut minimap, &world.dots());
            (battle, minimap, link_stats)
        };
        if let Some(stats) = link_stats {
            self.send_link(Message::text(serde_json::to_string(&LinkMessage::Stats(Box::new(
                stats,
            )))?));
        }
        let message = serde_json::to_string(&ServerMessage::Battle(Box::new(battle.clone())))?;

        let mut readings = self.readings();
        readings.measured_at = now;
        readings.cpu = cpu;
        readings.latest = Some(meter);
        readings.battle = Some(battle);
        readings.summary = Arc::new([Message::binary(minimap), Message::text(message)]);

        Ok(())
    }

    /// The cap on Crustaceanz troops alive at once.
    pub fn max_troops(&self) -> usize {
        self.limits.max_troops
    }

    /// The latest measurement.
    pub fn meter(&self) -> Option<Meter> {
        self.readings().latest.clone()
    }

    /// The battle so far for `GET /stats`, as of the latest measure.
    pub fn stats(&self) -> Battle {
        if let Some(battle) = self.readings().battle.clone() {
            return battle;
        }

        self.read().merged(None)
    }

    fn summary(&self) -> Arc<[Message]> {
        Arc::clone(&self.readings().summary)
    }

    /// Reserves a viewer socket for `address`, so one visitor can't fill the server alone.
    /// Dropping the seat frees it.
    ///
    /// # Errors
    ///
    /// Returns why the socket is refused: the address holds its share, or the server is full.
    pub fn admit(self: &Arc<Self>, address: IpAddr) -> Result<Seat, Refused> {
        let mut sockets = self.sockets.lock().unwrap_or_else(PoisonError::into_inner);
        if sockets.by_address.get(&address).copied().unwrap_or(0) >= self.limits.max_per_address {
            return Err(Refused::Address);
        }
        if sockets.total >= self.limits.max_viewers {
            return Err(Refused::Viewers);
        }
        *sockets.by_address.entry(address).or_default() += 1;
        sockets.total += 1;

        Ok(Seat {
            game: Arc::clone(self),
            address,
        })
    }

    /// Streams the battle to one watch page over `socket` until it disconnects: a frame of its view
    /// every other step, and the minimap and the battle once a second. This task reads the
    /// viewer's `view` messages too, so it is the socket's only writer.
    pub async fn serve(self: Arc<Self>, mut socket: WebSocket) {
        let welcome = ServerMessage::Welcome {
            protocol: PROTOCOL_VERSION,
            server: Faction::Crustaceanz,
            arena: self.read().map.arena.clone(),
        };
        if !self.send_text(&mut socket, &welcome).await {
            return;
        }

        let _watching = Watching::new(&self);
        let mut view = self.read().start_view();
        let mut ticks = self.ticks.subscribe();
        let mut summary = tokio::time::interval(Duration::from_secs(1));
        summary.set_missed_tick_behavior(MissedTickBehavior::Skip);
        summary.reset();
        let mut budget = Budget::full(Instant::now());

        loop {
            tokio::select! {
                message = socket.recv() => {
                    if matches!(message, Some(Ok(Message::Binary(_) | Message::Text(_)))) && !budget.spend(Instant::now()) {
                        return close(socket, close_code::POLICY, "slow down").await;
                    }
                    match message {
                        Some(Ok(Message::Text(text))) => {
                            if let Ok(ViewerMessage::View { x, y, w, h }) = serde_json::from_str(&text) {
                                view = View { x, y, w, h };
                            }
                        }
                        Some(Ok(Message::Close(_))) => return flush_close(socket).await,
                        Some(Ok(_)) => {}
                        _ => return,
                    }
                },
                changed = ticks.changed() => {
                    if changed.is_err() {
                        return;
                    }
                    if !ticks.borrow_and_update().is_multiple_of(TICK_RATE / FRAME_RATE) {
                        continue;
                    }
                    let mut frame = Vec::new();
                    encode_frame(&mut frame, &self.read().view(view));
                    if !self.send(&mut socket, Message::binary(frame)).await {
                        return;
                    }
                },
                _ = summary.tick() => {
                    for message in self.summary().iter() {
                        if !self.send(&mut socket, message.clone()).await {
                            return;
                        }
                    }
                },
            }
        }
    }

    /// Runs a link session with the Gopherz server over `socket` until either side drops it. A new
    /// session replaces the old one. The writer relays what the step queues and pings once a second
    /// to time the link, and the reader applies the peer's messages, so a slow write never holds up
    /// reading.
    pub async fn attach(self: Arc<Self>, mut socket: WebSocket) {
        let hello = LinkMessage::Hello {
            protocol: PROTOCOL_VERSION,
            faction: Faction::Crustaceanz,
        };
        let Ok(hello) = serde_json::to_string(&hello) else {
            return;
        };
        if !send_within(&mut socket, Message::text(hello)).await || !read_hello(&mut socket).await {
            return;
        }

        let (session, queued, stop) = self.open_link();
        tracing::info!(session, "arena link up");
        let (mut sink, stream) = socket.split();
        let ended = tokio::select! {
            () = write_link(&mut sink, queued) => None,
            ended = self.read_link(session, stream) => ended,
            () = stop.notified() => None,
        };
        if let Some(reason) = ended {
            let frame = CloseFrame {
                code: close_code::UNSUPPORTED,
                reason: reason.into(),
            };
            let _ = timeout(WRITE_TIMEOUT, sink.send(Message::Close(Some(frame)))).await;
        }

        self.close_link(session);
        tracing::info!(session, "arena link down");
    }

    /// Starts a session in the world and publishes its outbox in one step, ending any other.
    fn open_link(&self) -> (u64, mpsc::Receiver<Message>, Arc<Notify>) {
        let session = self.sessions.fetch_add(1, Ordering::Relaxed);
        let (out, queued) = mpsc::channel(LINK_BACKLOG);
        let stop = Arc::new(Notify::new());
        let mut link = self.link.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(old) = link.take() {
            old.stop.notify_one();
        }
        self.write().open(session);
        *link = Some(Link {
            session,
            out,
            stop: Arc::clone(&stop),
        });

        (session, queued, stop)
    }

    /// Ends `session` and its task if it is still the live one.
    fn close_link(&self, session: u64) {
        let mut link = self.link.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(current) = link.take_if(|current| current.session == session) {
            current.stop.notify_one();
        }
        drop(link);
        self.write().close_link(session);
    }

    /// Applies the peer's messages until the link drops. Returns why it closes the link itself.
    async fn read_link(&self, session: u64, mut stream: SplitStream<WebSocket>) -> Option<&'static str> {
        let started = Instant::now();
        while let Some(Ok(message)) = stream.next().await {
            let mut world = self.write();
            // A session that was replaced or fell behind must not touch the next one's state.
            if world.peer.session != Some(session) {
                return None;
            }
            match message {
                Message::Binary(data) => match decode_link_tick(&data) {
                    Ok(tick) => world.receive(tick),
                    Err(_) => return Some("malformed tick"),
                },
                Message::Text(text) => {
                    if let Ok(LinkMessage::Stats(stats)) = serde_json::from_str::<LinkMessage>(&text) {
                        world.peer_stats(*stats);
                    }
                }
                Message::Pong(payload) => {
                    if let Some(sent) = ping_time(&payload) {
                        let rtt = started.elapsed().saturating_sub(sent);
                        world.peer.rtt_millis = Some(rtt.as_secs_f64() * 1000.0);
                    }
                }
                Message::Close(_) => return None,
                Message::Ping(_) => {}
            }
        }

        None
    }

    /// Hands a message to the live link session without waiting. A peer too far behind loses the link.
    fn send_link(&self, message: Message) {
        let session = {
            let link = self.link.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(current) = link.as_ref() else {
                return;
            };
            if current.out.try_send(message).is_ok() {
                return;
            }
            current.session
        };
        self.close_link(session);
    }

    /// A troop's task: after every step it picks a target, then walks and shoots. It ends when the
    /// troop dies or the battle ends.
    async fn run_bot(self: Arc<Self>, id: u32) {
        let mut ticks = self.ticks.subscribe();
        let mut heading = fastrand::f64() * TAU;
        let mut turn_at = 0.0;

        while ticks.changed().await.is_ok() {
            let world = self.read();
            let Some(bot) = world.troops.get(&id).filter(|troop| troop.alive) else {
                return;
            };
            let (mut input, wander) = world.decide(bot);
            if wander {
                if world.now >= turn_at || world.blocked_ahead(bot, heading) {
                    heading = world.free_heading(bot, input.move_angle);
                    turn_at = world.now + BOT_WANDER_TIME * (0.5 + fastrand::f64());
                }
                (input.move_angle, input.aim_angle) = (heading, heading);
            }
            bot.controls.set(input);
        }
    }

    /// Sends one message, counting its bytes for the meter. A browser that stops reading for
    /// `WRITE_TIMEOUT` loses its socket.
    async fn send(&self, socket: &mut WebSocket, message: Message) -> bool {
        let size = match &message {
            Message::Binary(data) => data.len(),
            Message::Text(text) => text.len(),
            _ => 0,
        };
        if !matches!(timeout(WRITE_TIMEOUT, socket.send(message)).await, Ok(Ok(()))) {
            return false;
        }
        self.bytes.fetch_add(size as u64, Ordering::Relaxed);

        true
    }

    async fn send_text(&self, socket: &mut WebSocket, message: &ServerMessage) -> bool {
        match serde_json::to_string(message) {
            Ok(text) => self.send(socket, Message::text(text)).await,
            Err(_) => false,
        }
    }
}

/// A viewer socket slot held by one IP address, freed on drop.
#[derive(Debug)]
pub struct Seat {
    game: Arc<Game>,
    address: IpAddr,
}

impl Drop for Seat {
    fn drop(&mut self) {
        let mut sockets = self.game.sockets.lock().unwrap_or_else(PoisonError::into_inner);
        sockets.total = sockets.total.saturating_sub(1);
        if let Some(held) = sockets.by_address.get_mut(&self.address) {
            *held -= 1;
            if *held == 0 {
                sockets.by_address.remove(&self.address);
            }
        }
    }
}

/// Counts one watch page in the world's viewers while it streams.
struct Watching(Arc<Game>);

impl Watching {
    fn new(game: &Arc<Game>) -> Self {
        game.write().viewers += 1;
        Self(Arc::clone(game))
    }
}

impl Drop for Watching {
    fn drop(&mut self) {
        let mut world = self.0.write();
        world.viewers = world.viewers.saturating_sub(1);
    }
}

/// Reads the Gopherz server's `hello`, which must arrive first, closing the link when it doesn't.
async fn read_hello(socket: &mut WebSocket) -> bool {
    let hello = match timeout(HELLO_TIMEOUT, socket.recv()).await {
        Ok(Some(Ok(Message::Text(text)))) => serde_json::from_str::<LinkMessage>(&text).ok(),
        Ok(Some(Ok(_))) => None,
        Ok(_) => return false,
        Err(_) => {
            close_ref(socket, close_code::POLICY, "send hello within 5 seconds").await;
            return false;
        }
    };
    let expected = LinkMessage::Hello {
        protocol: PROTOCOL_VERSION,
        faction: Faction::Gopherz,
    };
    if hello.as_ref() != Some(&expected) {
        close_ref(socket, close_code::POLICY, "hello from Gopherz first").await;
        return false;
    }

    true
}

async fn send_within(socket: &mut WebSocket, message: Message) -> bool {
    matches!(timeout(WRITE_TIMEOUT, socket.send(message)).await, Ok(Ok(())))
}

/// Writes what the step queues and pings once a second until a write fails or the outbox closes.
/// Each ping carries the time it was sent since the writer started, so its pong times itself.
async fn write_link(sink: &mut SplitSink<WebSocket, Message>, mut queued: mpsc::Receiver<Message>) {
    let started = Instant::now();
    let mut pings = tokio::time::interval(PING_INTERVAL);
    pings.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        let message = tokio::select! {
            message = queued.recv() => match message {
                Some(message) => message,
                None => return,
            },
            _ = pings.tick() => {
                let sent = u64::try_from(started.elapsed().as_nanos()).unwrap_or(u64::MAX);
                Message::Ping(sent.to_le_bytes().to_vec().into())
            },
        };
        if !matches!(timeout(WRITE_TIMEOUT, sink.send(message)).await, Ok(Ok(()))) {
            return;
        }
    }
}

/// When a pong's ping was sent, as written by `write_link`.
fn ping_time(payload: &[u8]) -> Option<Duration> {
    Some(Duration::from_nanos(u64::from_le_bytes(payload.try_into().ok()?)))
}

/// A viewer socket's message budget, as `MESSAGE_BURST` describes.
pub(super) struct Budget {
    left: f64,
    filled: Instant,
}

impl Budget {
    pub(super) fn full(now: Instant) -> Self {
        Self {
            left: MESSAGE_BURST,
            filled: now,
        }
    }

    /// Spends one message at `now`, refilling first for the time since the last one. False, spending
    /// nothing, when the budget is empty.
    pub(super) fn spend(&mut self, now: Instant) -> bool {
        self.left = (self.left + (now - self.filled).as_secs_f64() * MESSAGES_PER_SECOND).min(MESSAGE_BURST);
        self.filled = now;
        if self.left < 1.0 {
            return false;
        }
        self.left -= 1.0;

        true
    }
}

async fn close(mut socket: WebSocket, code: u16, reason: &'static str) {
    close_ref(&mut socket, code, reason).await;
}

async fn close_ref(socket: &mut WebSocket, code: u16, reason: &'static str) {
    let frame = CloseFrame {
        code,
        reason: reason.into(),
    };
    let _ = timeout(WRITE_TIMEOUT, socket.send(Message::Close(Some(frame)))).await;
}

async fn flush_close(mut socket: WebSocket) {
    let _ = socket.recv().await;
}

/// The process's user and system CPU time, from `getrusage`, the same source the Gopherz meter reads.
fn process_cpu_time() -> Duration {
    // SAFETY: `rusage` is plain integers, so all zeroes is a valid value for getrusage to overwrite.
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    // SAFETY: `usage` is a valid, writable rusage for the duration of the call.
    if unsafe { libc::getrusage(libc::RUSAGE_SELF, &raw mut usage) } != 0 {
        return Duration::ZERO;
    }
    let time = |t: libc::timeval| {
        Duration::from_secs(u64::try_from(t.tv_sec).unwrap_or(0))
            + Duration::from_micros(u64::try_from(t.tv_usec).unwrap_or(0))
    };

    time(usage.ru_utime) + time(usage.ru_stime)
}

/// The process's resident memory, from Linux's /proc/self/statm in pages of the real page size.
fn resident_bytes() -> u64 {
    let pages = std::fs::read_to_string("/proc/self/statm")
        .ok()
        .and_then(|statm| statm.split_whitespace().nth(1)?.parse::<u64>().ok())
        .unwrap_or(0);
    // SAFETY: sysconf only reads a system constant.
    let page_size = u64::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).unwrap_or(4096);

    pages * page_size
}
