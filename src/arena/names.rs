//! The offensive-name filter. The word lists come from Gopher Swarm and match the client's
//! `src/lib/names.ts` and the Gopherz server, so every repo refuses the same names.

/// Rejected anywhere inside a word, even when dots, spaces, or digits hide them, as in "n.a.z.i" or "sh1t".
const OFFENSIVE_PARTS: &[&str] = &[
    "bastard", "bitch", "dildo", "faggot", "fuck", "hitler", "jizz", "nazi", "nigg", "penis", "porn", "pussy",
    "retard", "shit", "slut", "tranny", "twat", "vagina", "whore",
];

/// Rejected only as whole words, because they hide inside ordinary names such as "Cass" or "Scunthorpe".
const OFFENSIVE_WORDS: &[&str] = &[
    "anal", "ass", "asshole", "chink", "cock", "cum", "cunt", "dick", "dyke", "fag", "fags", "kike", "rape", "spic",
    "tit", "tits", "wank", "cunts", "dicks",
];

/// Whether `name` reads as a slur or profanity once its lookalike characters become the letters they
/// stand for. Other digits are dropped rather than splitting a word.
pub(super) fn is_offensive(name: &str) -> bool {
    let plain: String = name
        .to_lowercase()
        .chars()
        .filter_map(|c| match c {
            '0' => Some('o'),
            '1' | '!' => Some('i'),
            '3' => Some('e'),
            '4' | '@' => Some('a'),
            '5' | '$' => Some('s'),
            '7' => Some('t'),
            c if c.is_ascii_digit() => None,
            c => Some(c),
        })
        .collect();
    let words: Vec<&str> = plain
        .split(|c: char| !c.is_alphabetic())
        .filter(|word| !word.is_empty())
        .collect();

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
