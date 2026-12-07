use std::f64::consts::PI;

use serde::{Deserialize, Serialize};

/// Wire format version from `protocol/PROTOCOL.md`.
pub const PROTOCOL_VERSION: u8 = 3;

pub const FLAG_REINFORCEMENT: u8 = 1 << 0;
pub const FLAG_SHIELD: u8 = 1 << 1;
pub const FLAG_PROTECTED: u8 = 1 << 2;
pub const FLAG_SPEED: u8 = 1 << 3;
pub const FLAG_RAPID: u8 = 1 << 4;
pub const FLAG_DAMAGE: u8 = 1 << 5;
pub const FLAG_RICOCHET: u8 = 1 << 6;
pub const FLAG_OVERSHIELD: u8 = 1 << 7;

pub const FRAME_LINK_UP: u8 = 1 << 0;

/// Set on every Crustaceanz troop and bullet ID.
pub const CRUSTACEAN_BIT: u32 = 1 << 31;

const FRAME_KIND: u8 = 1;
const MINIMAP_KIND: u8 = 2;
const MAX_FRAME_TROOPS: usize = 600;
const MAX_FRAME_BULLETS: usize = 1024;
const MAX_FRAME_POWER_UPS: usize = 48;
const MAX_MINIMAP: usize = 2048;
const MINIMAP_CELL: f64 = 32.0;
const FIXED_SCALE: f64 = 8.0;
pub(super) const MAX_POSITION: f64 = 8191.875;

/// Why a binary message was rejected.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum DecodeError {
    #[error("message ends early")]
    Truncated,
    #[error("{0} trailing bytes")]
    TrailingBytes(usize),
    #[error("message kind {got}, want {want}")]
    Kind { got: u8, want: u8 },
    #[error("{count} {what}, over the cap of {cap}")]
    OverCap {
        what: &'static str,
        count: usize,
        cap: usize,
    },
    #[error("unknown event type {0}")]
    UnknownEvent(u8),
}

/// The troop record shared by viewer frames and the link tick. `adjective` and `noun` index the
/// words in `protocol/tags.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Troop {
    pub id: u32,
    pub x: f64,
    pub y: f64,
    pub angle: f64,
    pub hp: u8,
    pub flags: u8,
    pub adjective: u8,
    pub noun: u8,
    pub class: u8,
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

/// What one viewer sees in one frame: the troops, bullets and power-ups in their view.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Frame {
    pub tick: u32,
    pub flags: u8,
    pub ace: u32,
    pub veteran: u32,
    pub troops: Vec<Troop>,
    pub bullets: Vec<Bullet>,
    pub power_ups: Vec<PowerUp>,
}

/// One troop on the minimap, at world units; the encoder turns them into cells.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Dot {
    pub x: f64,
    pub y: f64,
    pub faction: u8,
}

/// Appends `frame` to `buf`, dropping troops, bullets, and power-ups over the caps.
pub fn encode_frame(buf: &mut Vec<u8>, frame: &Frame) {
    let troops = &frame.troops[..frame.troops.len().min(MAX_FRAME_TROOPS)];
    let bullets = &frame.bullets[..frame.bullets.len().min(MAX_FRAME_BULLETS)];
    let power_ups = &frame.power_ups[..frame.power_ups.len().min(MAX_FRAME_POWER_UPS)];

    buf.push(FRAME_KIND);
    buf.extend_from_slice(&frame.tick.to_le_bytes());
    buf.push(frame.flags);
    buf.extend_from_slice(&frame.ace.to_le_bytes());
    buf.extend_from_slice(&frame.veteran.to_le_bytes());
    put_count_u16(buf, troops.len());
    put_count_u16(buf, bullets.len());
    buf.push(u8::try_from(power_ups.len()).unwrap_or(u8::MAX));

    for troop in troops {
        put_troop(buf, troop);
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

/// Appends the minimap of `dots` to `buf`, dropping dots over the cap.
pub fn encode_minimap(buf: &mut Vec<u8>, dots: &[Dot]) {
    let dots = &dots[..dots.len().min(MAX_MINIMAP)];
    buf.push(MINIMAP_KIND);
    put_count_u16(buf, dots.len());
    for dot in dots {
        buf.extend_from_slice(&[cell(dot.x), cell(dot.y), dot.faction]);
    }
}

fn cell(value: f64) -> u8 {
    // Clamped first, so the cast cannot overflow. NaN casts to 0.
    (value.max(0.0) / MINIMAP_CELL).floor().min(f64::from(u8::MAX)) as u8
}

pub(super) fn put_troop(buf: &mut Vec<u8>, troop: &Troop) {
    buf.extend_from_slice(&troop.id.to_le_bytes());
    put_position(buf, troop.x);
    put_position(buf, troop.y);
    put_angle(buf, troop.angle);
    buf.extend_from_slice(&[troop.hp, troop.flags, troop.adjective, troop.noun, troop.class]);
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

    pub(super) fn troop(&mut self) -> Result<Troop, DecodeError> {
        Ok(Troop {
            id: self.u32()?,
            x: self.position()?,
            y: self.position()?,
            angle: self.angle()?,
            hp: self.u8()?,
            flags: self.u8()?,
            adjective: self.u8()?,
            noun: self.u8()?,
            class: self.u8()?,
        })
    }

    pub(super) fn finish(&self) -> Result<(), DecodeError> {
        match self.data.len() {
            0 => Ok(()),
            trailing => Err(DecodeError::TrailingBytes(trailing)),
        }
    }
}
