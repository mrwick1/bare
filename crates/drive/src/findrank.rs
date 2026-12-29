//! The learned ranker of find: a static word-vector table (model2vec `potion-base-8M`, MIT, with a learned 256×256 projection already
//! applied to each row) and a logistic regression over about 65 features per candidate. It runs by default; `BARE_FIND_RANKER=off` turns it off. The data files come from
//! `tools/bench/ranking/export_ranker.py`; the features come from `tools/bench/ranking/ranker_lab.py`.
use bare_unicode::{find, nfd, props};
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

/// The width of a word vector.
const DIM: usize = 256;
const UNK: u32 = 1;
/// The tokens of one text: model2vec cuts here.
const MAX_TOKENS: usize = 512;
/// A word with more characters than this is one `[UNK]`.
const MAX_WORD: usize = 100;

static TABLE: &[u8] = include_bytes!("../data/findrank/table.f16");
static VOCAB: &str = include_str!("../data/findrank/vocab.txt");
static LINEAR: &str = include_str!("../data/findrank/linear.json");

pub struct Model {
    vocab: HashMap<&'static str, u32>,
    pub mean: Vec<f32>,
    pub scale: Vec<f32>,
    pub coef: Vec<f32>,
    pub intercept: f32,
}

/// The model, parsed on the first use.
pub fn model() -> &'static Model {
    static MODEL: OnceLock<Model> = OnceLock::new();
    MODEL.get_or_init(|| {
        let vocab = VOCAB.lines().enumerate().map(|(i, t)| (t, i as u32)).collect();
        let json: serde_json::Value = serde_json::from_str(LINEAR).expect("linear.json");
        let list = |k: &str| json[k].as_array().expect("array").iter().map(|v| v.as_f64().expect("number") as f32).collect::<Vec<_>>();
        Model { vocab, mean: list("mean"), scale: list("scale"), coef: list("coef"), intercept: json["intercept"].as_f64().expect("number") as f32 }
    })
}

/// An IEEE half as a float.
fn half(h: u16) -> f32 {
    let (sign, exp, frac) = ((h as u32 & 0x8000) << 16, (h >> 10) as u32 & 0x1f, h as u32 & 0x3ff);
    match exp {
        0 => f32::from_bits(sign) + frac as f32 * (-24f32).exp2() * if sign == 0 { 1.0 } else { -1.0 },
        31 => f32::from_bits(sign | 0x7f80_0000 | frac << 13),
        _ => f32::from_bits(sign | (exp + 112) << 23 | frac << 13),
    }
}

fn category(c: char) -> &'static str {
    find(props::GC, c as u32).map_or("Cn", |i| props::GC_CODES[i as usize])
}

/// The letters and the numbers of a text, by Unicode category. Most text of a page is ASCII: the table is for the rest.
fn alphanumeric(c: char) -> bool {
    if c.is_ascii() { c.is_ascii_alphanumeric() } else { category(c).starts_with(['L', 'N']) }
}

fn is_chinese(c: char) -> bool {
    matches!(c as u32, 0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0x20000..=0x2A6DF | 0x2A700..=0x2B73F | 0x2B740..=0x2B81F | 0x2B820..=0x2CEAF | 0xF900..=0xFAFF | 0x2F800..=0x2FA1F)
}

/// The BERT normalizer: clean the text, space the Chinese characters, strip the accents and lower the case.
fn normalize(text: &str) -> String {
    let mut clean = String::with_capacity(text.len());
    for c in text.chars() {
        let control = !matches!(c, '\t' | '\n' | '\r') && if c.is_ascii() { c.is_ascii_control() } else { matches!(category(c), "Cc" | "Cf" | "Cn" | "Co" | "Cs") };
        if c == '\0' || c == '\u{fffd}' || control {
            continue;
        }
        if c.is_whitespace() {
            clean.push(' ');
        } else if is_chinese(c) {
            clean.extend([' ', c, ' ']);
        } else {
            clean.push(c);
        }
    }
    if clean.is_ascii() {
        clean.make_ascii_lowercase();
        return clean;
    }
    nfd(&clean).chars().filter(|&c| category(c) != "Mn").flat_map(char::to_lowercase).collect()
}

/// The words of the BERT pre-tokenizer: split at whitespace, and each punctuation character is a word.
fn pretokenize(text: &str) -> Vec<&str> {
    let mut words = Vec::new();
    let mut start = None;
    for (i, c) in text.char_indices() {
        let punct = if c.is_ascii() { c.is_ascii_punctuation() } else { category(c).starts_with('P') };
        if c.is_whitespace() || punct {
            if let Some(s) = start.take() {
                words.push(&text[s..i]);
            }
            if punct {
                words.push(&text[i..i + c.len_utf8()]);
            }
        } else if start.is_none() {
            start = Some(i);
        }
    }
    if let Some(s) = start {
        words.push(&text[s..]);
    }
    words
}

/// The token ids of a word. WordPiece: the longest piece that is in the vocabulary, `##` before each piece but the first. A word with a
/// part that is in no piece is one `[UNK]`.
fn word_ids(word: &str) -> Vec<u32> {
    let vocab = &model().vocab;
    let (mut ids, mut piece) = (Vec::new(), String::new());
    let ends: Vec<usize> = word.char_indices().map(|(i, _)| i).chain([word.len()]).collect();
    let chars = ends.len() - 1;
    let mut start = 0;
    while chars <= MAX_WORD && start < chars {
        let found = (start + 1..=chars).rev().find_map(|end| {
            piece.clear();
            if start > 0 {
                piece.push_str("##");
            }
            piece.push_str(&word[ends[start]..ends[end]]);
            vocab.get(piece.as_str()).map(|&id| (id, end))
        });
        let Some((id, end)) = found else { break };
        ids.push(id);
        start = end;
    }
    if chars > MAX_WORD || start < chars { vec![UNK] } else { ids }
}

/// The token ids of a text, with `[UNK]` kept.
#[cfg(test)]
pub fn token_ids(text: &str) -> Vec<u32> {
    pretokenize(&normalize(text)).into_iter().flat_map(word_ids).collect()
}

/// Makes the vectors of the texts of one find. The texts of a page share most of their words: each word is cut into tokens once, and the
/// row of each token is read once.
#[derive(Default)]
pub struct Encoder {
    /// The tokens of a word, as places in `rows` (`None`: `[UNK]`).
    words: HashMap<String, Vec<Option<usize>>>,
    places: HashMap<u32, usize>,
    rows: Vec<[f32; DIM]>,
}

impl Encoder {
    /// The projected vector of a text, with length 1: the mean of the projected rows of its tokens. A text without tokens is the zero vector.
    pub fn embed(&mut self, text: &str) -> [f32; DIM] {
        let mut mean = [0f32; DIM];
        let mut left = MAX_TOKENS;
        for word in pretokenize(&normalize(text)) {
            if !self.words.contains_key(word) {
                let ids = word_ids(word).into_iter().map(|id| (id != UNK).then(|| self.place(id))).collect();
                self.words.insert(word.to_string(), ids);
            }
            for token in self.words[word].iter().take(left) {
                left -= 1;
                if let Some(i) = token {
                    mean.iter_mut().zip(&self.rows[*i]).for_each(|(m, x)| *m += x);
                }
            }
        }
        unit(&mut mean);
        mean
    }

    fn place(&mut self, id: u32) -> usize {
        *self.places.entry(id).or_insert_with(|| {
            let row = &TABLE[id as usize * DIM * 2..][..DIM * 2];
            self.rows.push(std::array::from_fn(|i| half(u16::from_le_bytes([row[2 * i], row[2 * i + 1]]))));
            self.rows.len() - 1
        })
    }
}

/// Scale a vector to length 1. The zero vector stays zero.
fn unit(v: &mut [f32]) {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 0.0 {
        v.iter_mut().for_each(|x| *x /= norm);
    }
}

const FILL: &[&str] = &[
    "the", "a", "an", "to", "of", "on", "in", "for", "with", "and", "or", "go", "click", "tap", "press", "hit", "select", "choose", "open", "find", "look",
    "navigate", "link", "button", "page", "menu", "tab", "item", "icon", "field", "option", "at", "by", "my", "your", "our", "me", "show", "use",
];
const CONTROL: &[&str] = &[
    "link", "button", "textbox", "searchbox", "combobox", "checkbox", "radio", "menuitem", "tab", "switch", "option", "slider", "spinbutton",
    "menuitemcheckbox", "menuitemradio", "treeitem",
];
const ROLES: [&str; 20] = [
    "link", "button", "textbox", "searchbox", "combobox", "checkbox", "menuitem", "tab", "heading", "img", "navigation", "group", "listitem", "generic",
    "region", "article", "search", "rowheader", "menu", "option",
];
const PLACES: [&str; 13] = ["navigation", "banner", "contentinfo", "main", "search", "form", "dialog", "listitem", "article", "row", "group", "region", "complementary"];
/// The roles that a word of the query asks for.
fn role_words(word: &str) -> &'static [&'static str] {
    match word {
        "button" => &["button"],
        "link" => &["link"],
        "tab" => &["tab"],
        "menu" => &["menuitem", "menu"],
        "field" => &["textbox", "searchbox", "combobox"],
        "box" => &["textbox", "searchbox", "combobox", "checkbox"],
        "checkbox" => &["checkbox"],
        _ => &[],
    }
}

/// The features of one candidate: 3 from `find` and 62 from the text, the place and the box.
pub const FEATURES: usize = 65;

/// What the ranker reads of one candidate of a find.
pub struct Input<'a> {
    pub role: &'a str,
    pub name: &'a str,
    pub context: &'a str,
    /// The `place()` text of the candidate, or empty.
    pub place: &'a str,
    pub flags: &'a [String],
    /// `[x, y, w, h]`.
    pub rect: [f32; 4],
    /// The weighted overlaps that `find` computed.
    pub bare: [f64; 3],
}

/// The words of a text in lower case, as Python `re.findall(r"\w+", s.lower())` finds them.
fn toks(lower: &str) -> impl Iterator<Item = &str> {
    lower.split(|c| c != '_' && !alphanumeric(c)).filter(|w| !w.is_empty())
}

/// The words without the `s` of a plural.
fn words(lower: &str) -> Vec<&str> {
    toks(lower).map(|w| if w.ends_with('s') && !w.ends_with("ss") && w.chars().count() > 3 { &w[..w.len() - 1] } else { w }).collect()
}

/// The words without the filler words. A text of filler words only keeps them.
fn content(ws: Vec<&str>) -> Vec<&str> {
    let kept: Vec<&str> = ws.iter().filter(|w| !FILL.contains(w)).copied().collect();
    if kept.is_empty() { ws } else { kept }
}

/// The words of the URL path of the `href=` flag.
fn href(flags: &[String]) -> String {
    let Some(f) = flags.iter().find_map(|f| f.strip_prefix("href=")) else { return String::new() };
    let path = f.to_lowercase();
    let path = path.split('?').next().unwrap_or_default();
    path.split(|c: char| !c.is_ascii_lowercase()).filter(|w| w.len() >= 2).collect::<Vec<_>>().join(" ")
}

/// The first `n` characters of a text.
fn head(text: &str, n: usize) -> &str {
    text.char_indices().nth(n).map_or(text, |(i, _)| &text[..i])
}

fn dot(a: &[f32; DIM], b: &[f32; DIM]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>() as f64
}

/// The feature rows of the candidates of one find, in order.
pub fn features(query: &str, cands: &[Input]) -> Vec<[f64; FEATURES]> {
    let lower = query.to_lowercase();
    let qc: HashSet<&str> = content(words(&lower)).into_iter().collect();
    let mut encoder = Encoder::default();
    let qv = encoder.embed(&content(toks(&lower).collect()).join(" "));
    // Names, names with context and paths repeat among the candidates of a find: each text is compared with the query once.
    let mut seen: HashMap<String, f64> = HashMap::new();
    let mut near = |text: &str| match seen.get(text) {
        Some(&x) => x,
        None => {
            let x = dot(&encoder.embed(text), &qv);
            seen.insert(text.to_string(), x);
            x
        }
    };
    let qroles: Vec<&str> = toks(&lower).flat_map(role_words).copied().collect();
    // How many words a text has, each once, and how many of them are in the query.
    let shared = |mut ws: Vec<&str>| {
        ws.sort_unstable();
        ws.dedup();
        (ws.len(), ws.iter().filter(|w| qc.contains(*w)).count())
    };
    let share = |both: usize| both as f64 / qc.len().max(1) as f64;
    // The candidates of a row have one context.
    let mut contexts: HashMap<&str, f64> = HashMap::new();
    let mut rows: Vec<[f64; FEATURES]> = Vec::with_capacity(cands.len());
    for c in cands {
        let lower = c.name.to_lowercase();
        let n = words(&lower);
        let count = n.len();
        let (ns, both) = shared(n);
        let link = href(c.flags);
        let hs = share(shared(words(&link)).1);
        let cx = *contexts.entry(c.context).or_insert_with(|| share(shared(words(&c.context.to_lowercase())).1));
        let (cov, prec) = (share(both), if ns == 0 { 0.0 } else { both as f64 / ns as f64 });
        let name = head(c.name, 200);
        let s1 = near(name);
        let s2 = near(head(&format!("{name} {}", c.context), 300));
        let s3 = if link.is_empty() { 0.0 } else { near(&link) };
        let [_, y, w, h] = c.rect.map(f64::from);
        let place = c.place.split(' ').next().unwrap_or_default();
        let mut f = [0.0; FEATURES];
        let head = [
            cov, prec, cov * prec, (ns == qc.len() && both == ns) as u8 as f64, cx, hs, (ns == 0) as u8 as f64, (count as f64).ln_1p(), s1, s2, s3,
            CONTROL.contains(&c.role) as u8 as f64, (!qroles.is_empty() && qroles.contains(&c.role)) as u8 as f64, (y < 0.0) as u8 as f64,
            (w * h).max(0.0).ln_1p(), y.clamp(0.0, 20000.0) / 20000.0, c.bare[0], c.bare[1], c.bare[2],
        ];
        f[..head.len()].copy_from_slice(&head);
        for (i, r) in ROLES.iter().enumerate() {
            f[19 + i] = (c.role == *r) as u8 as f64;
        }
        for (i, p) in PLACES.iter().enumerate() {
            f[39 + i] = (place == *p) as u8 as f64;
        }
        rows.push(f);
    }
    // For six columns: the gap to the best candidate of the find, and whether the candidate is the best.
    for (k, j) in [0, 1, 2, 8, 9, 10].into_iter().enumerate() {
        let max = rows.iter().map(|f| f[j]).fold(f64::NEG_INFINITY, f64::max);
        for f in &mut rows {
            f[52 + 2 * k] = f[j] - max;
            f[53 + 2 * k] = (f[j] >= max - 1e-9) as u8 as f64;
        }
    }
    let size = (cands.len() as f64).ln_1p();
    rows.iter_mut().for_each(|f| f[64] = size);
    rows
}

/// The chance that each candidate is the target: the logistic regression over its features.
pub fn probabilities(query: &str, cands: &[Input]) -> Vec<f64> {
    let m = model();
    features(query, cands)
        .iter()
        .map(|f| {
            let z: f64 = f.iter().enumerate().map(|(i, x)| (x - m.mean[i] as f64) / m.scale[i] as f64 * m.coef[i] as f64).sum::<f64>() + m.intercept as f64;
            1.0 / (1.0 + (-z).exp())
        })
        .collect()
}

/// The status thresholds of the model, set on out-of-fold probabilities of the ranker lab (7,860 finds; see
/// `docs/internal/progress/2026-12-03-find-model-status.md`). At these values the model makes no more `supported` errors than the rule.
pub const SUPPORTED: f64 = 0.86;
/// The lead of the top probability over the second for `supported`. The candidates of an `ambiguous` reply are those within this lead.
pub const LEAD: f64 = 0.5;
/// Below this top probability, no candidate fits the query.
pub const NOTHING: f64 = 0.05;

/// The match status of a ranked find from the top two probabilities (`second` is `None` for a single candidate).
pub fn status(best: f64, second: Option<f64>) -> &'static str {
    if best < NOTHING {
        "insufficient_evidence"
    } else if best >= SUPPORTED && second.is_none_or(|s| best - s >= LEAD) {
        "supported"
    } else {
        "ambiguous"
    }
}
