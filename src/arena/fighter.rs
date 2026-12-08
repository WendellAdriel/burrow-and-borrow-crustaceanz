use std::sync::{Arc, Mutex, PoisonError};

use super::engine::active;
use super::tags::{random_tag, tag};
use super::{
    FLAG_DAMAGE, FLAG_OVERSHIELD, FLAG_PROTECTED, FLAG_RAPID, FLAG_REINFORCEMENT, FLAG_RICOCHET, FLAG_SHIELD,
    FLAG_SPEED, Faction, Troop,
};

/// What a troop's task decides each step: where to walk, where to aim, and whether to shoot or use
/// the special.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Input {
    pub(super) fire: bool,
    pub(super) special: bool,
    pub(super) move_angle: f64,
    pub(super) move_power: u8,
    pub(super) aim_angle: f64,
}

/// A troop's latest input. Its task writes it and the step reads it, without taking the world lock.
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

/// One Crustacean on the battlefield. Times are seconds on the world clock.
#[derive(Debug)]
pub(super) struct Fighter {
    pub(super) id: u32,
    pub(super) adjective: u8,
    pub(super) noun: u8,
    pub(super) class: u8,
    pub(super) reinforcement: bool,

    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) angle: f64,
    /// The troop's velocity, which ice only changes slowly.
    pub(super) vx: f64,
    pub(super) vy: f64,
    pub(super) hp: u8,
    pub(super) alive: bool,
    pub(super) born_at: f64,
    pub(super) protected_until: f64,
    pub(super) shield_until: f64,
    pub(super) speed_until: f64,
    pub(super) rapid_until: f64,
    pub(super) damage_until: f64,
    pub(super) ricochet_until: f64,
    /// The damage the troop's overshield still absorbs.
    pub(super) overshield: u8,
    pub(super) special_ready_at: f64,
    /// Healing short of a whole HP, kept for the next step.
    pub(super) heal_carry: f64,
    pub(super) next_fire_at: f64,
    pub(super) was_firing: bool,

    pub(super) controls: Arc<Controls>,
}

impl Fighter {
    pub(super) fn new(id: u32, reinforcement: bool) -> Self {
        let (adjective, noun) = random_tag(Faction::Crustaceanz);

        Self {
            id,
            adjective,
            noun,
            class: 0,
            reinforcement,
            x: 0.0,
            y: 0.0,
            angle: 0.0,
            vx: 0.0,
            vy: 0.0,
            hp: 0,
            alive: false,
            born_at: 0.0,
            protected_until: 0.0,
            shield_until: 0.0,
            speed_until: 0.0,
            rapid_until: 0.0,
            damage_until: 0.0,
            ricochet_until: 0.0,
            overshield: 0,
            special_ready_at: 0.0,
            heal_carry: 0.0,
            next_fire_at: 0.0,
            was_firing: false,
            controls: Arc::default(),
        }
    }

    /// The troop's name on the battlefield, such as "Brave Crab".
    pub(super) fn tag(&self) -> String {
        tag(Faction::Crustaceanz, self.adjective, self.noun)
    }

    /// The troop record flags at world time `now`.
    pub(super) fn flags(&self, now: f64) -> u8 {
        let mut flags = 0;
        if self.reinforcement {
            flags |= FLAG_REINFORCEMENT;
        }
        for (until, flag) in [
            (self.shield_until, FLAG_SHIELD),
            (self.protected_until, FLAG_PROTECTED),
            (self.speed_until, FLAG_SPEED),
            (self.rapid_until, FLAG_RAPID),
            (self.damage_until, FLAG_DAMAGE),
            (self.ricochet_until, FLAG_RICOCHET),
        ] {
            if active(now, until) {
                flags |= flag;
            }
        }
        if self.overshield > 0 {
            flags |= FLAG_OVERSHIELD;
        }

        flags
    }

    pub(super) fn record(&self, now: f64) -> Troop {
        Troop {
            id: self.id,
            x: self.x,
            y: self.y,
            angle: self.angle,
            hp: self.hp,
            flags: self.flags(now),
            adjective: self.adjective,
            noun: self.noun,
            class: self.class,
        }
    }
}
