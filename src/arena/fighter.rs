use std::sync::{Arc, Mutex, PoisonError};

use super::engine::{TIME_SLACK, active};
use super::names::is_offensive;
use super::{
    CRUSTACEAN_BIT, FLAG_HUMAN, FLAG_PROTECTED, FLAG_RAPID, FLAG_SHIELD, FLAG_SPEED, Faction, Input, Player, cut_name,
};

/// Shown for players who pick no name.
const ANONYMOUS_NAME: &str = "Nameless crab";

/// A player's latest controls. The socket task writes them and the step reads them, without
/// taking the world lock.
#[derive(Debug, Default)]
pub(super) struct Controls(Mutex<Input>);

impl Controls {
    pub(super) fn set(&self, input: Input) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = input;
    }

    pub(super) fn get(&self) -> Input {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// One Crustacean in the arena, human or bot. Times are seconds on the world clock.
#[derive(Debug)]
pub(super) struct Fighter {
    pub(super) id: u32,
    pub(super) name: String,
    pub(super) bot: bool,

    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) angle: f64,
    pub(super) hp: u8,
    pub(super) alive: bool,
    pub(super) score: u32,
    pub(super) respawn_at: f64,
    pub(super) protected_until: f64,
    pub(super) shield_until: f64,
    pub(super) speed_until: f64,
    pub(super) rapid_until: f64,
    pub(super) special_ready_at: f64,
    pub(super) next_fire_at: f64,
    pub(super) was_firing: bool,
    pub(super) killer: String,
    pub(super) killer_faction: Faction,

    pub(super) controls: Arc<Controls>,
}

impl Fighter {
    pub(super) fn new(id: u32, name: String, bot: bool) -> Self {
        Self {
            id,
            name,
            bot,
            x: 0.0,
            y: 0.0,
            angle: 0.0,
            hp: 0,
            alive: false,
            score: 0,
            respawn_at: 0.0,
            protected_until: 0.0,
            shield_until: 0.0,
            speed_until: 0.0,
            rapid_until: 0.0,
            special_ready_at: 0.0,
            next_fire_at: 0.0,
            was_firing: false,
            killer: String::new(),
            killer_faction: Faction::Gopherz,
            controls: Arc::default(),
        }
    }

    /// The player record flags at world time `now`.
    pub(super) fn flags(&self, now: f64) -> u8 {
        let mut flags = 0;
        if !self.bot {
            flags |= FLAG_HUMAN;
        }
        for (until, flag) in [
            (self.shield_until, FLAG_SHIELD),
            (self.protected_until, FLAG_PROTECTED),
            (self.speed_until, FLAG_SPEED),
            (self.rapid_until, FLAG_RAPID),
        ] {
            if active(now, until) {
                flags |= flag;
            }
        }

        flags
    }

    /// Whether bullets pass through this fighter right now.
    pub(super) fn untouchable(&self, now: f64) -> bool {
        active(now, self.shield_until) || active(now, self.protected_until)
    }

    pub(super) fn record(&self, now: f64) -> Player<&str> {
        Player {
            id: self.id,
            x: self.x,
            y: self.y,
            angle: self.angle,
            hp: self.hp,
            flags: self.flags(now),
            name: &self.name,
        }
    }

    /// Seconds until `deadline` in tenths, 0 once it has passed.
    pub(super) fn tenths(now: f64, deadline: f64) -> u8 {
        if !active(now, deadline) {
            return 0;
        }

        // Bounded by u8::MAX first, so the cast cannot overflow.
        ((deadline - now - TIME_SLACK) * 10.0).ceil().min(f64::from(u8::MAX)) as u8
    }
}

/// Trims a join name, drops control characters, falls back to a placeholder name when nothing is left
/// or the name is offensive, and cuts it to `MAX_NAME_BYTES` without splitting a character.
pub(super) fn clean_name(name: &str) -> String {
    let name: String = name.chars().filter(|c| !c.is_control()).collect();
    let name = cut_name(name.trim()).trim();
    if name.is_empty() || is_offensive(name) {
        return ANONYMOUS_NAME.to_owned();
    }

    name.to_owned()
}

/// Names a bot from its ID, as `protocol/PROTOCOL.md` specifies.
pub(super) fn bot_name(id: u32) -> String {
    if id & CRUSTACEAN_BIT != 0 {
        return format!("Ferris #{}", id & !CRUSTACEAN_BIT);
    }

    format!("Gopher #{id}")
}
