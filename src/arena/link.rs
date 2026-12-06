use serde::{Deserialize, Serialize};

use super::frame::{DecodeError, Player, Reader, put_angle, put_count_u16, put_player, put_position};

const LINK_TICK_KIND: u8 = 16;
const MAX_LINK_PLAYERS: usize = 128;
pub(super) const MAX_LINK_EVENTS: usize = 1024;

/// One link event. See `protocol/PROTOCOL.md` for which server sends each one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase", rename_all_fields = "camelCase")]
pub enum Event {
    Bullet {
        bullet_id: u32,
        shooter_id: u32,
        x: f64,
        y: f64,
        angle: f64,
    },
    Special {
        player_id: u32,
    },
    Claim {
        power_up_id: u8,
        player_id: u32,
    },
    Pickup {
        power_up_id: u8,
        player_id: u32,
    },
    Spawn {
        power_up_id: u8,
    },
    Hit {
        bullet_id: u32,
        shooter_id: u32,
        victim_id: u32,
    },
    Kill {
        shooter_id: u32,
        victim_id: u32,
    },
}

impl Event {
    fn wire_type(&self) -> u8 {
        match self {
            Self::Bullet { .. } => 1,
            Self::Special { .. } => 2,
            Self::Claim { .. } => 3,
            Self::Pickup { .. } => 4,
            Self::Spawn { .. } => 5,
            Self::Hit { .. } => 6,
            Self::Kill { .. } => 7,
        }
    }
}

/// What one server tells the other each tick: its own faction's players and events. The engine
/// encodes ticks with borrowed names, like frames.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinkTick<N = String> {
    pub tick: u32,
    pub players: Vec<Player<N>>,
    pub events: Vec<Event>,
}

/// Appends `tick` to `buf`, dropping players and events over the caps.
pub fn encode_link_tick<N: AsRef<str>>(buf: &mut Vec<u8>, tick: &LinkTick<N>) {
    let players = &tick.players[..tick.players.len().min(MAX_LINK_PLAYERS)];
    let events = &tick.events[..tick.events.len().min(MAX_LINK_EVENTS)];

    buf.push(LINK_TICK_KIND);
    buf.extend_from_slice(&tick.tick.to_le_bytes());
    put_count_u16(buf, players.len());
    for player in players {
        put_player(buf, player);
    }
    put_count_u16(buf, events.len());
    for event in events {
        put_event(buf, event);
    }
}

/// Reads a link tick.
///
/// # Errors
///
/// Returns an error when the tick is malformed, over the caps, or has an unknown event.
pub fn decode_link_tick(data: &[u8]) -> Result<LinkTick, DecodeError> {
    let mut reader = Reader::new(data);
    reader.kind(LINK_TICK_KIND)?;
    let tick = reader.u32()?;

    let player_count = capped(reader.u16()?, "players", MAX_LINK_PLAYERS)?;
    let players = (0..player_count).map(|_| reader.player()).collect::<Result<_, _>>()?;

    let event_count = capped(reader.u16()?, "events", MAX_LINK_EVENTS)?;
    let events = (0..event_count)
        .map(|_| read_event(&mut reader))
        .collect::<Result<_, _>>()?;

    reader.finish()?;

    Ok(LinkTick { tick, players, events })
}

fn capped(count: u16, what: &'static str, cap: usize) -> Result<usize, DecodeError> {
    let count = usize::from(count);
    if count > cap {
        return Err(DecodeError::OverCap { what, count, cap });
    }

    Ok(count)
}

fn put_event(buf: &mut Vec<u8>, event: &Event) {
    buf.push(event.wire_type());
    match *event {
        Event::Bullet {
            bullet_id,
            shooter_id,
            x,
            y,
            angle,
        } => {
            buf.extend_from_slice(&bullet_id.to_le_bytes());
            buf.extend_from_slice(&shooter_id.to_le_bytes());
            put_position(buf, x);
            put_position(buf, y);
            put_angle(buf, angle);
        }
        Event::Special { player_id } => buf.extend_from_slice(&player_id.to_le_bytes()),
        Event::Claim { power_up_id, player_id } | Event::Pickup { power_up_id, player_id } => {
            buf.push(power_up_id);
            buf.extend_from_slice(&player_id.to_le_bytes());
        }
        Event::Spawn { power_up_id } => buf.push(power_up_id),
        Event::Hit {
            bullet_id,
            shooter_id,
            victim_id,
        } => {
            for id in [bullet_id, shooter_id, victim_id] {
                buf.extend_from_slice(&id.to_le_bytes());
            }
        }
        Event::Kill { shooter_id, victim_id } => {
            buf.extend_from_slice(&shooter_id.to_le_bytes());
            buf.extend_from_slice(&victim_id.to_le_bytes());
        }
    }
}

fn read_event(reader: &mut Reader<'_>) -> Result<Event, DecodeError> {
    Ok(match reader.u8()? {
        1 => Event::Bullet {
            bullet_id: reader.u32()?,
            shooter_id: reader.u32()?,
            x: reader.position()?,
            y: reader.position()?,
            angle: reader.angle()?,
        },
        2 => Event::Special {
            player_id: reader.u32()?,
        },
        3 => Event::Claim {
            power_up_id: reader.u8()?,
            player_id: reader.u32()?,
        },
        4 => Event::Pickup {
            power_up_id: reader.u8()?,
            player_id: reader.u32()?,
        },
        5 => Event::Spawn {
            power_up_id: reader.u8()?,
        },
        6 => Event::Hit {
            bullet_id: reader.u32()?,
            shooter_id: reader.u32()?,
            victim_id: reader.u32()?,
        },
        7 => Event::Kill {
            shooter_id: reader.u32()?,
            victim_id: reader.u32()?,
        },
        unknown => return Err(DecodeError::UnknownEvent(unknown)),
    })
}
