//! The arena's wire protocol, shared with the client and the Gopherz server through `protocol/`.

mod frame;
mod link;
mod map;
mod messages;

pub use frame::{
    Bullet, CRUSTACEAN_BIT, DecodeError, FLAG_HUMAN, FLAG_PROTECTED, FLAG_RAPID, FLAG_SHIELD, FLAG_SPEED,
    FRAME_LINK_UP, Frame, Input, MAX_NAME_BYTES, PROTOCOL_VERSION, Player, PowerUp, cut_name, decode_input,
    encode_frame,
};
pub use link::{Event, LinkTick, decode_link_tick, encode_link_tick};
pub use map::{Map, Obstacle, PowerUpKind, PowerUpSpot, Rect, Spawns};
pub use messages::{
    ClientMessage, Faction, FactionScore, FactionScores, Leader, LinkMessage, LinkScore, Meter, ServerMessage,
};
