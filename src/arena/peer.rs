//! What this server knows about the Gopherz side while the link is up, and the rules for the
//! events the two servers trade. The arena's lock guards it.

use std::collections::HashMap;

use super::engine::{
    HIT_POINTS, KILL_POINTS, PLAYER_RADIUS, POWER_UP_RADIUS, POWER_UP_RESPAWN, Shot, Spot, World, apply, reached,
};
use super::link::MAX_LINK_EVENTS;
use super::{CRUSTACEAN_BIT, Event, FLAG_HUMAN, LinkScore, LinkTick, Meter, Player, encode_link_tick};

/// How long a claim waits for the owner's pickup before it counts as refused.
const CLAIM_TIMEOUT: f64 = 1.0;

#[derive(Debug, Default)]
pub(super) struct Peer {
    /// The live link session's number, `None` while the link is down.
    pub(super) session: Option<u64>,
    pub(super) players: HashMap<u32, Player>,
    /// The Gopherz-owned power-ups: the even IDs.
    pub(super) power_ups: Vec<Spot>,
    claims: HashMap<u8, f64>,
    pub(super) outbox: Vec<Event>,
    pub(super) meter: Option<Meter>,
    pub(super) scores: Vec<LinkScore>,
    pub(super) rtt_millis: Option<f64>,
}

impl Peer {
    pub(super) fn new(power_ups: Vec<Spot>) -> Self {
        Self {
            power_ups,
            ..Self::default()
        }
    }
}

impl World {
    pub(super) fn linked(&self) -> bool {
        self.peer.session.is_some()
    }

    /// Queues an event for the next link tick, or drops it while the link is down.
    pub(super) fn emit(&mut self, event: Event) {
        if self.linked() {
            self.peer.outbox.push(event);
        }
    }

    /// Starts link session `session`, replacing any other, and announces every power-up of ours
    /// waiting to be picked up.
    pub(super) fn open(&mut self, session: u64) {
        self.forget();
        self.peer.session = Some(session);
        let waiting: Vec<u8> = self
            .power_ups
            .iter()
            .filter(|spot| spot.waiting)
            .map(|spot| spot.id)
            .collect();
        for power_up_id in waiting {
            self.emit(Event::Spawn { power_up_id });
        }
    }

    /// Ends link session `session` if it is still the current one.
    pub(super) fn close_link(&mut self, session: u64) {
        if self.peer.session == Some(session) {
            self.peer.session = None;
            self.forget();
        }
    }

    /// Clears the other side's players, bullets, power-ups, and numbers.
    pub(super) fn forget(&mut self) {
        let peer = &mut self.peer;
        peer.players.clear();
        peer.claims.clear();
        peer.outbox.clear();
        (peer.meter, peer.rtt_millis) = (None, None);
        peer.scores.clear();
        for spot in &mut peer.power_ups {
            spot.waiting = false;
        }
        self.bullets.list.retain(|shot| shot.faction == 1);
    }

    /// Encodes this step's link tick: every Crustacean and the queued events. Events over the cap
    /// wait for the next tick.
    pub(super) fn tick_message(&mut self) -> Vec<u8> {
        let sent = self.peer.outbox.len().min(MAX_LINK_EVENTS);
        let tick = LinkTick {
            tick: self.tick,
            players: self.players.values().map(|fighter| fighter.record(self.now)).collect(),
            events: self.peer.outbox.drain(..sent).collect(),
        };
        let mut buf = Vec::new();
        encode_link_tick(&mut buf, &tick);

        buf
    }

    /// Applies the other side's tick.
    pub(super) fn receive(&mut self, tick: LinkTick) {
        self.peer.players = tick
            .players
            .into_iter()
            .filter(|player| player.id & CRUSTACEAN_BIT == 0)
            .map(|player| (player.id, player))
            .collect();

        for event in tick.events {
            match event {
                Event::Bullet {
                    bullet_id,
                    shooter_id,
                    x,
                    y,
                    angle,
                } if shooter_id & CRUSTACEAN_BIT == 0 => self.bullets.list.push(Shot {
                    id: bullet_id,
                    shooter: shooter_id,
                    faction: 0,
                    x,
                    y,
                    angle,
                    traveled: 0.0,
                }),
                Event::Claim { power_up_id, player_id } => self.grant(power_up_id, player_id),
                Event::Pickup { power_up_id, player_id } => self.picked_up(power_up_id, player_id),
                Event::Spawn { power_up_id } => {
                    if let Some(spot) = self.peer.power_ups.iter_mut().find(|spot| spot.id == power_up_id) {
                        spot.waiting = true;
                    }
                }
                Event::Hit {
                    bullet_id, shooter_id, ..
                } => {
                    self.bullets.list.retain(|shot| shot.id != bullet_id);
                    self.award(shooter_id, HIT_POINTS);
                }
                Event::Kill { shooter_id, .. } => self.award(shooter_id, KILL_POINTS),
                Event::Bullet { .. } | Event::Special { .. } => {}
            }
        }
    }

    pub(super) fn award(&mut self, shooter: u32, points: u32) {
        if let Some(fighter) = self.players.get_mut(&shooter) {
            fighter.score += points;
        }
    }

    /// Hands one of our power-ups to the first Gopher that claims it.
    fn grant(&mut self, power_up_id: u8, player_id: u32) {
        let now = self.now;
        let Some(spot) = self
            .power_ups
            .iter_mut()
            .find(|spot| spot.id == power_up_id && spot.waiting)
        else {
            return;
        };
        spot.waiting = false;
        spot.respawn_at = now + POWER_UP_RESPAWN;
        self.emit(Event::Pickup { power_up_id, player_id });
    }

    /// Applies the owner's answer to a claim: the effect when it was ours, nothing otherwise.
    fn picked_up(&mut self, power_up_id: u8, player_id: u32) {
        let Some(spot) = self.peer.power_ups.iter_mut().find(|spot| spot.id == power_up_id) else {
            return;
        };
        spot.waiting = false;
        let kind = spot.kind;
        self.peer.claims.remove(&power_up_id);
        let now = self.now;
        if let Some(fighter) = self.players.get_mut(&player_id).filter(|fighter| fighter.alive) {
            apply(fighter, kind, now);
        }
    }

    /// Asks the owner for the Gopherz power-ups our humans stand on, once each until it answers,
    /// and treats claims left unanswered for `CLAIM_TIMEOUT` as refused.
    pub(super) fn claim_peer_power_ups(&mut self) {
        let now = self.now;
        self.peer.claims.retain(|_, deadline| !reached(now, *deadline));

        let mut claims = Vec::new();
        for fighter in self.players.values().filter(|fighter| fighter.alive && !fighter.bot) {
            for spot in &self.peer.power_ups {
                let touching = (fighter.x - spot.x).hypot(fighter.y - spot.y) <= PLAYER_RADIUS + POWER_UP_RADIUS;
                if spot.waiting && touching && !self.peer.claims.contains_key(&spot.id) {
                    self.peer.claims.insert(spot.id, now + CLAIM_TIMEOUT);
                    claims.push(Event::Claim {
                        power_up_id: spot.id,
                        player_id: fighter.id,
                    });
                }
            }
        }
        for claim in claims {
            self.emit(claim);
        }
    }

    /// Every Crustacean's score for the peer.
    pub(super) fn link_scores(&self) -> Vec<LinkScore> {
        self.players
            .values()
            .map(|fighter| LinkScore {
                id: fighter.id,
                name: self.name_of(fighter.id),
                score: fighter.score,
                bot: fighter.bot,
            })
            .collect()
    }

    /// Counts the humans on the other side from their records' flags.
    pub(super) fn remote_humans(&self) -> usize {
        self.peer
            .players
            .values()
            .filter(|player| player.flags & FLAG_HUMAN != 0)
            .count()
    }
}
