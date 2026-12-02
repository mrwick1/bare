//! The query of ranked find: normal form, similarity and the verdict on a match.
use std::collections::HashSet;

/// Phrases of a UI that mean one thing: (phrase, word, only for a button). Words are lower case.
const SYNONYMS: &[(&str, &str, bool)] = &[
    ("log in", "login", false), ("sign in", "login", false), ("signin", "login", false), ("log on", "login", false), ("logon", "login", false),
    ("sign up", "signup", false), ("register", "signup", false), ("create account", "signup", false),
    ("next page", "next", false), ("more", "next", false),
    ("find", "search", false),
    ("dismiss", "close", false), ("x", "close", false),
    ("send", "submit", true), ("save", "submit", true),
];

/// The top two weighted scores differ by at least this much for a `supported` match (default weights 1, 2 and 3).
/// On the held-out set, a present target leads by 0.75 or more, and an absent target ties at 0.
pub const EPSILON: f64 = 0.5;

fn stem(w: &str) -> &str {
    let long = |b: &&str| b.len() >= 4;
    let s = w.strip_suffix("ing").filter(long)
        .or_else(|| w.strip_suffix("ed").filter(long))
        .or_else(|| w.strip_suffix("es").filter(|b| b.ends_with(['s', 'x', 'z']) || b.ends_with("ch") || b.ends_with("sh")))
        .or_else(|| w.strip_suffix('s').filter(|b| b.len() >= 3 && !b.ends_with('s')))
        .unwrap_or(w);
    s.strip_suffix('e').filter(|b| b.len() >= 3).unwrap_or(s)
}

/// The words of a text: lower case, no punctuation, synonyms folded, stems.
pub fn words(text: &str, button: bool) -> HashSet<String> {
    let mut list: Vec<String> = text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect();
    let mut out = HashSet::new();
    let mut i = 0;
    while i < list.len() {
        let (word, next) = (list[i].as_str(), list.get(i + 1).map(String::as_str));
        let (mut one, mut two) = (None, None);
        // The first byte rejects most entries before the string compare.
        for &(key, to, _) in SYNONYMS.iter().filter(|e| e.0.as_bytes()[0] == word.as_bytes()[0] && (button || !e.2)) {
            match key.split_once(' ') {
                Some((first, second)) if first == word && next == Some(second) => two = Some(to),
                None if key == word => one = Some(to),
                _ => {}
            }
        }
        match two.or(one) {
            Some(to) => out.insert(stem(to).to_string()),
            // A word that the stem does not shorten moves into the set.
            None if stem(word).len() == word.len() => out.insert(std::mem::take(&mut list[i])),
            None => out.insert(stem(word).to_string()),
        };
        i += if two.is_some() { 2 } else { 1 };
    }
    out
}

fn trigrams(text: &str) -> HashSet<[char; 3]> {
    let list: Vec<_> = text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect();
    let chars: Vec<char> = format!("  {} ", list.join(" ")).chars().collect();
    chars.windows(3).map(|w| [w[0], w[1], w[2]]).collect()
}

/// A query in both normal forms: for a button, and for any other control.
pub struct Query {
    plain: HashSet<String>,
    button: HashSet<String>,
    grams: HashSet<[char; 3]>,
}

impl Query {
    pub fn new(text: &str) -> Self {
        Self { plain: words(text, false), button: words(text, true), grams: trigrams(text) }
    }

    fn side(&self, button: bool) -> &HashSet<String> {
        if button { &self.button } else { &self.plain }
    }

    /// The part of the query words that `text` has.
    pub fn overlap(&self, text: &str, button: bool) -> f64 {
        let q = self.side(button);
        words(text, button).intersection(q).count() as f64 / q.len().max(1) as f64
    }

    /// The part of the query words that the texts have together.
    pub fn coverage(&self, texts: &[&str], button: bool) -> f64 {
        let q = self.side(button);
        let have: HashSet<String> = texts.iter().flat_map(|t| words(t, button)).collect();
        q.intersection(&have).count() as f64 / q.len().max(1) as f64
    }

    /// The text has the words of the query and no more.
    pub fn exact(&self, text: &str, button: bool) -> bool {
        let w = words(text, button);
        !w.is_empty() && &w == self.side(button)
    }

    /// Character trigrams in common, over trigrams in all (0 to 1). It breaks ties.
    pub fn similarity(&self, text: &str) -> f64 {
        let t = trigrams(text);
        let both = self.grams.intersection(&t).count() as f64;
        both / ((self.grams.len() + t.len()) as f64 - both).max(1.0)
    }
}

/// `supported`: the top match shares words with the query by its name and leads the second by `EPSILON`. `insufficient_evidence`: no
/// match does. Else `ambiguous`. `margin` is `None` for a single candidate.
pub fn status(any_name: bool, top_name: bool, margin: Option<f64>) -> &'static str {
    if !any_name {
        "insufficient_evidence"
    } else if top_name && margin.is_none_or(|m| m >= EPSILON) {
        "supported"
    } else {
        "ambiguous"
    }
}

/// The fixed bin edges of the eight find features, in the order of `snap::Features::binned`: role, name and context overlap, margin,
/// tied-best count, candidate count, coverage, exact name. A value goes in bin `n` when `n` edges are at or below it, so a feature has
/// at most 8 bins. Training and inference share this table.
pub const BIN_EDGES: [&[f64]; 8] = [
    OVERLAP, OVERLAP, OVERLAP,
    &[1e-9, 0.25, 0.5, 0.75, 1.0, 2.0, 3.0],
    &[2.0, 3.0, 4.0, 5.0],
    &[2.0, 3.0, 4.0, 6.0, 11.0, 21.0, 41.0],
    OVERLAP,
    &[1.0],
];
const OVERLAP: &[f64] = &[1e-9, 0.3, 0.5, 0.6, 0.8, 1.0 - 1e-9];

/// The bin of `value` for feature `feature` (an index into `BIN_EDGES`).
pub fn bin(feature: usize, value: f64) -> u8 {
    BIN_EDGES[feature].iter().filter(|&&e| value >= e).count() as u8
}
