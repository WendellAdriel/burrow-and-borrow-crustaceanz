//! Text messages from `protocol/PROTOCOL.md`.

use serde::{Deserialize, Serialize};

use super::classes::{ClassTotals, PerClass};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Faction {
    Gopherz,
    Crustaceanz,
}

/// One server's live numbers. `tasks` counts Tokio tasks here and goroutines on Gopherz.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Meter {
    pub runtime: String,
    pub rss_bytes: u64,
    pub cpu_percent: f64,
    pub step_micros: f64,
    pub tasks: u64,
    pub bytes_per_second: u64,
    pub troops: u32,
    pub viewers: u32,
}

/// One faction's numbers in a battle.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Totals {
    pub alive: u32,
    pub peak_alive: u32,
    pub fielded: u32,
    pub reinforcements: u32,
    pub kills: u32,
    pub deaths: u32,
    pub shots: u32,
    pub hits: u32,
    pub specials: u32,
    pub special_effect: u32,
    pub power_ups: u32,
    pub average_lifespan_seconds: f64,
    pub classes: PerClass<ClassTotals>,
}

/// One server's meter over a battle: peaks and averages.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Runtime {
    pub runtime: String,
    pub peak_rss_bytes: u64,
    pub average_cpu_percent: f64,
    pub peak_cpu_percent: f64,
    pub average_step_micros: f64,
    pub peak_step_micros: f64,
    pub peak_tasks: u64,
    pub peak_troops: u32,
}

/// The troop with the most kills; `at` is the second of the battle it reached them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ace {
    pub id: u32,
    pub tag: String,
    pub faction: Faction,
    pub class: String,
    pub kills: u32,
    pub at: f64,
}

/// The troop that stayed alive the longest.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Veteran {
    pub id: u32,
    pub tag: String,
    pub faction: Faction,
    pub seconds: f64,
}

/// The widest gap in kills and who held it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Lead {
    pub faction: Faction,
    pub kills: u32,
}

/// The lead as Gopherz counts it for both sides.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LeadCount {
    pub changes: u32,
    pub biggest: Option<Lead>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PerFaction<T> {
    pub gopherz: T,
    pub crustaceanz: T,
}

/// A value each server may or may not have reported yet.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Reported<T> {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gopherz: Option<T>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crustaceanz: Option<T>,
}

/// The battle so far, sent to viewers and served by `GET /stats`. The peer's meter and the RTT are
/// left out while the link is down.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Battle {
    pub id: i64,
    pub arena: String,
    /// Set while the desert's sandstorm blows.
    pub sandstorm: bool,
    pub airdrop: Option<Airdrop>,
    pub started_at: String,
    pub ends_at: String,
    pub link_up: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_rtt_millis: Option<f64>,
    pub average_link_rtt_millis: f64,
    pub viewers: u32,
    pub lead_changes: u32,
    pub biggest_lead: Option<Lead>,
    pub factions: PerFaction<Totals>,
    pub ace: Option<Ace>,
    pub class_aces: PerClass<Option<Ace>>,
    pub veteran: Option<Veteran>,
    pub runtime: Reported<Runtime>,
    pub meters: Reported<Meter>,
}

/// The crate waiting on the map.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Airdrop {
    pub x: f64,
    pub y: f64,
    pub kind: String,
}

/// One faction's battle so far, sent over the link once a second and once more, `final`, when the
/// battle ends.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkStats {
    pub battle: i64,
    pub process: String,
    pub r#final: bool,
    pub totals: Totals,
    pub ace: Option<Ace>,
    pub class_aces: PerClass<Option<Ace>>,
    pub veteran: Option<Veteran>,
    pub viewers: u32,
    pub meter: Meter,
    pub runtime: Runtime,
    /// Sent only by Gopherz, which counts lead changes for both sides.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lead: Option<LeadCount>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ViewerMessage {
    /// The part of the map a viewer sees, sent whenever their camera moves.
    View { x: f64, y: f64, w: f64, h: f64 },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ServerMessage {
    Welcome {
        protocol: u8,
        server: Faction,
        arena: String,
    },
    Battle(Box<Battle>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum LinkMessage {
    Hello { protocol: u8, faction: Faction },
    Stats(Box<LinkStats>),
}
