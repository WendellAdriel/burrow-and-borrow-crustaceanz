//! Troop tags from `protocol/tags.json`, such as "Brave Crab".

use std::collections::HashMap;
use std::sync::LazyLock;

use serde::Deserialize;

use super::Faction;

#[derive(Deserialize)]
struct Words {
    adjectives: Vec<String>,
    nouns: HashMap<Faction, Vec<String>>,
}

static WORDS: LazyLock<Words> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../protocol/tags.json")).expect("protocol/tags.json is invalid")
});

/// Joins a troop's adjective and noun, or "?" when either index is unknown.
#[must_use]
pub fn tag(faction: Faction, adjective: u8, noun: u8) -> String {
    let words = &*WORDS;
    let adjective = words.adjectives.get(usize::from(adjective));
    let noun = words.nouns.get(&faction).and_then(|nouns| nouns.get(usize::from(noun)));
    match (adjective, noun) {
        (Some(adjective), Some(noun)) => format!("{adjective} {noun}"),
        _ => "?".to_owned(),
    }
}

/// Picks a tag for a new troop of the faction.
pub(super) fn random_tag(faction: Faction) -> (u8, u8) {
    let words = &*WORDS;
    let nouns = words.nouns.get(&faction).map_or(1, Vec::len);
    // tags.json holds at most 256 words per list, so the casts cannot truncate.
    (
        fastrand::u8(..words.adjectives.len() as u8),
        fastrand::u8(..nouns as u8),
    )
}
