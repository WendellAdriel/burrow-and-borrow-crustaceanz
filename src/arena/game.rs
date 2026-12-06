//! The running arena: the world behind a lock, the 20 Hz step, the 1 Hz meter, bot tasks, and one
//! task per connected player.

use std::collections::HashMap;
use std::f64::consts::TAU;
use std::net::IpAddr;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::{Duration, Instant};

use axum::extract::ws::{CloseFrame, Message, WebSocket, close_code};
use tokio::sync::watch;
use tokio::time::timeout;

use super::bots::BOT_WANDER_TIME;
use super::engine::{TICK_RATE, World};
use super::{ClientMessage, Faction, Map, Meter, PROTOCOL_VERSION, ServerMessage, decode_input, encode_frame};

const JOIN_TIMEOUT: Duration = Duration::from_secs(5);
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
/// The shortest window a CPU reading covers. Over a few milliseconds, a burst of work elsewhere in
/// the process reads as several CPUs' worth.
const MIN_CPU_WINDOW: Duration = Duration::from_millis(100);
/// The compiler that built this binary, such as `rust1.100.1`, recorded by build.rs.
const RUNTIME: &str = concat!("rust", env!("RUSTC_VERSION"));

/// How the arena is sized.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// The headcount bots keep Crustaceanz at; each human replaces one bot.
    pub bots_per_side: usize,
    /// The humans connected at once.
    pub max_players: usize,
    /// The sockets one IP address may hold at once.
    pub max_per_address: usize,
}

#[derive(Debug)]
struct Readings {
    measured_at: Instant,
    cpu: Duration,
    latest: Option<Meter>,
    messages: Arc<[String]>,
}

/// The Crustaceanz side of the shared arena, registered as a singleton.
#[derive(Debug)]
pub struct Game {
    world: RwLock<World>,
    ticks: watch::Sender<u32>,
    limits: Limits,
    humans: AtomicUsize,
    sockets: Mutex<HashMap<IpAddr, usize>>,
    steps: AtomicU64,
    step_nanos: AtomicU64,
    bytes: AtomicU64,
    readings: Mutex<Readings>,
}

impl Game {
    /// Builds the arena from the shared map. Bots arrive on the first step.
    ///
    /// # Errors
    ///
    /// Returns an error when `protocol/map.json` does not parse.
    pub fn new(limits: Limits) -> serde_json::Result<Self> {
        Ok(Self {
            world: RwLock::new(World::new(Map::load()?, limits.bots_per_side)),
            ticks: watch::channel(0).0,
            limits,
            humans: AtomicUsize::new(0),
            sockets: Mutex::default(),
            steps: AtomicU64::new(0),
            step_nanos: AtomicU64::new(0),
            bytes: AtomicU64::new(0),
            readings: Mutex::new(Readings {
                measured_at: Instant::now(),
                cpu: process_cpu_time(),
                latest: None,
                messages: Arc::new([]),
            }),
        })
    }

    fn read(&self) -> RwLockReadGuard<'_, World> {
        self.world.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn write(&self) -> RwLockWriteGuard<'_, World> {
        self.world.write().unwrap_or_else(PoisonError::into_inner)
    }

    /// Moves the world forward by the time since the previous step, starts a task for each new
    /// bot, then wakes every player's and bot's task.
    pub fn step(self: &Arc<Self>) {
        let started = Instant::now();
        let (spawned, tick) = {
            let mut world = self.write();
            let dt = world.stepped_at.map_or(1.0 / f64::from(TICK_RATE), |at| {
                started.duration_since(at).as_secs_f64()
            });
            world.stepped_at = Some(started);
            (world.advance(dt), world.tick)
        };
        for id in spawned {
            laravel::task::spawn(Arc::clone(self).run_bot(id));
        }
        self.ticks.send_replace(tick);

        self.steps.fetch_add(1, Ordering::Relaxed);
        let took = u64::try_from(started.elapsed().as_nanos()).unwrap_or(u64::MAX);
        self.step_nanos.fetch_add(took, Ordering::Relaxed);
    }

    /// Refreshes the meter and the scores. A tick runs it once a second.
    ///
    /// # Errors
    ///
    /// Returns an error when the messages cannot be encoded.
    pub fn measure(&self) -> serde_json::Result<()> {
        let now = Instant::now();
        let cpu = process_cpu_time();
        let steps = self.steps.swap(0, Ordering::Relaxed);
        let step_nanos = self.step_nanos.swap(0, Ordering::Relaxed);
        let mut readings = self.readings.lock().unwrap_or_else(PoisonError::into_inner);
        let window = now.duration_since(readings.measured_at);
        let elapsed = window.as_secs_f64().max(0.001);

        let mut meter = Meter {
            runtime: RUNTIME.to_owned(),
            rss_bytes: resident_bytes(),
            cpu_percent: 0.0,
            step_micros: 0.0,
            tasks: tokio::runtime::Handle::try_current().map_or(0, |handle| handle.metrics().num_alive_tasks() as u64),
            bytes_per_second: (self.bytes.swap(0, Ordering::Relaxed) as f64 / elapsed) as u64,
            players: 0,
        };
        if window >= MIN_CPU_WINDOW {
            meter.cpu_percent = 100.0 * cpu.saturating_sub(readings.cpu).as_secs_f64() / window.as_secs_f64();
        }
        if steps > 0 {
            meter.step_micros = step_nanos as f64 / steps as f64 / 1000.0;
        }
        let scores = self.read().scores(&mut meter);

        let meter_message = ServerMessage::Meter {
            gopherz: None,
            crustaceanz: Some(meter.clone()),
            link_rtt_millis: None,
        };
        readings.messages = Arc::new([serde_json::to_string(&meter_message)?, serde_json::to_string(&scores)?]);
        readings.measured_at = now;
        readings.cpu = cpu;
        readings.latest = Some(meter);

        Ok(())
    }

    /// The latest measurement.
    pub fn meter(&self) -> Option<Meter> {
        self.readings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .latest
            .clone()
    }

    fn meter_messages(&self) -> Arc<[String]> {
        Arc::clone(&self.readings.lock().unwrap_or_else(PoisonError::into_inner).messages)
    }

    /// Reserves one of `address`'s sockets, so one visitor can't fill the arena alone. Returns
    /// `None` when the address already holds its share; dropping the seat frees it.
    pub fn admit(self: &Arc<Self>, address: IpAddr) -> Option<Seat> {
        let mut sockets = self.sockets.lock().unwrap_or_else(PoisonError::into_inner);
        let held = sockets.entry(address).or_default();
        if *held >= self.limits.max_per_address {
            return None;
        }
        *held += 1;

        Some(Seat {
            game: Arc::clone(self),
            address,
        })
    }

    /// Plays one browser's game over `socket` until it disconnects. This task reads the player's
    /// input and sends a frame after every step, so it is the socket's only writer.
    pub async fn serve(self: Arc<Self>, mut socket: WebSocket) {
        let Some(name) = read_join(&mut socket).await else {
            return;
        };
        let Some(player) = self.join(&name) else {
            close(socket, close_code::AGAIN, "the arena is full, try again soon").await;
            return;
        };
        let (id, controls, name) = {
            let world = self.read();
            let fighter = &world.players[&player.id];
            (fighter.id, Arc::clone(&fighter.controls), fighter.name.clone())
        };

        let welcome = ServerMessage::Welcome {
            protocol: PROTOCOL_VERSION,
            id,
            faction: Faction::Crustaceanz,
            name,
        };
        if !self.send_json(&mut socket, &welcome).await {
            return;
        }

        let mut ticks = self.ticks.subscribe();
        let mut meter = tokio::time::interval(Duration::from_secs(1));
        meter.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        meter.reset();
        let mut was_alive = true;

        loop {
            tokio::select! {
                message = socket.recv() => match message {
                    Some(Ok(Message::Binary(data))) => match decode_input(&data) {
                        Ok(input) => controls.set(input),
                        Err(_) => return close(socket, close_code::UNSUPPORTED, "malformed input").await,
                    },
                    Some(Ok(Message::Close(_))) => return flush_close(socket).await,
                    Some(Ok(_)) => {}
                    _ => return,
                },
                changed = ticks.changed() => {
                    if changed.is_err() {
                        return;
                    }
                    let mut frame = Vec::new();
                    let death = {
                        let world = self.read();
                        let Some(view) = world.view(id) else { return };
                        encode_frame(&mut frame, &view);
                        let me = &world.players[&id];
                        let death = (was_alive && !me.alive).then(|| ServerMessage::Death {
                            killer: me.killer.clone(),
                            killer_faction: me.killer_faction,
                        });
                        was_alive = me.alive;
                        death
                    };
                    if !self.send(&mut socket, Message::binary(frame)).await {
                        return;
                    }
                    if let Some(death) = death && !self.send_json(&mut socket, &death).await {
                        return;
                    }
                },
                _ = meter.tick() => {
                    for message in self.meter_messages().iter() {
                        if !self.send(&mut socket, Message::text(message.as_str())).await {
                            return;
                        }
                    }
                },
            }
        }
    }

    fn join(self: &Arc<Self>, name: &str) -> Option<Player> {
        if self.humans.fetch_add(1, Ordering::Relaxed) >= self.limits.max_players {
            self.humans.fetch_sub(1, Ordering::Relaxed);
            return None;
        }

        Some(Player {
            game: Arc::clone(self),
            id: self.write().join(name),
        })
    }

    /// A bot's task: after every step it picks a target, then walks and shoots.
    async fn run_bot(self: Arc<Self>, id: u32) {
        let mut ticks = self.ticks.subscribe();
        let mut heading = fastrand::f64() * TAU;
        let mut turn_at = 0.0;

        while ticks.changed().await.is_ok() {
            let world = self.read();
            let Some(bot) = world.players.get(&id) else {
                return;
            };
            let (mut input, wander) = world.decide(bot, heading);
            if wander && (world.now >= turn_at || world.blocked_ahead(bot, heading)) {
                heading = world.free_heading(bot, heading);
                turn_at = world.now + BOT_WANDER_TIME * (0.5 + fastrand::f64());
                input.move_angle = heading;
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

    async fn send_json(&self, socket: &mut WebSocket, message: &ServerMessage) -> bool {
        match serde_json::to_string(message) {
            Ok(text) => self.send(socket, Message::text(text)).await,
            Err(_) => false,
        }
    }
}

/// A socket slot held by one IP address, freed on drop.
#[derive(Debug)]
pub struct Seat {
    game: Arc<Game>,
    address: IpAddr,
}

impl Drop for Seat {
    fn drop(&mut self) {
        let mut sockets = self.game.sockets.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(held) = sockets.get_mut(&self.address) {
            *held -= 1;
            if *held == 0 {
                sockets.remove(&self.address);
            }
        }
    }
}

/// A human in the arena, removed on drop.
struct Player {
    game: Arc<Game>,
    id: u32,
}

impl Drop for Player {
    fn drop(&mut self) {
        self.game.write().leave(self.id);
        self.game.humans.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Reads the `join` that must arrive first, closing the socket when it doesn't.
async fn read_join(socket: &mut WebSocket) -> Option<String> {
    let message = match timeout(JOIN_TIMEOUT, socket.recv()).await {
        Ok(Some(Ok(message))) => message,
        Ok(_) => return None,
        Err(_) => {
            close_ref(socket, close_code::POLICY, "send join within 5 seconds").await;
            return None;
        }
    };
    if matches!(message, Message::Close(_)) {
        // Axum queued the Close reply; receiving again flushes it.
        let _ = socket.recv().await;
        return None;
    }

    let join = match &message {
        Message::Text(text) => serde_json::from_str::<ClientMessage>(text).ok(),
        _ => None,
    };
    let Some(ClientMessage::Join { name }) = join else {
        close_ref(socket, close_code::POLICY, "join first").await;
        return None;
    };

    Some(name)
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
