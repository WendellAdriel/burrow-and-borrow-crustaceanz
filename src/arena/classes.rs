//! Troop classes from `protocol/PROTOCOL.md`, shared with the Gopherz server.

use serde::{Deserialize, Serialize};

pub const CLASS_GRUNT: u8 = 0;
pub const CLASS_HEAVY: u8 = 1;
pub const CLASS_SCOUT: u8 = 2;
pub const CLASS_SNIPER: u8 = 3;
pub const CLASS_MEDIC: u8 = 4;

/// One troop class's numbers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Class {
    pub name: &'static str,
    pub radius: f64,
    pub hp: u8,
    pub speed: f64,
    pub damage: u8,
    pub range: f64,
    pub fire_interval: f64,
    pub sight: f64,
    /// How close a bot lets the nearest enemy come before it sidesteps.
    pub keep_away: f64,
    /// Seconds an IP address waits between the troops of this class it adds.
    pub wait: f64,
}

const CLASSES: [Class; 5] = [
    Class {
        name: "grunt",
        radius: 20.0,
        hp: 100,
        speed: 260.0,
        damage: 20,
        range: 900.0,
        fire_interval: 0.25,
        sight: 900.0,
        keep_away: 300.0,
        wait: 1.0,
    },
    Class {
        name: "heavy",
        radius: 40.0,
        hp: 250,
        speed: 170.0,
        damage: 35,
        range: 900.0,
        fire_interval: 0.5,
        sight: 900.0,
        keep_away: 300.0,
        wait: 5.0,
    },
    Class {
        name: "scout",
        radius: 14.0,
        hp: 50,
        speed: 360.0,
        damage: 15,
        range: 700.0,
        fire_interval: 0.25,
        sight: 1300.0,
        keep_away: 300.0,
        wait: 2.0,
    },
    Class {
        name: "sniper",
        radius: 20.0,
        hp: 80,
        speed: 220.0,
        damage: 60,
        range: 1600.0,
        fire_interval: 1.25,
        sight: 1600.0,
        keep_away: 900.0,
        wait: 3.0,
    },
    Class {
        name: "medic",
        radius: 20.0,
        hp: 100,
        speed: 260.0,
        damage: 10,
        range: 700.0,
        fire_interval: 0.4,
        sight: 900.0,
        keep_away: 300.0,
        wait: 3.0,
    },
];

/// The most Heavies a side has alive at once.
pub(super) const MAX_HEAVIES: usize = 20;
/// How much of the gap to its wanted velocity a troop on ice closes a second.
pub(super) const ICE_GRIP: f64 = 2.0;
/// A troop's speed in water, as a share of its speed.
pub(super) const WATER_SLOW: f64 = 0.5;
/// Bot sight in fog or a sandstorm, as a share of the class's sight.
pub(super) const HAZE_SIGHT: f64 = 0.5;
/// A sandstorm blows for `STORM_FOR` seconds of every `STORM_EVERY`, from the start of the battle.
pub(super) const STORM_EVERY: f64 = 300.0;
pub(super) const STORM_FOR: f64 = 120.0;

/// The largest class radius, so a bullet's search covers every troop it can touch.
pub(super) const MAX_RADIUS: f64 = 40.0;
/// A Medic heals every other ally this close.
pub(super) const HEAL_RANGE: f64 = 150.0;
/// HP a second a Medic heals.
pub(super) const HEAL_RATE: f64 = 5.0;

/// The classes base troops take in turn, restarting each battle: 60% grunts and 10% of each other
/// class, the same on both sides.
pub(super) const BASE_ROTATION: [u8; 10] = [
    CLASS_GRUNT,
    CLASS_HEAVY,
    CLASS_GRUNT,
    CLASS_SCOUT,
    CLASS_GRUNT,
    CLASS_SNIPER,
    CLASS_GRUNT,
    CLASS_MEDIC,
    CLASS_GRUNT,
    CLASS_GRUNT,
];

/// The wire number of the class named `name`, or `None` for an unknown name.
#[must_use]
pub fn class_named(name: &str) -> Option<u8> {
    CLASSES
        .iter()
        .position(|class| class.name == name)
        .and_then(|index| u8::try_from(index).ok())
}

/// The class with the wire number `class`. An unknown number fights as a grunt.
#[must_use]
pub fn class_of(class: u8) -> Class {
    CLASSES.get(usize::from(class)).copied().unwrap_or(CLASSES[0])
}

/// One value for each class, sent as an object keyed by class name.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PerClass<T> {
    pub grunt: T,
    pub heavy: T,
    pub scout: T,
    pub sniper: T,
    pub medic: T,
}

impl<T> PerClass<T> {
    /// The value of `class`. An unknown class counts as a grunt.
    pub fn at(&mut self, class: u8) -> &mut T {
        match class {
            CLASS_HEAVY => &mut self.heavy,
            CLASS_SCOUT => &mut self.scout,
            CLASS_SNIPER => &mut self.sniper,
            CLASS_MEDIC => &mut self.medic,
            _ => &mut self.grunt,
        }
    }
}

/// One class's numbers for a faction in a battle.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClassTotals {
    pub fielded: u32,
    pub kills: u32,
    pub deaths: u32,
}
