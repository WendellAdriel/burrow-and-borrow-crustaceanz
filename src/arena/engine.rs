//! The Crustaceanz side of the war: this server simulates every Crustacean troop.

use std::collections::HashMap;
use std::f64::consts::TAU;
use std::net::IpAddr;
use std::time::Instant;

use super::airdrop::AIRDROP_GOPHERZ;
use super::battle::{Clock, Running};
use super::classes::{
    BASE_ROTATION, CLASS_HEAVY, CLASS_MEDIC, HEAL_RANGE, HEAL_RATE, ICE_GRIP, MAX_HEAVIES, MAX_RADIUS, WATER_SLOW,
    class_of,
};
use super::fighter::Fighter;
use super::geometry::segment_circle;
use super::peer::Peer;
use super::{
    CRUSTACEAN_BIT, Event, FLAG_DAMAGE, FLAG_RICOCHET, LinkStats, Map, Meter, PowerUpKind, Totals, Troop, ZoneKind,
    arena_for,
};

// War rules, shared with the Gopherz server.
pub const TICK_RATE: u32 = 20;

pub(super) const SPAWN_PROTECTION: f64 = 2.0;

const BULLET_SPEED: f64 = 900.0;

const SPECIAL_COOLDOWN: f64 = 15.0;
const SHIELD_TIME: f64 = 1.25;

pub(super) const POWER_UP_RADIUS: f64 = 15.0;
const POWER_UP_EFFECT: f64 = 8.0;
pub(super) const POWER_UP_RESPAWN: f64 = 20.0;
const SPEED_BOOST: f64 = 1.4;

const MEDKIT_HEAL: u8 = 50;
pub(super) const OVERSHIELD_POINTS: u8 = 40;
const RALLY_RANGE: f64 = 400.0;
const RALLY_EFFECT: f64 = 4.0;
/// How far off a surface a ricochet bullet starts again, so it doesn't meet the same surface at
/// once.
const BOUNCE_GAP: f64 = 0.5;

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

/// Why `reinforce` added no troop.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error)]
pub enum NotAdded {
    /// The address added a troop of the class less than the class's wait ago. It may retry after
    /// these seconds.
    #[error("wait before adding another troop of this class, retry in {0} s")]
    Wait(f64),
    /// Crustaceanz already has its maximum of troops alive.
    #[error("the side is full")]
    Full,
    /// Crustaceanz already has its most Heavies alive.
    #[error("the side has its most heavies")]
    ClassFull,
}

#[derive(Debug, Clone)]
pub(super) struct Shot {
    /// Unique per server; a Crustacean's bullet carries the Crustacean bit, like its shooter.
    pub(super) id: u32,
    pub(super) shooter: u32,
    pub(super) faction: u8,
    /// The shooter's class, which sets the bullet's range and damage.
    pub(super) class: u8,
    /// The shooter's flags when it fired, for Damage and Ricochet.
    pub(super) flags: u8,
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) angle: f64,
    pub(super) traveled: f64,
    pub(super) bounced: bool,
    /// The shielded Crustaceanz this Gopher bullet already passed, so each block counts once.
    pub(super) blocked: Vec<u32>,
}

#[derive(Debug, Default)]
pub(super) struct Bullets {
    pub(super) list: Vec<Shot>,
    pub(super) next_id: u32,
}

impl Bullets {
    /// Adds a bullet of the shooter's class with its `flags` and returns its ID. Its faction comes
    /// from the shooter's ID.
    pub(super) fn spawn(&mut self, shooter: &Fighter, flags: u8, x: f64, y: f64, angle: f64) -> u32 {
        let (shooter, class) = (shooter.id, shooter.class);
        self.next_id = self.next_id.wrapping_add(1) & !CRUSTACEAN_BIT;
        let id = self.next_id | shooter & CRUSTACEAN_BIT;
        self.list.push(Shot {
            id,
            shooter,
            faction: faction_of(shooter),
            class,
            flags,
            x,
            y,
            angle,
            traveled: 0.0,
            bounced: false,
            blocked: Vec::new(),
        });

        id
    }
}

impl Shot {
    /// Moves a Ricochet bullet to where it met a surface with normal (`nx`, `ny`), a fraction
    /// `stop` of this step's length `step`, and turns it to the mirrored angle.
    fn bounce(&mut self, step: f64, stop: f64, nx: f64, ny: f64) {
        let (cos, sin) = (self.angle.cos(), self.angle.sin());
        self.x += cos * step * stop + nx * BOUNCE_GAP;
        self.y += sin * step * stop + ny * BOUNCE_GAP;
        self.traveled += step * stop;
        let dot = cos * nx + sin * ny;
        self.angle = (sin - 2.0 * dot * ny).atan2(cos - 2.0 * dot * nx);
        self.bounced = true;
    }
}

/// A power-up spot, or an airdrop crate. Crustaceanz owns the odd IDs and Gopherz the even ones.
#[derive(Debug, Clone)]
pub(super) struct Spot {
    pub(super) id: u8,
    pub(super) kind: PowerUpKind,
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) waiting: bool,
    pub(super) respawn_at: f64,
}

impl Spot {
    /// An airdrop crate with no drop landed yet.
    pub(super) fn airdrop(id: u8) -> Self {
        Self {
            id,
            kind: PowerUpKind::Ricochet,
            x: 0.0,
            y: 0.0,
            waiting: false,
            respawn_at: f64::INFINITY,
        }
    }

    /// Marks it picked up. A spot comes back after `POWER_UP_RESPAWN` and a crate never does.
    pub(super) fn take(&mut self, now: f64) {
        self.waiting = false;
        if self.id < AIRDROP_GOPHERZ {
            self.respawn_at = now + POWER_UP_RESPAWN;
        }
    }
}

/// How many troops Crustaceanz fields.
#[derive(Debug, Clone, Copy)]
pub(super) struct Sides {
    /// The troops always kept alive.
    pub(super) base: usize,
    /// The cap on troops alive at once; viewers add reinforcements up to it.
    pub(super) max: usize,
}

/// The simulation. It has no tasks of its own: the game steps it and reads it.
#[derive(Debug)]
pub(super) struct World {
    pub(super) map: Map,
    pub(super) sides: Sides,
    pub(super) clock: Clock,
    /// Names this run of the server, so the peer can tell a restart.
    pub(super) process: String,
    pub(super) now: f64,
    pub(super) tick: u32,
    pub(super) stepped_at: Option<Instant>,
    pub(super) troops: HashMap<u32, Fighter>,
    pub(super) bullets: Bullets,
    pub(super) power_ups: Vec<Spot>,
    pub(super) peer: Peer,
    pub(super) battle: Running,
    pub(super) viewers: usize,
    /// When each address last added a troop of each class, by the wall clock, kept for the class's
    /// wait.
    added: HashMap<(IpAddr, u8), f64>,
    next_id: u32,
}

impl World {
    pub(super) fn new(map: Map, sides: Sides, clock: Clock) -> Self {
        let battle = Running::new(clock.hour());
        // The hour may have turned since the caller picked the map, so the battle's own arena wins.
        let map = if map.arena == arena_for(battle.id) {
            map
        } else {
            Map::load(arena_for(battle.id)).expect("protocol/maps is tested to parse")
        };
        let (power_ups, peer_power_ups) = spots(&map, false);

        Self {
            map,
            sides,
            clock,
            process: format!("{:x}", fastrand::u64(..)),
            now: 0.0,
            tick: 0,
            stepped_at: None,
            troops: HashMap::new(),
            bullets: Bullets::default(),
            power_ups,
            peer: Peer::new(peer_power_ups),
            battle,
            viewers: 0,
            added: HashMap::new(),
            next_id: 0,
        }
    }

    /// Runs one step of the simulation and returns the troops it added, which need a task each.
    pub(super) fn advance(&mut self, dt: f64) -> Vec<u32> {
        let dt = dt.min(MAX_STEP);
        self.tick = self.tick.wrapping_add(1);
        self.now += dt;
        self.bury();
        let spawned = self.populate();
        self.airdrop();

        let mut events = Vec::new();
        let mut rallies = Vec::new();
        let Self {
            map,
            now,
            troops,
            bullets,
            power_ups,
            battle,
            ..
        } = self;
        for troop in troops.values_mut() {
            update(
                troop,
                map,
                *now,
                dt,
                bullets,
                power_ups,
                &mut battle.totals,
                &mut events,
                &mut rallies,
            );
        }
        for event in events {
            self.emit(event);
        }
        for id in rallies {
            self.rally(id);
        }
        self.heal(dt);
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

    pub(super) fn alive(&self) -> usize {
        self.troops.values().filter(|troop| troop.alive).count()
    }

    /// Adds a troop of the class to Crustaceanz for a viewer at `address`, after the class's wait
    /// per address, while the side is under its cap and its Heavy cap. A refused add starts no wait.
    /// Returns its record. The troop needs a task.
    pub(super) fn reinforce(&mut self, address: IpAddr, class: u8) -> Result<Troop, NotAdded> {
        let now = self.clock.now();
        let wait = class_of(class).wait;
        if let Some(&at) = self.added.get(&(address, class))
            && now - at < wait
        {
            return Err(NotAdded::Wait(wait - (now - at)));
        }
        if self.alive() >= self.sides.max {
            return Err(NotAdded::Full);
        }
        if class == CLASS_HEAVY
            && self
                .troops
                .values()
                .filter(|troop| troop.alive && troop.class == CLASS_HEAVY)
                .count()
                >= MAX_HEAVIES
        {
            return Err(NotAdded::ClassFull);
        }
        self.added.retain(|&(_, other), at| now - *at < class_of(other).wait);
        self.added.insert((address, class), now);
        let id = self.add(class, true);

        Ok(self.troops[&id].record(self.now))
    }

    /// Starts the next battle once the clock reaches its hour, with no troops: the next step fields
    /// fresh ones, and dropping the old troops ends their tasks. Returns our final stats for the
    /// battle that ended, when the link is up to hear them.
    pub(super) fn next_battle(&mut self, meter: Meter) -> Option<LinkStats> {
        let next = self.clock.hour();
        if next == self.battle.id {
            return None;
        }
        let stats = self.linked().then(|| {
            self.check_veterans();
            self.link_stats(true, meter)
        });

        self.troops.clear();
        self.bullets.list.clear();
        self.battle = Running::new(next);
        self.peer.stats = None;
        self.load(arena_for(next));

        stats
    }

    /// Makes the arena's map the battlefield, with every power-up spot waiting: ours, and the
    /// peer's while the link is up, since its battle starts the same way.
    fn load(&mut self, arena: &str) {
        let map = Map::load(arena).expect("protocol/maps is tested to parse");
        (self.power_ups, self.peer.power_ups) = spots(&map, self.linked());
        self.map = map;
    }

    /// Removes the troops that died in the previous step; the link tick listed them dead once.
    fn bury(&mut self) {
        self.troops.retain(|_, troop| troop.alive);
    }

    /// Tops Crustaceanz up to its base troops. The dead never come back, but new troops replace
    /// them while the side is short.
    fn populate(&mut self) -> Vec<u32> {
        let alive = self.alive();
        (alive..self.sides.base)
            .map(|_| {
                let class = BASE_ROTATION[self.battle.based % BASE_ROTATION.len()];
                self.battle.based += 1;
                self.add(class, false)
            })
            .collect()
    }

    /// Puts a new troop of the class in the Crustaceanz spawn zone with spawn protection.
    pub(super) fn add(&mut self, class: u8, reinforcement: bool) -> u32 {
        self.next_id += 1;
        let id = self.next_id | CRUSTACEAN_BIT;
        let mut troop = Fighter::new(id, reinforcement);
        troop.class = class;
        let radius = class_of(class).radius;
        let zone = &self.map.spawns.crustaceanz;
        troop.x = zone.x + radius + fastrand::f64() * (zone.w - 2.0 * radius);
        troop.y = zone.y + radius + fastrand::f64() * (zone.h - 2.0 * radius);
        troop.angle = fastrand::f64() * TAU;
        troop.hp = class_of(class).hp;
        troop.alive = true;
        troop.born_at = self.now;
        troop.protected_until = self.now + SPAWN_PROTECTION;
        troop.next_fire_at = self.now;
        self.battle.fielded(&troop);
        self.troops.insert(id, troop);
        let alive = u32::try_from(self.alive()).unwrap_or(u32::MAX);
        self.battle.totals.peak_alive = self.battle.totals.peak_alive.max(alive);

        id
    }

    /// Flies every bullet one step. A bullet stops at the first obstacle or the arena's edge, a
    /// Ricochet bullet at the second, or at its range. This server decides hits on its own
    /// Crustaceanz only.
    fn move_bullets(&mut self, dt: f64) {
        let grid = self.grid();
        let mut shots = std::mem::take(&mut self.bullets.list);
        shots.retain_mut(|shot| {
            let range = class_of(shot.class).range;
            let step = (BULLET_SPEED * dt).min(range - shot.traveled);
            let (dx, dy) = (shot.angle.cos() * step, shot.angle.sin() * step);
            let (stop, nx, ny) = self.map.trace(shot.x, shot.y, dx, dy);

            if let Some(victim) = self.target(&grid, shot, dx, dy, stop) {
                self.hit(shot, victim);
                return false;
            }
            if stop <= 1.0 {
                if shot.flags & FLAG_RICOCHET != 0 && !shot.bounced && stop > 0.0 {
                    shot.bounce(step, stop, nx, ny);
                    return true;
                }
                return false;
            }

            shot.x += dx;
            shot.y += dy;
            shot.traveled += step;
            shot.traveled < range - TIME_SLACK
        });
        self.bullets.list = shots;
    }

    /// Sorts the living Crustaceanz into the map's grid squares, so each Gopher bullet only checks
    /// the troops around it.
    fn grid(&self) -> Vec<Vec<u32>> {
        let mut grid = vec![Vec::new(); self.map.cells.len()];
        for troop in self.troops.values().filter(|troop| troop.alive) {
            self.map
                .each_cell(troop.x, troop.y, troop.x, troop.y, |cell| grid[cell].push(troop.id));
        }

        grid
    }

    /// The first Crustacean a Gopher bullet's path touches before `stop`. Spawn-protected troops let
    /// bullets pass, and shielded ones block them: each shielded troop the bullet reaches first
    /// counts once as a Borrow Checker block.
    fn target(&mut self, grid: &[Vec<u32>], shot: &mut Shot, dx: f64, dy: f64, stop: f64) -> Option<u32> {
        if shot.faction == 1 {
            return None;
        }

        let mut stop = stop.min(1.0);
        let mut victim = None;
        let mut shielded = Vec::new();
        let left = shot.x.min(shot.x + dx) - MAX_RADIUS;
        let right = shot.x.max(shot.x + dx) + MAX_RADIUS;
        let top = shot.y.min(shot.y + dy) - MAX_RADIUS;
        let bottom = shot.y.max(shot.y + dy) + MAX_RADIUS;
        self.map.each_cell(left, top, right, bottom, |cell| {
            for id in &grid[cell] {
                let troop = &self.troops[id];
                if !troop.alive || active(self.now, troop.protected_until) {
                    continue;
                }
                let t = segment_circle(shot.x, shot.y, dx, dy, troop.x, troop.y, class_of(troop.class).radius);
                if t > stop {
                    continue;
                }
                if active(self.now, troop.shield_until) {
                    shielded.push((troop.id, t));
                } else {
                    (victim, stop) = (Some(troop.id), t);
                }
            }
        });

        for (id, t) in shielded {
            if t <= stop && !shot.blocked.contains(&id) {
                shot.blocked.push(id);
                self.battle.totals.special_effect += 1;
            }
        }

        victim
    }

    /// Damages one of our Crustaceanz and tells the shooter's server, which counts the hit and the
    /// kill. An overshield takes the damage first.
    fn hit(&mut self, shot: &Shot, victim: u32) {
        let Some(troop) = self.troops.get_mut(&victim) else {
            return;
        };
        let mut damage = class_of(shot.class).damage;
        if shot.flags & FLAG_DAMAGE != 0 {
            damage *= 2;
        }
        let absorbed = troop.overshield.min(damage);
        troop.overshield -= absorbed;
        troop.hp = troop.hp.saturating_sub(damage - absorbed);
        let killed = troop.hp == 0;
        self.emit(Event::Hit {
            bullet_id: shot.id,
            shooter_id: shot.shooter,
            victim_id: victim,
        });
        if !killed {
            return;
        }

        self.died(victim);
        if let Some(troop) = self.troops.get_mut(&victim) {
            troop.alive = false;
        }
        self.emit(Event::Kill {
            bullet_id: shot.id,
            shooter_id: shot.shooter,
            victim_id: victim,
        });
    }
}

impl World {
    /// Gives Speed for `RALLY_EFFECT` to the rally banner's bearer and every living ally within
    /// `RALLY_RANGE` of it, keeping a longer Speed already running.
    pub(super) fn rally(&mut self, bearer: u32) {
        let Some(&Fighter { x, y, .. }) = self.troops.get(&bearer) else {
            return;
        };
        let until = self.now + RALLY_EFFECT;
        for ally in self.troops.values_mut() {
            if ally.alive && (ally.x - x).hypot(ally.y - y) <= RALLY_RANGE {
                ally.speed_until = ally.speed_until.max(until);
            }
        }
    }

    /// Lets every living Medic heal the other living Crustaceanz within `HEAL_RANGE`. A troop near
    /// several Medics still heals at one Medic's rate.
    fn heal(&mut self, dt: f64) {
        let medics: Vec<(u32, f64, f64)> = self
            .troops
            .values()
            .filter(|troop| troop.alive && troop.class == CLASS_MEDIC)
            .map(|troop| (troop.id, troop.x, troop.y))
            .collect();
        if medics.is_empty() {
            return;
        }

        for troop in self.troops.values_mut() {
            let top = class_of(troop.class).hp;
            if !troop.alive || troop.hp >= top {
                troop.heal_carry = 0.0;
                continue;
            }
            let healed = medics
                .iter()
                .any(|&(id, x, y)| id != troop.id && (x - troop.x).hypot(y - troop.y) <= HEAL_RANGE);
            if !healed {
                continue;
            }
            troop.heal_carry += HEAL_RATE * dt;
            let whole = (troop.heal_carry + TIME_SLACK).floor();
            troop.heal_carry -= whole;
            // `whole` is a few HP at most, and the sum is capped at the class's HP.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let hp = (f64::from(troop.hp) + whole).min(f64::from(top)) as u8;
            troop.hp = hp;
        }
    }
}

/// Moves and arms one living Crustacean, counting its shots and specials and collecting the events
/// the peer needs and the troops that picked up a rally banner.
#[allow(clippy::too_many_arguments)]
fn update(
    troop: &mut Fighter,
    map: &Map,
    now: f64,
    dt: f64,
    bullets: &mut Bullets,
    power_ups: &mut [Spot],
    totals: &mut Totals,
    events: &mut Vec<Event>,
    rallies: &mut Vec<u32>,
) {
    if !troop.alive {
        return;
    }

    let class = class_of(troop.class);
    let input = troop.controls.get();
    let mut speed = class.speed * f64::from(input.move_power) / 255.0;
    if active(now, troop.speed_until) {
        speed *= SPEED_BOOST;
    }
    let zone = map.zone_at(troop.x, troop.y);
    if zone == Some(ZoneKind::Water) {
        speed *= WATER_SLOW;
    }
    let (want_x, want_y) = (input.move_angle.cos() * speed, input.move_angle.sin() * speed);
    if zone == Some(ZoneKind::Ice) {
        let grip = (ICE_GRIP * dt).min(1.0);
        troop.vx += (want_x - troop.vx) * grip;
        troop.vy += (want_y - troop.vy) * grip;
    } else {
        (troop.vx, troop.vy) = (want_x, want_y);
    }
    if troop.vx != 0.0 || troop.vy != 0.0 {
        let (from_x, from_y) = (troop.x, troop.y);
        (troop.x, troop.y) = map.push(troop.x + troop.vx * dt, troop.y + troop.vy * dt, class.radius);
        // On ice a wall takes the speed it stops, so the troop slides along it instead of pressing on.
        if zone == Some(ZoneKind::Ice) && dt > 0.0 {
            (troop.vx, troop.vy) = ((troop.x - from_x) / dt, (troop.y - from_y) / dt);
        }
    }
    troop.angle = input.aim_angle;

    pick_up(troop, now, power_ups, totals, events, rallies);
    fire(troop, now, input.fire, bullets, totals, events);
    if input.special && reached(now, troop.special_ready_at) {
        troop.special_ready_at = now + SPECIAL_COOLDOWN;
        troop.shield_until = now + SHIELD_TIME;
        totals.specials += 1;
        events.push(Event::Special { troop_id: troop.id });
    }
}

/// Shoots while the trigger is held. Holding it keeps the schedule, so Rapid Fire averages one shot
/// per 125 ms even though ticks come every 50 ms.
fn fire(
    troop: &mut Fighter,
    now: f64,
    held: bool,
    bullets: &mut Bullets,
    totals: &mut Totals,
    events: &mut Vec<Event>,
) {
    let was_firing = std::mem::replace(&mut troop.was_firing, held);
    if !held || !reached(now, troop.next_fire_at) {
        return;
    }

    let class = class_of(troop.class);
    let interval = if active(now, troop.rapid_until) {
        class.fire_interval / 2.0
    } else {
        class.fire_interval
    };
    let base = if was_firing { troop.next_fire_at } else { now };
    troop.next_fire_at = base + interval;
    let (x, y) = (
        troop.x + troop.angle.cos() * class.radius,
        troop.y + troop.angle.sin() * class.radius,
    );
    let flags = troop.flags(now);
    let bullet_id = bullets.spawn(troop, flags, x, y, troop.angle);
    totals.shots += 1;
    events.push(Event::Bullet {
        bullet_id,
        shooter_id: troop.id,
        x,
        y,
        angle: troop.angle,
        class: troop.class,
        flags,
    });
}

fn pick_up(
    troop: &mut Fighter,
    now: f64,
    power_ups: &mut [Spot],
    totals: &mut Totals,
    events: &mut Vec<Event>,
    rallies: &mut Vec<u32>,
) {
    for spot in power_ups {
        if !spot.waiting || (troop.x - spot.x).hypot(troop.y - spot.y) > class_of(troop.class).radius + POWER_UP_RADIUS
        {
            continue;
        }
        spot.take(now);
        apply(troop, spot.kind, now, totals);
        if spot.kind == PowerUpKind::Rally {
            rallies.push(troop.id);
        }
        events.push(Event::Pickup {
            power_up_id: spot.id,
            troop_id: troop.id,
        });
    }
}

/// Starts a power-up's effect on the troop. A rally banner also needs `World::rally` for its allies.
pub(super) fn apply(troop: &mut Fighter, kind: PowerUpKind, now: f64, totals: &mut Totals) {
    totals.power_ups += 1;
    match kind {
        PowerUpKind::Speed => troop.speed_until = now + POWER_UP_EFFECT,
        PowerUpKind::Rapid => troop.rapid_until = now + POWER_UP_EFFECT,
        PowerUpKind::Medkit => troop.hp = troop.hp.saturating_add(MEDKIT_HEAL).min(class_of(troop.class).hp),
        PowerUpKind::Damage => troop.damage_until = now + POWER_UP_EFFECT,
        PowerUpKind::Ricochet => troop.ricochet_until = now + POWER_UP_EFFECT,
        PowerUpKind::Overshield => troop.overshield = OVERSHIELD_POINTS,
        PowerUpKind::Rally => {}
    }
}

/// A map's power-up spots and both airdrop crates, ours and the peer's. Ours start waiting, and the
/// peer's when `peer_waiting`.
fn spots(map: &Map, peer_waiting: bool) -> (Vec<Spot>, Vec<Spot>) {
    let (mut ours, mut theirs): (Vec<Spot>, Vec<Spot>) = map
        .power_ups
        .iter()
        .map(|spot| Spot {
            id: spot.id,
            kind: spot.kind,
            x: spot.x,
            y: spot.y,
            waiting: spot.id % 2 == 1 || peer_waiting,
            respawn_at: 0.0,
        })
        .partition(|spot| spot.id % 2 == 1);
    ours.push(Spot::airdrop(super::airdrop::AIRDROP_CRUSTACEANZ));
    theirs.push(Spot::airdrop(AIRDROP_GOPHERZ));

    (ours, theirs)
}

pub(super) fn faction_of(id: u32) -> u8 {
    u8::from(id & CRUSTACEAN_BIT != 0)
}

pub(super) fn power_up_wire(kind: PowerUpKind) -> u8 {
    match kind {
        PowerUpKind::Speed => 1,
        PowerUpKind::Rapid => 2,
        PowerUpKind::Medkit => 3,
        PowerUpKind::Damage => 4,
        PowerUpKind::Ricochet => 5,
        PowerUpKind::Overshield => 6,
        PowerUpKind::Rally => 7,
    }
}
