//! The offensive-name filter. The word lists come from Gopher Swarm and match the client's
//! `src/lib/names.ts` and the Gopherz server, so every repo refuses the same names.

use std::sync::LazyLock;

use regex::Regex;

/// Digits with no lookalike, in any script, and combining marks, which are dropped rather than splitting a word.
static DROPPED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\p{Nd}\p{M}]").unwrap());

/// Anything that is not a letter, which splits words. Unlike `char::is_alphabetic`, this matches the
/// letter class of the Go server and the client.
static NOT_LETTERS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\P{L}+").unwrap());

/// Rejected anywhere inside a word, even when dots, spaces, or digits hide them, as in "n.a.z.i" or "sh1t".
const OFFENSIVE_PARTS: &[&str] = &[
    "bastard", "bitch", "dildo", "faggot", "fuck", "hitler", "jizz", "nigg", "penis", "porn", "pussy", "retard",
    "shit", "slut", "tranny", "twat", "vagina", "whore",
];

/// Rejected only as whole words, because they hide inside ordinary names such as "Cass" or "Scunthorpe".
const OFFENSIVE_WORDS: &[&str] = &[
    "anal", "ass", "asshole", "chink", "cock", "cum", "cunt", "dick", "dyke", "fag", "fags", "kike", "nazi", "nazis",
    "rape", "spic", "tit", "tits", "wank", "cunts", "dicks",
];

/// Whether `name` reads as a slur or profanity once its lookalike characters become the letters they
/// stand for. Other digits, in any script, and combining marks are dropped rather than splitting a word.
pub(super) fn is_offensive(name: &str) -> bool {
    let lookalikes: String = name
        .to_lowercase()
        .chars()
        .map(|c| match c {
            '0' => 'o',
            '1' | '!' => 'i',
            '3' => 'e',
            '4' | '@' => 'a',
            '5' | '$' => 's',
            '7' => 't',
            c => c,
        })
        .collect();
    let plain = DROPPED.replace_all(&lookalikes, "");
    let words: Vec<&str> = NOT_LETTERS.split(&plain).filter(|word| !word.is_empty()).collect();

    spelled_out(&words)
        .iter()
        .any(|word| OFFENSIVE_WORDS.contains(&word.as_str()) || OFFENSIVE_PARTS.iter().any(|part| word.contains(part)))
}

/// Joins runs of single letters into one word, so "f u c k" is checked as "fuck" while "Push It"
/// stays two words.
fn spelled_out(words: &[&str]) -> Vec<String> {
    let mut joined = Vec::new();
    let mut run = String::new();
    for word in words {
        if word.chars().count() == 1 {
            run.push_str(word);
            continue;
        }
        if !run.is_empty() {
            joined.push(std::mem::take(&mut run));
        }
        joined.push((*word).to_owned());
    }
    if !run.is_empty() {
        joined.push(run);
    }

    joined
}
