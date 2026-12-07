use std::fmt::Write;

use app::arena::{
    ARENAS, Battle, Dot, Event, Faction, Frame, LinkMessage, LinkTick, Map, Obstacle, Rect, ServerMessage, Troop,
    ViewerMessage, Zone, arena_for, decode_link_tick, encode_frame, encode_link_tick, encode_minimap, tag,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

#[derive(Deserialize)]
#[serde(bound = "T: DeserializeOwned")]
struct Vectors<T> {
    cases: Vec<Case<T>>,
    #[serde(default)]
    invalid: Vec<Invalid>,
}

#[derive(Deserialize)]
#[serde(bound = "T: DeserializeOwned")]
struct Case<T> {
    name: String,
    value: Value,
    decoded: T,
    hex: String,
}

#[derive(Deserialize)]
struct Invalid {
    name: String,
    hex: String,
}

#[derive(Deserialize)]
struct TextVectors {
    viewer: Vec<Value>,
    server: Vec<Value>,
    link: Vec<Value>,
    stats: Vec<Value>,
}

#[derive(Deserialize)]
struct Minimap {
    troops: Vec<VectorDot>,
}

/// A minimap dot in the vector files, where `null` stands for NaN, as JSON has no NaN.
#[derive(Deserialize)]
struct VectorDot {
    x: Option<f64>,
    y: Option<f64>,
    faction: u8,
}

impl VectorDot {
    fn dot(&self) -> Dot {
        Dot {
            x: self.x.unwrap_or(f64::NAN),
            y: self.y.unwrap_or(f64::NAN),
            faction: self.faction,
        }
    }
}

#[derive(Deserialize)]
struct TagCase {
    faction: Faction,
    adjective: u8,
    noun: u8,
    tag: String,
}

fn load<T: DeserializeOwned>(file: &str) -> T {
    let path = format!("{}/protocol/vectors/{file}", env!("CARGO_MANIFEST_DIR"));
    let data =
        std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("read {path}: {error} (run make protocol-sync)"));

    serde_json::from_str(&data).unwrap()
}

fn bytes(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut out, byte| {
        write!(out, "{byte:02x}").unwrap();
        out
    })
}

#[test]
fn frames_encode_to_the_golden_bytes() {
    for case in load::<Vectors<Frame>>("frame.json").cases {
        let mut buf = Vec::new();
        encode_frame(&mut buf, &serde_json::from_value::<Frame>(case.value).unwrap());

        assert_eq!(hex(&buf), case.hex, "{}", case.name);
    }
}

#[test]
fn minimaps_encode_to_the_golden_bytes() {
    for case in load::<Vectors<Minimap>>("minimap.json").cases {
        let mut buf = Vec::new();
        let minimap = serde_json::from_value::<Minimap>(case.value).unwrap();
        encode_minimap(&mut buf, &minimap.troops.iter().map(VectorDot::dot).collect::<Vec<_>>());

        assert_eq!(hex(&buf), case.hex, "{}", case.name);
    }
}

#[test]
fn tags_read_the_shared_words() {
    #[derive(Deserialize)]
    struct Tags {
        cases: Vec<TagCase>,
    }

    for case in load::<Tags>("tags.json").cases {
        assert_eq!(tag(case.faction, case.adjective, case.noun), case.tag);
    }
}

#[test]
fn link_ticks_round_trip_the_golden_bytes() {
    let vectors = load::<Vectors<LinkTick>>("link.json");

    for case in vectors.cases {
        let mut buf = Vec::new();
        encode_link_tick(&mut buf, &serde_json::from_value::<LinkTick>(case.value).unwrap());

        assert_eq!(hex(&buf), case.hex, "{}", case.name);
        assert_eq!(decode_link_tick(&buf).unwrap(), case.decoded, "{}", case.name);
    }
    for case in vectors.invalid {
        assert!(
            decode_link_tick(&bytes(&case.hex)).is_err(),
            "decoded invalid tick: {}",
            case.name
        );
    }
}

fn assert_round_trips<T: DeserializeOwned + serde::Serialize>(raw: &Value) {
    let message: T = serde_json::from_value(raw.clone()).unwrap();
    let encoded = serde_json::to_value(&message).unwrap();

    assert!(same(&encoded, raw), "{raw} encodes as {encoded}");
}

/// Compares JSON by value, so 3200 and 3200.0 are the same number.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => a.as_f64() == b.as_f64(),
        (Value::Array(a), Value::Array(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b)),
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(key, value)| b.get(key).is_some_and(|other| same(value, other)))
        }
        _ => a == b,
    }
}

#[test]
fn text_messages_match_the_vectors() {
    let vectors = load::<TextVectors>("text.json");

    vectors.viewer.iter().for_each(assert_round_trips::<ViewerMessage>);
    vectors.server.iter().for_each(assert_round_trips::<ServerMessage>);
    vectors.link.iter().for_each(assert_round_trips::<LinkMessage>);
    vectors.stats.iter().for_each(assert_round_trips::<Battle>);
}

#[test]
fn every_arena_keeps_everything_inside_and_mirrored() {
    for arena in ARENAS {
        let map = Map::load(arena).unwrap();
        let inside = |x: f64, y: f64, w: f64, h: f64| x >= 0.0 && y >= 0.0 && x + w <= map.width && y + h <= map.height;
        let mirrored = |x: f64| map.width - x;

        assert_eq!(map.arena, arena);
        assert_eq!((map.width, map.height), (8000.0, 5000.0));
        assert!(!map.obstacles.is_empty() && !map.power_ups.is_empty() && map.airdrops.len() == 6);
        for obstacle in &map.obstacles {
            let (fits, mirror) = match *obstacle {
                Obstacle::Rect(Rect { x, y, w, h }) => (
                    inside(x, y, w, h),
                    Obstacle::Rect(Rect {
                        x: mirrored(x) - w,
                        y,
                        w,
                        h,
                    }),
                ),
                Obstacle::Circle { x, y, r } => (
                    inside(x - r, y - r, 2.0 * r, 2.0 * r),
                    Obstacle::Circle { x: mirrored(x), y, r },
                ),
            };
            assert!(fits, "{arena}: {obstacle:?} leaves the arena");
            assert!(map.obstacles.contains(&mirror), "{arena}: {obstacle:?} has no mirror");
        }
        for spawn in [&map.spawns.gopherz, &map.spawns.crustaceanz] {
            assert!(
                inside(spawn.x, spawn.y, spawn.w, spawn.h),
                "{arena}: {spawn:?} leaves the arena"
            );
        }
        for (index, spot) in map.power_ups.iter().enumerate() {
            assert!(
                usize::from(spot.id) == index && inside(spot.x, spot.y, 0.0, 0.0),
                "{arena}: {spot:?}"
            );
            assert!(
                map.power_ups
                    .iter()
                    .any(|other| other.kind == spot.kind && other.x == mirrored(spot.x) && other.y == spot.y),
                "{arena}: {spot:?} has no mirror"
            );
        }
        for zone in &map.zones {
            let mirror = Zone {
                x: mirrored(zone.x) - zone.w,
                ..zone.clone()
            };
            assert!(
                inside(zone.x, zone.y, zone.w, zone.h),
                "{arena}: {zone:?} leaves the arena"
            );
            assert!(map.zones.contains(&mirror), "{arena}: {zone:?} has no mirror");
        }
        for drop in &map.airdrops {
            assert!(
                drop.x == map.width / 2.0 && inside(drop.x, drop.y, 0.0, 0.0),
                "{arena}: {drop:?}"
            );
        }
    }
}

#[test]
fn an_unknown_arena_does_not_load() {
    assert!(Map::load("moon").is_err());
}

#[derive(Deserialize)]
struct ArenaVectors {
    order: Vec<String>,
    cases: Vec<ArenaCase>,
}

#[derive(Deserialize)]
struct ArenaCase {
    battle: i64,
    arena: String,
}

#[test]
fn each_battle_is_fought_in_the_arena_of_its_hour() {
    let vectors = load::<ArenaVectors>("arenas.json");

    assert_eq!(vectors.order, ARENAS);
    for case in vectors.cases {
        assert_eq!(arena_for(case.battle), case.arena, "battle {}", case.battle);
    }
}

#[test]
fn bad_numbers_encode_safely() {
    let tick = LinkTick {
        tick: 1,
        troops: vec![Troop {
            id: 1,
            x: f64::NAN,
            y: f64::INFINITY,
            angle: f64::NEG_INFINITY,
            hp: 1,
            flags: 0,
            adjective: 0,
            noun: 0,
            class: 0,
        }],
        events: vec![Event::Bullet {
            bullet_id: 2,
            shooter_id: 1,
            x: 10.0,
            y: f64::NAN,
            angle: f64::NAN,
            class: 3,
            flags: 96,
        }],
    };
    let mut buf = Vec::new();

    encode_link_tick(&mut buf, &tick);

    let decoded = decode_link_tick(&buf).unwrap();
    let troop = &decoded.troops[0];
    assert_eq!((troop.x, troop.y, troop.angle), (0.0, 8191.875, 0.0));
    assert_eq!(
        decoded.events[0],
        Event::Bullet {
            bullet_id: 2,
            shooter_id: 1,
            x: 10.0,
            y: 0.0,
            angle: 0.0,
            class: 3,
            flags: 96,
        }
    );
}
