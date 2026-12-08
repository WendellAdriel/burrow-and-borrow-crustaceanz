//! What this server knows about the Gopherz side while the link is up, and the rules for the
//! events the two servers trade. The world's lock guards it.

use std::collections::HashMap;

use super::airdrop::AIRDROP_GOPHERZ;
use super::classes::{PerClass, class_of};
use super::engine::{POWER_UP_RADIUS, Shot, Spot, World, apply, reached};
use super::link::MAX_LINK_EVENTS;
use super::{
    Ace, Battle, CRUSTACEAN_BIT, Event, LinkStats, LinkTick, Meter, PerFaction, PowerUpKind, Reported, Troop, Veteran,
    encode_link_tick,
};

/// How long a claim waits for the owner's pickup before it counts as refused.
const CLAIM_TIMEOUT: f64 = 1.0;

#[derive(Debug, Default)]
pub(super) struct Peer {
    /// The live link session's number, `None` while the link is down.
    pub(super) session: Option<u64>,
    pub(super) troops: HashMap<u32, Troop>,
    /// The Gopherz-owned power-ups: the even IDs.
    pub(super) power_ups: Vec<Spot>,
    claims: HashMap<u8, f64>,
    pub(super) outbox: Vec<Event>,
    /// A spawn for Gopherz's crate that came before its drop landed here.
    pub(super) pending_crate: bool,
    /// Gopherz's latest report on the running battle. It outlives a dropped link, so the battle
    /// keeps the totals last heard.
    pub(super) stats: Option<LinkStats>,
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

    /// Clears the other side's troops, bullets, power-ups, and link numbers.
    pub(super) fn forget(&mut self) {
        let peer = &mut self.peer;
        peer.troops.clear();
        peer.claims.clear();
        peer.pending_crate = false;
        peer.outbox.clear();
        peer.rtt_millis = None;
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
            troops: self.troops.values().map(|troop| troop.record(self.now)).collect(),
            events: self.peer.outbox.drain(..sent).collect(),
        };
        let mut buf = Vec::new();
        encode_link_tick(&mut buf, &tick);

        buf
    }

    /// Applies the other side's tick.
    pub(super) fn receive(&mut self, tick: LinkTick) {
        self.peer.troops = tick
            .troops
            .into_iter()
            .filter(|troop| troop.id & CRUSTACEAN_BIT == 0)
            .map(|troop| (troop.id, troop))
            .collect();

        for event in tick.events {
            match event {
                Event::Bullet {
                    bullet_id,
                    shooter_id,
                    x,
                    y,
                    angle,
                    class,
                    flags,
                } if shooter_id & CRUSTACEAN_BIT == 0 => self.bullets.list.push(Shot {
                    id: bullet_id,
                    shooter: shooter_id,
                    faction: 0,
                    class,
                    flags,
                    x,
                    y,
                    angle,
                    traveled: 0.0,
                    bounced: false,
                    blocked: Vec::new(),
                }),
                Event::Claim { power_up_id, troop_id } => self.grant(power_up_id, troop_id),
                Event::Pickup { power_up_id, troop_id } => self.picked_up(power_up_id, troop_id),
                Event::Spawn { power_up_id } if power_up_id == AIRDROP_GOPHERZ => self.crate_spawned(),
                Event::Spawn { power_up_id } => {
                    if let Some(spot) = self.peer.power_ups.iter_mut().find(|spot| spot.id == power_up_id) {
                        spot.waiting = true;
                    }
                }
                Event::Hit {
                    bullet_id, shooter_id, ..
                } if self.battle.tallies.contains_key(&shooter_id) => {
                    self.battle.totals.hits += 1;
                    self.bullets.list.retain(|shot| shot.id != bullet_id);
                }
                Event::Kill { shooter_id, .. } => self.scored(shooter_id),
                Event::Bullet { .. } | Event::Hit { .. } | Event::Special { .. } => {}
            }
        }
    }

    /// Hands one of our power-ups to the first Gopher that claims it.
    fn grant(&mut self, power_up_id: u8, troop_id: u32) {
        let now = self.now;
        let Some(spot) = self
            .power_ups
            .iter_mut()
            .find(|spot| spot.id == power_up_id && spot.waiting)
        else {
            return;
        };
        spot.take(now);
        self.emit(Event::Pickup { power_up_id, troop_id });
    }

    /// Applies the owner's answer to a claim: the effect when it was ours, nothing otherwise.
    fn picked_up(&mut self, power_up_id: u8, troop_id: u32) {
        if power_up_id == AIRDROP_GOPHERZ {
            self.peer.pending_crate = false;
        }
        let Some(spot) = self.peer.power_ups.iter_mut().find(|spot| spot.id == power_up_id) else {
            return;
        };
        spot.waiting = false;
        let kind = spot.kind;
        self.peer.claims.remove(&power_up_id);
        if let Some(troop) = self.troops.get_mut(&troop_id).filter(|troop| troop.alive) {
            apply(troop, kind, self.now, &mut self.battle.totals);
            if kind == PowerUpKind::Rally {
                self.rally(troop_id);
            }
        }
    }

    /// Asks the owner for the Gopherz power-ups our troops stand on, once each until it answers,
    /// and treats claims left unanswered for `CLAIM_TIMEOUT` as refused.
    pub(super) fn claim_peer_power_ups(&mut self) {
        let now = self.now;
        self.peer.claims.retain(|_, deadline| !reached(now, *deadline));

        let mut claims = Vec::new();
        for troop in self.troops.values().filter(|troop| troop.alive) {
            for spot in &self.peer.power_ups {
                let touching =
                    (troop.x - spot.x).hypot(troop.y - spot.y) <= class_of(troop.class).radius + POWER_UP_RADIUS;
                if spot.waiting && touching && !self.peer.claims.contains_key(&spot.id) {
                    self.peer.claims.insert(spot.id, now + CLAIM_TIMEOUT);
                    claims.push(Event::Claim {
                        power_up_id: spot.id,
                        troop_id: troop.id,
                    });
                }
            }
        }
        for claim in claims {
            self.emit(claim);
        }
    }

    /// Keeps the peer's latest stats. Stats for another battle than ours are stale and ignored.
    pub(super) fn peer_stats(&mut self, stats: LinkStats) {
        if stats.battle == self.battle.id {
            self.peer.stats = Some(stats);
        }
    }

    /// Our faction's battle so far, for the peer. Gopherz counts the lead, so it is left out.
    pub(super) fn link_stats(&self, r#final: bool, meter: Meter) -> LinkStats {
        let mut totals = self.battle.totals.clone();
        totals.alive = count(self.alive());

        LinkStats {
            battle: self.battle.id,
            process: self.process.clone(),
            r#final,
            totals,
            ace: self.battle.ace.clone(),
            class_aces: self.battle.class_aces.clone(),
            veteran: self.battle.veteran.clone(),
            viewers: count(self.viewers),
            meter,
            runtime: self.battle.runtime.clone(),
            lead: None,
        }
    }

    /// The battle so far on both sides, with our latest `meter`.
    pub(super) fn merged(&self, meter: Option<Meter>) -> Battle {
        let battle = &self.battle;
        let mut ours = battle.totals.clone();
        ours.alive = count(self.alive());
        let mut merged = Battle {
            id: battle.id,
            arena: self.map.arena.clone(),
            sandstorm: self.sandstorm(),
            airdrop: self.waiting_airdrop(),
            started_at: battle.started_at(),
            ends_at: battle.ends_at(),
            link_up: self.linked(),
            link_rtt_millis: self.peer.rtt_millis.filter(|_| self.linked()),
            average_link_rtt_millis: if battle.rtt_samples > 0 {
                battle.rtt_sum / f64::from(battle.rtt_samples)
            } else {
                0.0
            },
            viewers: count(self.viewers),
            lead_changes: 0,
            biggest_lead: None,
            factions: PerFaction {
                gopherz: Default::default(),
                crustaceanz: ours,
            },
            ace: battle.ace.clone(),
            class_aces: battle.class_aces.clone(),
            veteran: battle.veteran.clone(),
            runtime: Reported {
                gopherz: None,
                crustaceanz: Some(battle.runtime.clone()),
            },
            meters: Reported {
                gopherz: None,
                crustaceanz: meter,
            },
        };

        let Some(theirs) = &self.peer.stats else {
            return merged;
        };
        merged.factions.gopherz = theirs.totals.clone();
        merged.runtime.gopherz = Some(theirs.runtime.clone());
        merged.viewers += theirs.viewers;
        merged.ace = better_ace(merged.ace, theirs.ace.clone());
        merged.class_aces = better_aces(merged.class_aces, &theirs.class_aces);
        merged.veteran = better_veteran(merged.veteran, theirs.veteran.clone());
        if let Some(lead) = &theirs.lead {
            merged.lead_changes = lead.changes;
            merged.biggest_lead.clone_from(&lead.biggest);
        }
        if self.linked() {
            merged.meters.gopherz = Some(theirs.meter.clone());
        }

        merged
    }
}

/// Keeps the Ace with more kills, or the one that got there first.
fn better_ace(ours: Option<Ace>, theirs: Option<Ace>) -> Option<Ace> {
    match (ours, theirs) {
        (Some(ours), Some(theirs))
            if theirs.kills > ours.kills || (theirs.kills == ours.kills && theirs.at < ours.at) =>
        {
            Some(theirs)
        }
        (Some(ours), _) => Some(ours),
        (None, theirs) => theirs,
    }
}

/// Keeps the better Ace of each class.
fn better_aces(mut ours: PerClass<Option<Ace>>, theirs: &PerClass<Option<Ace>>) -> PerClass<Option<Ace>> {
    for (ours, theirs) in [
        (&mut ours.grunt, &theirs.grunt),
        (&mut ours.heavy, &theirs.heavy),
        (&mut ours.scout, &theirs.scout),
        (&mut ours.sniper, &theirs.sniper),
        (&mut ours.medic, &theirs.medic),
    ] {
        *ours = better_ace(ours.take(), theirs.clone());
    }

    ours
}

fn better_veteran(ours: Option<Veteran>, theirs: Option<Veteran>) -> Option<Veteran> {
    match (ours, theirs) {
        (Some(ours), Some(theirs)) if theirs.seconds > ours.seconds => Some(theirs),
        (Some(ours), _) => Some(ours),
        (None, theirs) => theirs,
    }
}

pub(super) fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}
