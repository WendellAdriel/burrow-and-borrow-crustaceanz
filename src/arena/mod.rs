//! The Crustaceanz side of Total War and its wire protocol, shared with the client and the Gopherz
//! server through `protocol/`.

mod airdrop;
mod battle;
mod bots;
mod classes;
mod engine;
mod fighter;
mod frame;
mod game;
mod geometry;
mod link;
mod map;
mod messages;
mod peer;
mod tags;
#[cfg(test)]
mod tests;
mod view;

pub use battle::Clock;
pub use classes::{
    CLASS_GRUNT, CLASS_HEAVY, CLASS_MEDIC, CLASS_SCOUT, CLASS_SNIPER, Class, ClassTotals, PerClass, class_named,
    class_of,
};
pub use engine::{NotAdded, TICK_RATE};
pub use frame::{
    Bullet, CRUSTACEAN_BIT, DecodeError, Dot, FLAG_DAMAGE, FLAG_OVERSHIELD, FLAG_PROTECTED, FLAG_RAPID,
    FLAG_REINFORCEMENT, FLAG_RICOCHET, FLAG_SHIELD, FLAG_SPEED, FRAME_LINK_UP, Frame, PROTOCOL_VERSION, PowerUp, Troop,
    encode_frame, encode_minimap,
};
pub use game::{Game, Limits, Refused, Seat};
pub use link::{Event, LinkTick, decode_link_tick, encode_link_tick};
pub use map::{ARENAS, Map, Obstacle, PowerUpKind, PowerUpSpot, Rect, Spawns, Spot, Zone, ZoneKind, arena_for};
pub use messages::{
    Ace, Airdrop, Battle, Faction, Lead, LeadCount, LinkMessage, LinkStats, Meter, PerFaction, Reported, Runtime,
    ServerMessage, Totals, Veteran, ViewerMessage,
};
pub use tags::tag;
