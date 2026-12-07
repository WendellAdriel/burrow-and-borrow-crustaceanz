//! The airdrop: every 10 minutes of a battle a crate lands on the center line with a rare power-up,
//! and the sides take turns owning it.

use super::engine::{Spot, World};
use super::{Airdrop, Event, PowerUpKind};

/// The crates' power-up IDs: drop n lands as `AIRDROP_GOPHERZ + n mod 2`, so the sides take turns
/// owning it.
pub(super) const AIRDROP_GOPHERZ: u8 = 254;
pub(super) const AIRDROP_CRUSTACEANZ: u8 = 255;
/// The time between drops, from the start of the battle.
const AIRDROP_EVERY: f64 = 600.0;

/// The power-ups the drops hold, in turn.
const AIRDROP_KINDS: [PowerUpKind; 3] = [PowerUpKind::Ricochet, PowerUpKind::Overshield, PowerUpKind::Damage];

impl World {
    /// Lands the drop due by the wall clock, if it hasn't landed yet. The crate of the drop before
    /// goes away. Crustaceanz spawns the crate when the drop is its own, and shows Gopherz's
    /// when its spawn already came.
    pub(super) fn airdrop(&mut self) {
        let Some(last) = self.map.airdrops.len().checked_sub(1) else {
            return;
        };
        // Clamped at zero first, and a battle has six drops, so the cast cannot truncate.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let due = ((self.battle_seconds() / AIRDROP_EVERY).floor().max(0.0) as usize).min(last);
        if self.battle.dropped.is_some_and(|dropped| due <= dropped) {
            return;
        }
        self.battle.dropped = Some(due);
        let (landing, gone) = if due % 2 == 0 {
            (AIRDROP_GOPHERZ, AIRDROP_CRUSTACEANZ)
        } else {
            (AIRDROP_CRUSTACEANZ, AIRDROP_GOPHERZ)
        };
        self.airdrop_crate(gone).waiting = false;
        self.place_crate(landing, due);
        if landing == AIRDROP_CRUSTACEANZ {
            self.airdrop_crate(landing).waiting = true;
            self.emit(Event::Spawn { power_up_id: landing });
        } else if std::mem::take(&mut self.peer.pending_crate) {
            self.airdrop_crate(landing).waiting = true;
        }
    }

    /// Shows Gopherz's crate where this server's clock landed it. A spawn that comes before its drop
    /// lands here waits for it, so the two clocks may differ a little.
    pub(super) fn crate_spawned(&mut self) {
        if self.battle.dropped.is_some_and(|dropped| dropped % 2 == 0) {
            self.airdrop_crate(AIRDROP_GOPHERZ).waiting = true;
        } else {
            self.peer.pending_crate = true;
        }
    }

    /// Moves a crate to drop `n`'s spot with drop `n`'s power-up.
    fn place_crate(&mut self, id: u8, n: usize) {
        let spot = self.map.airdrops[n].clone();
        let crate_spot = self.airdrop_crate(id);
        (crate_spot.x, crate_spot.y) = (spot.x, spot.y);
        crate_spot.kind = AIRDROP_KINDS[n % AIRDROP_KINDS.len()];
    }

    /// The crate waiting on the map, if any.
    pub(super) fn waiting_airdrop(&self) -> Option<Airdrop> {
        [self.power_ups.last(), self.peer.power_ups.last()]
            .into_iter()
            .flatten()
            .find(|spot| spot.id >= AIRDROP_GOPHERZ && spot.waiting)
            .map(|spot| Airdrop {
                x: spot.x,
                y: spot.y,
                kind: kind_name(spot.kind).to_owned(),
            })
    }

    /// The airdrop crate with the ID, ours or the peer's.
    fn airdrop_crate(&mut self, id: u8) -> &mut Spot {
        let spots = if id == AIRDROP_CRUSTACEANZ {
            &mut self.power_ups
        } else {
            &mut self.peer.power_ups
        };
        spots.last_mut().expect("World::new adds a crate to both lists")
    }
}

/// The kind's name in `protocol/maps` and JSON.
fn kind_name(kind: PowerUpKind) -> &'static str {
    match kind {
        PowerUpKind::Speed => "speed",
        PowerUpKind::Rapid => "rapid",
        PowerUpKind::Medkit => "medkit",
        PowerUpKind::Damage => "damage",
        PowerUpKind::Ricochet => "ricochet",
        PowerUpKind::Overshield => "overshield",
        PowerUpKind::Rally => "rally",
    }
}
