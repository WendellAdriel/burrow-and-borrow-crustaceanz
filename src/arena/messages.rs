//! Text messages from `protocol/PROTOCOL.md`.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Faction {
    Gopherz,
    Crustaceanz,
}

/// One server's live numbers. `tasks` counts Tokio tasks here and goroutines on Gopherz.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Meter {
    pub runtime: String,
    pub rss_bytes: u64,
    pub cpu_percent: f64,
    pub step_micros: f64,
    pub tasks: u64,
    pub bytes_per_second: u64,
    pub players: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FactionScore {
    pub score: u32,
    pub players: u32,
    pub humans: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FactionScores {
    pub gopherz: FactionScore,
    pub crustaceanz: FactionScore,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Leader {
    pub name: String,
    pub faction: Faction,
    pub score: u32,
    pub bot: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinkScore {
    pub id: u32,
    pub name: String,
    pub score: u32,
    pub bot: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ClientMessage {
    Join {
        name: String,
    },
    /// Times the round trip; the server answers with `Pong` right after its next frame.
    Ping,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase", rename_all_fields = "camelCase")]
pub enum ServerMessage {
    Welcome {
        protocol: u8,
        id: u32,
        faction: Faction,
        name: String,
    },
    Death {
        killer: String,
        killer_faction: Faction,
    },
    Scores {
        factions: FactionScores,
        top: Vec<Leader>,
    },
    /// The peer's meter and the RTT are left out while the link is down.
    Meter {
        #[serde(skip_serializing_if = "Option::is_none")]
        gopherz: Option<Meter>,
        #[serde(skip_serializing_if = "Option::is_none")]
        crustaceanz: Option<Meter>,
        #[serde(skip_serializing_if = "Option::is_none")]
        link_rtt_millis: Option<f64>,
    },
    Pong,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum LinkMessage {
    Hello { protocol: u8, faction: Faction },
    Scores { players: Vec<LinkScore> },
    Meter { meter: Meter },
}

/// The shared arena for `GET /stats`. The other faction's meter and the RTT are left out while the
/// link is down.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    pub link_up: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link_rtt_millis: Option<f64>,
    pub factions: FactionScores,
    pub meters: Meters,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Meters {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gopherz: Option<Meter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crustaceanz: Option<Meter>,
}
