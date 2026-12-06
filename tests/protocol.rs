use std::fmt::Write;

use app::arena::{
    ClientMessage, Frame, Input, LinkMessage, LinkTick, Map, Obstacle, ServerMessage, decode_input, decode_link_tick,
    encode_frame, encode_link_tick,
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
    value: Option<T>,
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
    client: Vec<Value>,
    server: Vec<Value>,
    link: Vec<Value>,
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
        encode_frame(&mut buf, case.value.as_ref().unwrap());

        assert_eq!(hex(&buf), case.hex, "{}", case.name);
    }
}

#[test]
fn inputs_decode_from_the_golden_bytes() {
    let vectors = load::<Vectors<Input>>("input.json");

    for case in vectors.cases {
        assert_eq!(decode_input(&bytes(&case.hex)).unwrap(), case.decoded, "{}", case.name);
    }
    for case in vectors.invalid {
        assert!(
            decode_input(&bytes(&case.hex)).is_err(),
            "decoded invalid input: {}",
            case.name
        );
    }
}

#[test]
fn link_ticks_round_trip_the_golden_bytes() {
    let vectors = load::<Vectors<LinkTick>>("link.json");

    for case in vectors.cases {
        let mut buf = Vec::new();
        encode_link_tick(&mut buf, case.value.as_ref().unwrap());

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

    assert_eq!(&serde_json::to_value(&message).unwrap(), raw);
}

#[test]
fn text_messages_match_the_vectors() {
    let vectors = load::<TextVectors>("text.json");

    vectors.client.iter().for_each(assert_round_trips::<ClientMessage>);
    vectors.server.iter().for_each(assert_round_trips::<ServerMessage>);
    vectors.link.iter().for_each(assert_round_trips::<LinkMessage>);
}

#[test]
fn the_map_keeps_everything_inside_the_arena() {
    let map = Map::load().unwrap();
    let inside = |x: f64, y: f64, w: f64, h: f64| x >= 0.0 && y >= 0.0 && x + w <= map.width && y + h <= map.height;

    assert_eq!((map.width, map.height), (3000.0, 2000.0));
    assert!(!map.obstacles.is_empty() && !map.power_ups.is_empty());
    for obstacle in &map.obstacles {
        let fits = match *obstacle {
            Obstacle::Rect { x, y, w, h } => inside(x, y, w, h),
            Obstacle::Circle { x, y, r } => inside(x - r, y - r, 2.0 * r, 2.0 * r),
        };
        assert!(fits, "{obstacle:?} leaves the arena");
    }
    for spawn in [&map.spawns.gopherz, &map.spawns.crustaceanz] {
        assert!(inside(spawn.x, spawn.y, spawn.w, spawn.h), "{spawn:?} leaves the arena");
    }
    for (index, spot) in map.power_ups.iter().enumerate() {
        assert!(
            usize::from(spot.id) == index && inside(spot.x, spot.y, 0.0, 0.0),
            "{spot:?}"
        );
    }
}
