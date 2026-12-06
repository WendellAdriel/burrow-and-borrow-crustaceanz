//! The Crustaceanz side of the arena: this server simulates every Crustacean, human or bot.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::f64::consts::TAU;
use std::time::Instant;

use super::fighter::{Fighter, bot_name, clean_name};
use super::geometry::segment_circle;
use super::messages::{Meters, Stats};
use super::peer::Peer;
use super::{
    Bullet, CRUSTACEAN_BIT, Event, FLAG_HUMAN, FRAME_LINK_UP, Faction, FactionScore, FactionScores, Frame, Leader, Map,
    Meter, Player, PowerUp, PowerUpKind, ServerMessage,
};

// Game rules for v1, shared with the Gopherz server.
pub const TICK_RATE: u32 = 20;

pub(super) const PLAYER_RADIUS: f64 = 20.0;
const PLAYER_SPEED: f64 = 260.0;
pub(super) const MAX_HP: u8 = 100;
const RESPAWN_DELAY: f64 = 3.0;
pub(super) const SPAWN_PROTECTION: f64 = 2.0;

const BULLET_SPEED: f64 = 900.0;
const BULLET_RANGE: f64 = 900.0;
pub(super) const BULLET_DAMAGE: u8 = 20;
const FIRE_INTERVAL: f64 = 0.25;
const RAPID_INTERVAL: f64 = 0.125;

pub(super) const HIT_POINTS: u32 = 1;
pub(super) const KILL_POINTS: u32 = 10;

const SPECIAL_COOLDOWN: f64 = 15.0;
pub(super) const SHIELD_TIME: f64 = 2.0;

pub(super) const POWER_UP_RADIUS: f64 = 15.0;
const POWER_UP_EFFECT: f64 = 8.0;
pub(super) const POWER_UP_RESPAWN: f64 = 20.0;
const SPEED_BOOST: f64 = 1.4;

const TOP_SCORES: usize = 10;

/// Caps one step after a stall at one tick's worth, so nobody moves farther than the thinnest wall
/// (60 units) in a step, even with Speed.
const MAX_STEP: f64 = 1.0 / TICK_RATE as f64;

/// Absorbs float drift when comparing the world clock with a deadline.
pub(super) const TIME_SLACK: f64 = 1e-6;

/// Whether an effect lasting `until` is still on at `now`.
pub(super) fn active(now: f64, until: f64) -> bool {
    now < until - TIME_SLACK
}

pub(super) fn reached(now: f64, deadline: f64) -> bool {
    now >= deadline - TIME_SLACK
}

#[derive(Debug, Clone)]
pub(super) struct Shot {
    /// Unique per server; a Crustacean's bullet carries the Crustacean bit, like its shooter.
    pub(super) id: u32,
    pub(super) shooter: u32,
    pub(super) faction: u8,
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) angle: f64,
    pub(super) traveled: f64,
}

#[derive(Debug, Default)]
pub(super) struct Bullets {
    pub(super) list: Vec<Shot>,
    pub(super) next_id: u32,
}

impl Bullets {
    /// Adds a bullet and returns its ID. Its faction comes from the shooter's ID.
    pub(super) fn spawn(&mut self, shooter: u32, x: f64, y: f64, angle: f64) -> u32 {
        self.next_id = self.next_id.wrapping_add(1) & !CRUSTACEAN_BIT;
        let id = self.next_id | shooter & CRUSTACEAN_BIT;
        self.list.push(Shot {
            id,
            shooter,
            faction: faction_of(shooter),
            x,
            y,
            angle,
            traveled: 0.0,
        });

        id
    }
}

/// A power-up spot. Crustaceanz owns the odd IDs and Gopherz the even ones.
#[derive(Debug, Clone)]
pub(super) struct Spot {
    pub(super) id: u8,
    pub(super) kind: PowerUpKind,
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) waiting: bool,
    pub(super) respawn_at: f64,
}

/// The simulation. It has no clock or tasks of its own: the arena steps it and reads it.
#[derive(Debug)]
pub(super) struct World {
    pub(super) map: Map,
    bots_per_side: usize,
    pub(super) now: f64,
    pub(super) tick: u32,
    pub(super) stepped_at: Option<Instant>,
    pub(super) players: HashMap<u32, Fighter>,
    pub(super) bullets: Bullets,
    pub(super) power_ups: Vec<Spot>,
    pub(super) peer: Peer,
    next_id: u32,
}

impl World {
    pub(super) fn new(map: Map, bots_per_side: usize) -> Self {
        let (power_ups, peer_power_ups) = map
            .power_ups
            .iter()
            .map(|spot| Spot {
                id: spot.id,
                kind: spot.kind,
                x: spot.x,
                y: spot.y,
                waiting: spot.id % 2 == 1,
                respawn_at: 0.0,
            })
            .partition(|spot| spot.id % 2 == 1);

        Self {
            map,
            bots_per_side,
            now: 0.0,
            tick: 0,
            stepped_at: None,
            players: HashMap::new(),
            bullets: Bullets::default(),
            power_ups,
            peer: Peer::new(peer_power_ups),
            next_id: 0,
        }
    }

    /// Adds a human Crustacean at the faction's spawn zone and returns its ID.
    pub(super) fn join(&mut self, name: &str) -> u32 {
        self.add(clean_name(name), false)
    }

    pub(super) fn leave(&mut self, id: u32) {
        self.players.remove(&id);
    }

    /// Runs one step of the simulation and returns the bots it added, which need a task each.
    pub(super) fn advance(&mut self, dt: f64) -> Vec<u32> {
        let dt = dt.min(MAX_STEP);
        self.tick = self.tick.wrapping_add(1);
        self.now += dt;
        let spawned = self.populate();

        let mut events = Vec::new();
        let Self {
            map,
            now,
            players,
            bullets,
            power_ups,
            ..
        } = self;
        for fighter in players.values_mut() {
            update(fighter, map, *now, dt, bullets, power_ups, &mut events);
        }
        for event in events {
            self.emit(event);
        }
        self.claim_peer_power_ups();
        self.move_bullets(dt);

        let mut spawned_power_ups = Vec::new();
        for spot in &mut self.power_ups {
            if !spot.waiting && reached(self.now, spot.respawn_at) {
                spot.waiting = true;
                spawned_power_ups.push(spot.id);
            }
        }
        for power_up_id in spawned_power_ups {
            self.emit(Event::Spawn { power_up_id });
        }

        spawned
    }

    pub(super) fn count(&self, bots: bool) -> usize {
        self.players.values().filter(|fighter| fighter.bot == bots).count()
    }

    /// What player `id` sees: itself first, then everyone else and every bullet nearest first.
    pub(super) fn view(&self, id: u32) -> Option<Frame<&str>> {
        let me = self.players.get(&id)?;
        let distance = |x: f64, y: f64| (x - me.x).hypot(y - me.y);

        let mut players = Vec::with_capacity(self.players.len());
        players.push(me.record(self.now));
        players.extend(
            self.players
                .values()
                .filter(|other| other.id != id && other.alive)
                .map(|other| other.record(self.now)),
        );
        players.extend(
            self.peer
                .players
                .values()
                .filter(|mirror| mirror.hp > 0)
                .map(|mirror| Player {
                    id: mirror.id,
                    x: mirror.x,
                    y: mirror.y,
                    angle: mirror.angle,
                    hp: mirror.hp,
                    flags: mirror.flags,
                    name: mirror.name.as_str(),
                }),
        );
        players[1..].sort_by(|a, b| distance(a.x, a.y).total_cmp(&distance(b.x, b.y)));

        let mut bullets: Vec<Bullet> = self
            .bullets
            .list
            .iter()
            .map(|shot| Bullet {
                x: shot.x,
                y: shot.y,
                angle: shot.angle,
                faction: shot.faction,
            })
            .collect();
        bullets.sort_by(|a, b| distance(a.x, a.y).total_cmp(&distance(b.x, b.y)));

        let power_ups = self
            .power_ups
            .iter()
            .chain(&self.peer.power_ups)
            .filter(|spot| spot.waiting)
            .map(|spot| PowerUp {
                id: spot.id,
                kind: power_up_wire(spot.kind),
                x: spot.x,
                y: spot.y,
            })
            .collect();

        Some(Frame {
            tick: self.tick,
            flags: if self.linked() { FRAME_LINK_UP } else { 0 },
            special: Fighter::tenths(self.now, me.special_ready_at),
            respawn: if me.alive {
                0
            } else {
                Fighter::tenths(self.now, me.respawn_at).max(1)
            },
            score: me.score,
            players,
            bullets,
            power_ups,
        })
    }

    /// Counts both factions and ranks the top scorers across the arena, filling in the meter's
    /// headcount. Returns the scores for players and the stats for `GET /stats`.
    pub(super) fn scores(&self, meter: &mut Meter) -> (ServerMessage, Stats) {
        let mut ours = FactionScore {
            score: 0,
            players: 0,
            humans: 0,
        };
        let mut top = Vec::with_capacity(self.players.len() + self.peer.scores.len());
        for fighter in self.players.values() {
            ours.score += fighter.score;
            ours.players += 1;
            ours.humans += u32::from(!fighter.bot);
            top.push((
                fighter.id,
                Leader {
                    name: self.name_of(fighter.id),
                    faction: Faction::Crustaceanz,
                    score: fighter.score,
                    bot: fighter.bot,
                },
            ));
        }
        meter.players = ours.players;

        let mut theirs = FactionScore {
            score: 0,
            players: 0,
            humans: 0,
        };
        for player in &self.peer.scores {
            theirs.score += player.score;
            theirs.players += 1;
            theirs.humans += u32::from(!player.bot);
            top.push((
                player.id,
                Leader {
                    name: player.name.clone(),
                    faction: Faction::Gopherz,
                    score: player.score,
                    bot: player.bot,
                },
            ));
        }

        top.sort_by_key(|(id, leader)| (Reverse(leader.score), *id));
        let factions = FactionScores {
            gopherz: theirs,
            crustaceanz: ours,
        };
        let stats = Stats {
            link_up: self.linked(),
            link_rtt_millis: self.peer.rtt_millis.filter(|_| self.linked()),
            factions: factions.clone(),
            meters: Meters {
                gopherz: self.peer.meter.clone(),
                crustaceanz: Some(meter.clone()),
            },
        };
        let scores = ServerMessage::Scores {
            factions,
            top: top.into_iter().take(TOP_SCORES).map(|(_, leader)| leader).collect(),
        };

        (scores, stats)
    }

    /// Keeps Crustaceanz at `max(bots_per_side, humans on either side)`: bots join while humans are
    /// few, leave as humans arrive, and match a crowded other side.
    fn populate(&mut self) -> Vec<u32> {
        let humans = self.count(false);
        let want = self.bots_per_side.max(humans).max(self.remote_humans()) - humans;
        let bots = self.count(true);

        if bots > want {
            let extra: Vec<u32> = self
                .players
                .values()
                .filter(|fighter| fighter.bot)
                .map(|fighter| fighter.id)
                .take(bots - want)
                .collect();
            for id in extra {
                self.players.remove(&id);
            }
            return Vec::new();
        }

        (bots..want).map(|_| self.add(String::new(), true)).collect()
    }

    fn add(&mut self, name: String, bot: bool) -> u32 {
        self.next_id += 1;
        let id = self.next_id | CRUSTACEAN_BIT;
        let mut fighter = Fighter::new(id, name, bot);
        respawn(&mut fighter, &self.map, self.now);
        self.players.insert(id, fighter);
        id
    }

    /// Flies every bullet one step. A bullet stops at the first obstacle, at the arena's edge, or
    /// at its range, and this server decides hits on its own Crustaceanz only.
    fn move_bullets(&mut self, dt: f64) {
        let mut shots = std::mem::take(&mut self.bullets.list);
        shots.retain_mut(|shot| {
            let step = (BULLET_SPEED * dt).min(BULLET_RANGE - shot.traveled);
            let (dx, dy) = (shot.angle.cos() * step, shot.angle.sin() * step);
            let stop = self.map.trace(shot.x, shot.y, dx, dy);

            if let Some(victim) = self.target(shot, dx, dy, stop) {
                self.hit(shot, victim);
                return false;
            }
            if stop <= 1.0 {
                return false;
            }

            shot.x += dx;
            shot.y += dy;
            shot.traveled += step;
            shot.traveled < BULLET_RANGE - TIME_SLACK
        });
        self.bullets.list = shots;
    }

    /// The first fighter of the other faction the bullet's path touches before `stop`. Shielded and
    /// protected fighters let bullets pass.
    fn target(&self, shot: &Shot, dx: f64, dy: f64, stop: f64) -> Option<u32> {
        let mut stop = stop.min(1.0);
        let mut victim = None;
        for fighter in self.players.values() {
            if !fighter.alive || faction_of(fighter.id) == shot.faction || fighter.untouchable(self.now) {
                continue;
            }
            let t = segment_circle(shot.x, shot.y, dx, dy, fighter.x, fighter.y, PLAYER_RADIUS);
            if t <= stop {
                (victim, stop) = (Some(fighter.id), t);
            }
        }

        victim
    }

    /// Damages one of our Crustaceanz and tells the shooter's server, which awards the points. A
    /// shooter on this server, only possible in tests, scores here.
    fn hit(&mut self, shot: &Shot, victim: u32) {
        let killer = self.name_of(shot.shooter);
        let now = self.now;
        let Some(fighter) = self.players.get_mut(&victim) else {
            return;
        };
        fighter.hp = fighter.hp.saturating_sub(BULLET_DAMAGE);
        let killed = fighter.hp == 0;
        if killed {
            fighter.alive = false;
            fighter.respawn_at = now + RESPAWN_DELAY;
            fighter.killer = killer;
            fighter.killer_faction = faction_name(shot.faction);
        }

        self.award(shot.shooter, HIT_POINTS);
        self.emit(Event::Hit {
            bullet_id: shot.id,
            shooter_id: shot.shooter,
            victim_id: victim,
        });
        if killed {
            self.award(shot.shooter, KILL_POINTS);
            self.emit(Event::Kill {
                shooter_id: shot.shooter,
                victim_id: victim,
            });
        }
    }

    /// Names a fighter for death notices and scores.
    pub(super) fn name_of(&self, id: u32) -> String {
        match (self.players.get(&id), self.peer.players.get(&id)) {
            (Some(fighter), _) if !fighter.bot => fighter.name.clone(),
            (_, Some(mirror)) if mirror.flags & FLAG_HUMAN != 0 => mirror.name.clone(),
            _ => bot_name(id),
        }
    }
}

/// Respawns, moves, and arms one Crustacean, collecting the events the peer needs.
fn update(
    fighter: &mut Fighter,
    map: &Map,
    now: f64,
    dt: f64,
    bullets: &mut Bullets,
    power_ups: &mut [Spot],
    events: &mut Vec<Event>,
) {
    if !fighter.alive {
        if reached(now, fighter.respawn_at) {
            respawn(fighter, map, now);
        }
        return;
    }

    let input = fighter.controls.get();
    if input.move_power > 0 {
        let mut speed = PLAYER_SPEED * f64::from(input.move_power) / 255.0;
        if active(now, fighter.speed_until) {
            speed *= SPEED_BOOST;
        }
        let (dx, dy) = (input.move_angle.cos() * speed * dt, input.move_angle.sin() * speed * dt);
        (fighter.x, fighter.y) = map.push(fighter.x + dx, fighter.y + dy, PLAYER_RADIUS);
    }
    fighter.angle = input.aim_angle;

    if !fighter.bot {
        pick_up(fighter, now, power_ups, events);
    }
    fire(fighter, now, input.fire, bullets, events);
    if input.special && reached(now, fighter.special_ready_at) {
        fighter.special_ready_at = now + SPECIAL_COOLDOWN;
        fighter.shield_until = now + SHIELD_TIME;
        events.push(Event::Special { player_id: fighter.id });
    }
}

/// Shoots while the trigger is held. Holding it keeps the schedule, so Rapid Fire averages one shot
/// per 125 ms even though ticks come every 50 ms.
fn fire(fighter: &mut Fighter, now: f64, held: bool, bullets: &mut Bullets, events: &mut Vec<Event>) {
    let was_firing = std::mem::replace(&mut fighter.was_firing, held);
    if !held || !reached(now, fighter.next_fire_at) {
        return;
    }

    let interval = if active(now, fighter.rapid_until) {
        RAPID_INTERVAL
    } else {
        FIRE_INTERVAL
    };
    let base = if was_firing { fighter.next_fire_at } else { now };
    fighter.next_fire_at = base + interval;
    let (x, y) = (
        fighter.x + fighter.angle.cos() * PLAYER_RADIUS,
        fighter.y + fighter.angle.sin() * PLAYER_RADIUS,
    );
    let bullet_id = bullets.spawn(fighter.id, x, y, fighter.angle);
    events.push(Event::Bullet {
        bullet_id,
        shooter_id: fighter.id,
        x,
        y,
        angle: fighter.angle,
    });
}

fn pick_up(fighter: &mut Fighter, now: f64, power_ups: &mut [Spot], events: &mut Vec<Event>) {
    for spot in power_ups {
        if !spot.waiting || (fighter.x - spot.x).hypot(fighter.y - spot.y) > PLAYER_RADIUS + POWER_UP_RADIUS {
            continue;
        }
        spot.waiting = false;
        spot.respawn_at = now + POWER_UP_RESPAWN;
        apply(fighter, spot.kind, now);
        events.push(Event::Pickup {
            power_up_id: spot.id,
            player_id: fighter.id,
        });
    }
}

/// Starts a power-up's effect on `fighter`.
pub(super) fn apply(fighter: &mut Fighter, kind: PowerUpKind, now: f64) {
    match kind {
        PowerUpKind::Speed => fighter.speed_until = now + POWER_UP_EFFECT,
        PowerUpKind::Rapid => fighter.rapid_until = now + POWER_UP_EFFECT,
    }
}

/// Puts a Crustacean back in the spawn zone with full health and spawn protection.
fn respawn(fighter: &mut Fighter, map: &Map, now: f64) {
    let zone = &map.spawns.crustaceanz;
    fighter.x = zone.x + PLAYER_RADIUS + fastrand::f64() * (zone.w - 2.0 * PLAYER_RADIUS);
    fighter.y = zone.y + PLAYER_RADIUS + fastrand::f64() * (zone.h - 2.0 * PLAYER_RADIUS);
    fighter.angle = fastrand::f64() * TAU;
    fighter.hp = MAX_HP;
    fighter.alive = true;
    fighter.protected_until = now + SPAWN_PROTECTION;
    // A trigger held through death must not replay the shots missed while dead.
    fighter.was_firing = false;
    fighter.next_fire_at = now;
}

pub(super) fn faction_of(id: u32) -> u8 {
    u8::from(id & CRUSTACEAN_BIT != 0)
}

fn faction_name(faction: u8) -> Faction {
    if faction == 1 {
        Faction::Crustaceanz
    } else {
        Faction::Gopherz
    }
}

fn power_up_wire(kind: PowerUpKind) -> u8 {
    match kind {
        PowerUpKind::Speed => 1,
        PowerUpKind::Rapid => 2,
    }
}
