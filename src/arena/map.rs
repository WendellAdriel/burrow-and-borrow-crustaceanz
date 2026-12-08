use serde::Deserialize;

/// The arenas in the order battles take them, one per UTC hour, with their maps.
pub const ARENAS: [&str; 5] = ["forest", "desert", "snow", "swamp", "ruins"];
const MAPS: [&str; 5] = [
    include_str!("../../protocol/maps/forest.json"),
    include_str!("../../protocol/maps/desert.json"),
    include_str!("../../protocol/maps/snow.json"),
    include_str!("../../protocol/maps/swamp.json"),
    include_str!("../../protocol/maps/ruins.json"),
];

/// The arena of the battle that starts at the Unix second `battle`.
#[must_use]
pub fn arena_for(battle: i64) -> &'static str {
    // A modulo of 5 always fits the index.
    ARENAS[battle.div_euclid(3600).rem_euclid(5) as usize]
}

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
    Medkit,
    Damage,
    Ricochet,
    Overshield,
    Rally,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ZoneKind {
    /// Troops slide on it.
    Ice,
    /// Troops wade through it slowly.
    Water,
}

/// A patch of terrain.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Zone {
    pub kind: ZoneKind,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// A place on the map, such as where an airdrop lands.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Spot {
    pub x: f64,
    pub y: f64,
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

/// A shared battlefield from `protocol/maps`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Map {
    pub arena: String,
    pub width: f64,
    pub height: f64,
    pub spawns: Spawns,
    pub obstacles: Vec<Obstacle>,
    pub power_ups: Vec<PowerUpSpot>,
    pub zones: Vec<Zone>,
    pub airdrops: Vec<Spot>,
    pub fog: bool,
    pub sandstorm: bool,
    #[serde(skip)]
    pub(super) cols: usize,
    /// For every grid square, the obstacles that overlap it.
    #[serde(skip)]
    pub(super) cells: Vec<Vec<usize>>,
}

impl Map {
    /// The kind of terrain zone at the point, `None` for plain ground.
    pub(super) fn zone_at(&self, x: f64, y: f64) -> Option<ZoneKind> {
        self.zones
            .iter()
            .find(|z| x >= z.x && x <= z.x + z.w && y >= z.y && y <= z.y + z.h)
            .map(|z| z.kind)
    }

    /// Parses the arena's map from `protocol/maps`, compiled into the binary.
    ///
    /// # Errors
    ///
    /// Returns an error for an unknown arena, or when the map file does not match this layout.
    pub fn load(arena: &str) -> serde_json::Result<Self> {
        let Some(index) = ARENAS.iter().position(|name| *name == arena) else {
            return Err(serde::de::Error::custom(format!("unknown arena {arena}")));
        };
        let mut map: Self = serde_json::from_str(MAPS[index])?;
        map.index();

        Ok(map)
    }
}
