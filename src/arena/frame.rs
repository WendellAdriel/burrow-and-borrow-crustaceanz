use std::f64::consts::PI;

use serde::{Deserialize, Serialize};

/// Wire format version from `protocol/PROTOCOL.md`.
pub const PROTOCOL_VERSION: u8 = 1;

pub const FLAG_HUMAN: u8 = 1 << 0;
pub const FLAG_SHIELD: u8 = 1 << 1;
pub const FLAG_PROTECTED: u8 = 1 << 2;
pub const FLAG_SPEED: u8 = 1 << 3;
pub const FLAG_RAPID: u8 = 1 << 4;

pub const FRAME_LINK_UP: u8 = 1 << 0;

/// Set on every Crustaceanz player and bullet ID.
pub const CRUSTACEAN_BIT: u32 = 1 << 31;

pub const MAX_NAME_BYTES: usize = 16;

const FRAME_KIND: u8 = 1;
const INPUT_KIND: u8 = 1;
const INPUT_SIZE: usize = 7;
const BUTTON_FIRE: u8 = 1 << 0;
const BUTTON_SPECIAL: u8 = 1 << 1;
const MAX_FRAME_PLAYERS: usize = 96;
const MAX_FRAME_BULLETS: usize = 256;
const MAX_FRAME_POWER_UPS: usize = 16;
const FIXED_SCALE: f64 = 16.0;
const MAX_POSITION: f64 = 4095.9375;

/// Why a binary message was rejected.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum DecodeError {
    #[error("message ends early")]
    Truncated,
    #[error("{0} trailing bytes")]
    TrailingBytes(usize),
    #[error("message kind {got}, want {want}")]
    Kind { got: u8, want: u8 },
    #[error("message of {0} bytes, want {INPUT_SIZE}")]
    Size(usize),
    #[error("{count} {what}, over the cap of {cap}")]
    OverCap {
        what: &'static str,
        count: usize,
        cap: usize,
    },
    #[error("name of {0} bytes is over the {MAX_NAME_BYTES} byte limit")]
    NameTooLong(usize),
    #[error("name is not UTF-8")]
    NameNotUtf8,
    #[error("unknown event type {0}")]
    UnknownEvent(u8),
}

/// The player record shared by client frames and the link tick. The engine encodes frames with
/// borrowed names (`Player<&str>`), so building one per client copies no strings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Player<N = String> {
    pub id: u32,
    pub x: f64,
    pub y: f64,
    pub angle: f64,
    pub hp: u8,
    pub flags: u8,
    pub name: N,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bullet {
    pub x: f64,
    pub y: f64,
    pub angle: f64,
    pub faction: u8,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PowerUp {
    pub id: u8,
    pub kind: u8,
    pub x: f64,
    pub y: f64,
}

/// What one player sees in one tick. `players[0]` is always the receiving player.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Frame<N = String> {
    pub tick: u32,
    pub flags: u8,
    pub special: u8,
    pub respawn: u8,
    pub score: u32,
    pub players: Vec<Player<N>>,
    pub bullets: Vec<Bullet>,
    pub power_ups: Vec<PowerUp>,
}

/// A player's controls, sent by the client whenever they change.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Input {
    pub fire: bool,
    pub special: bool,
    pub move_angle: f64,
    pub move_power: u8,
    pub aim_angle: f64,
}

/// Appends `frame` to `buf`, dropping players, bullets, and power-ups over the caps.
pub fn encode_frame<N: AsRef<str>>(buf: &mut Vec<u8>, frame: &Frame<N>) {
    let players = &frame.players[..frame.players.len().min(MAX_FRAME_PLAYERS)];
    let bullets = &frame.bullets[..frame.bullets.len().min(MAX_FRAME_BULLETS)];
    let power_ups = &frame.power_ups[..frame.power_ups.len().min(MAX_FRAME_POWER_UPS)];

    buf.push(FRAME_KIND);
    buf.extend_from_slice(&frame.tick.to_le_bytes());
    buf.extend_from_slice(&[frame.flags, frame.special, frame.respawn]);
    buf.extend_from_slice(&frame.score.to_le_bytes());
    put_count_u16(buf, players.len());
    put_count_u16(buf, bullets.len());
    buf.push(u8::try_from(power_ups.len()).unwrap_or(u8::MAX));

    for player in players {
        put_player(buf, player);
    }
    for bullet in bullets {
        put_position(buf, bullet.x);
        put_position(buf, bullet.y);
        put_angle(buf, bullet.angle);
        buf.push(bullet.faction);
    }
    for power_up in power_ups {
        buf.extend_from_slice(&[power_up.id, power_up.kind]);
        put_position(buf, power_up.x);
        put_position(buf, power_up.y);
    }
}

/// Reads a client input message.
///
/// # Errors
///
/// Returns an error when the message is not exactly one input.
pub fn decode_input(data: &[u8]) -> Result<Input, DecodeError> {
    let &[kind, buttons, move_low, move_high, move_power, aim_low, aim_high] = data else {
        return Err(DecodeError::Size(data.len()));
    };
    if kind != INPUT_KIND {
        return Err(DecodeError::Kind {
            got: kind,
            want: INPUT_KIND,
        });
    }

    Ok(Input {
        fire: buttons & BUTTON_FIRE != 0,
        special: buttons & BUTTON_SPECIAL != 0,
        move_angle: angle_from([move_low, move_high]),
        move_power,
        aim_angle: angle_from([aim_low, aim_high]),
    })
}

pub(super) fn put_player<N: AsRef<str>>(buf: &mut Vec<u8>, player: &Player<N>) {
    buf.extend_from_slice(&player.id.to_le_bytes());
    put_position(buf, player.x);
    put_position(buf, player.y);
    put_angle(buf, player.angle);
    buf.extend_from_slice(&[player.hp, player.flags]);
    if player.flags & FLAG_HUMAN == 0 {
        return;
    }

    let name = cut_name(player.name.as_ref());
    buf.push(u8::try_from(name.len()).unwrap_or(u8::MAX));
    buf.extend_from_slice(name.as_bytes());
}

/// Shortens `name` to [`MAX_NAME_BYTES`] without splitting a character.
#[must_use]
pub fn cut_name(name: &str) -> &str {
    let mut end = name.len().min(MAX_NAME_BYTES);
    while !name.is_char_boundary(end) {
        end -= 1;
    }

    &name[..end]
}

pub(super) fn put_count_u16(buf: &mut Vec<u8>, count: usize) {
    buf.extend_from_slice(&u16::try_from(count).unwrap_or(u16::MAX).to_le_bytes());
}

pub(super) fn put_position(buf: &mut Vec<u8>, value: f64) {
    // Clamped first, so the cast cannot overflow. NaN casts to 0.
    let fixed = (value.clamp(0.0, MAX_POSITION) * FIXED_SCALE).round() as u16;
    buf.extend_from_slice(&fixed.to_le_bytes());
}

pub(super) fn put_angle(buf: &mut Vec<u8>, angle: f64) {
    let scaled = angle * 32768.0 / PI;
    // Non-finite and huge angles encode as 0. Otherwise the cast to u16 wraps into 16 bits, as the encoding wants.
    let units = if scaled.is_finite() && scaled.abs() < 2f64.powi(62) {
        scaled.round() as i64 as u16
    } else {
        0
    };
    buf.extend_from_slice(&units.to_le_bytes());
}

fn angle_from(bytes: [u8; 2]) -> f64 {
    f64::from(i16::from_le_bytes(bytes)) * PI / 32768.0
}

/// Walks a binary message front to back.
pub(super) struct Reader<'a> {
    data: &'a [u8],
}

impl<'a> Reader<'a> {
    pub(super) fn new(data: &'a [u8]) -> Self {
        Self { data }
    }

    fn take<const N: usize>(&mut self) -> Result<[u8; N], DecodeError> {
        let (head, rest) = self.data.split_first_chunk::<N>().ok_or(DecodeError::Truncated)?;
        self.data = rest;

        Ok(*head)
    }

    pub(super) fn u8(&mut self) -> Result<u8, DecodeError> {
        Ok(self.take::<1>()?[0])
    }

    pub(super) fn u16(&mut self) -> Result<u16, DecodeError> {
        self.take().map(u16::from_le_bytes)
    }

    pub(super) fn u32(&mut self) -> Result<u32, DecodeError> {
        self.take().map(u32::from_le_bytes)
    }

    pub(super) fn position(&mut self) -> Result<f64, DecodeError> {
        Ok(f64::from(self.u16()?) / FIXED_SCALE)
    }

    pub(super) fn angle(&mut self) -> Result<f64, DecodeError> {
        self.take().map(angle_from)
    }

    pub(super) fn kind(&mut self, want: u8) -> Result<(), DecodeError> {
        match self.u8()? {
            got if got == want => Ok(()),
            got => Err(DecodeError::Kind { got, want }),
        }
    }

    pub(super) fn player(&mut self) -> Result<Player, DecodeError> {
        let mut player = Player {
            id: self.u32()?,
            x: self.position()?,
            y: self.position()?,
            angle: self.angle()?,
            hp: self.u8()?,
            flags: self.u8()?,
            name: String::new(),
        };
        if player.flags & FLAG_HUMAN == 0 {
            return Ok(player);
        }

        let length = usize::from(self.u8()?);
        if length > MAX_NAME_BYTES {
            return Err(DecodeError::NameTooLong(length));
        }
        let (name, rest) = self.data.split_at_checked(length).ok_or(DecodeError::Truncated)?;
        self.data = rest;
        player.name = std::str::from_utf8(name)
            .map_err(|_| DecodeError::NameNotUtf8)?
            .to_owned();

        Ok(player)
    }

    pub(super) fn finish(&self) -> Result<(), DecodeError> {
        match self.data.len() {
            0 => Ok(()),
            trailing => Err(DecodeError::TrailingBytes(trailing)),
        }
    }
}
