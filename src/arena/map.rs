use serde::Deserialize;

const MAP_JSON: &str = include_str!("../../protocol/map.json");

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Obstacle {
    Rect(Rect),
    /// Centered on `x`, `y`.
    Circle {
        x: f64,
        y: f64,
        r: f64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PowerUpKind {
    Speed,
    Rapid,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct PowerUpSpot {
    pub id: u8,
    pub kind: PowerUpKind,
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Spawns {
    pub gopherz: Rect,
    pub crustaceanz: Rect,
}

/// The shared arena from `protocol/map.json`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Map {
    pub width: f64,
    pub height: f64,
    pub spawns: Spawns,
    pub obstacles: Vec<Obstacle>,
    pub power_ups: Vec<PowerUpSpot>,
    #[serde(skip)]
    pub(super) cols: usize,
    /// For every grid square, the obstacles that overlap it.
    #[serde(skip)]
    pub(super) cells: Vec<Vec<usize>>,
}

impl Map {
    /// Parses the `protocol/map.json` compiled into the binary.
    ///
    /// # Errors
    ///
    /// Returns an error when the map file does not match this layout.
    pub fn load() -> serde_json::Result<Self> {
        let mut map: Self = serde_json::from_str(MAP_JSON)?;
        map.index();

        Ok(map)
    }
}
