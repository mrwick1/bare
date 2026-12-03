//! The learned ranker of find: a static word-vector table (model2vec `potion-base-8M`, MIT, with a learned 256×256 projection already
//! applied to each row) and a logistic regression over about 65 features per candidate. It runs by default; `BARE_FIND_RANKER=off` turns it off. The data files come from
//! `tools/bench/ranking/export_ranker.py`; the features come from `tools/bench/ranking/ranker_lab.py`.
use bare_unicode::{find, nfd, props};
use std::collections::HashMap;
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

fn is_chinese(c: char) -> bool {
    matches!(c as u32, 0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0x20000..=0x2A6DF | 0x2A700..=0x2B73F | 0x2B740..=0x2B81F | 0x2B820..=0x2CEAF | 0xF900..=0xFAFF | 0x2F800..=0x2FA1F)
}

/// The BERT normalizer: clean the text, space the Chinese characters, strip the accents and lower the case.
fn normalize(text: &str) -> String {
    let mut clean = String::with_capacity(text.len());
    for c in text.chars() {
        let control = !matches!(c, '\t' | '\n' | '\r') && matches!(category(c), "Cc" | "Cf" | "Cn" | "Co" | "Cs");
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
    nfd(&clean).chars().filter(|&c| category(c) != "Mn").flat_map(char::to_lowercase).collect()
}

/// The words of the BERT pre-tokenizer: split at whitespace, and each punctuation character is a word.
fn pretokenize(text: &str) -> Vec<&str> {
    let mut words = Vec::new();
    let mut start = None;
    for (i, c) in text.char_indices() {
        let punct = c.is_ascii_punctuation() || category(c).starts_with('P');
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

/// The token ids of a text, with `[UNK]` kept. WordPiece: the longest piece that is in the vocabulary, `##` before each piece but the first.
pub fn token_ids(text: &str) -> Vec<u32> {
    let vocab = &model().vocab;
    let text = normalize(text);
    let mut ids = Vec::new();
    let mut piece = String::new();
    for word in pretokenize(&text) {
        let ends: Vec<usize> = word.char_indices().map(|(i, _)| i).chain([word.len()]).collect();
        let chars = ends.len() - 1;
        let mark = ids.len();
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
        if chars > MAX_WORD || start < chars {
            ids.truncate(mark);
            ids.push(UNK);
        }
    }
    ids
}

/// The projected vector of a text, with length 1: the mean of the projected rows of its tokens. A text without tokens is the zero vector.
pub fn embed(text: &str) -> [f32; DIM] {
    let mut ids = token_ids(text);
    ids.truncate(MAX_TOKENS);
    ids.retain(|&id| id != UNK);
    let mut mean = [0f32; DIM];
    for &id in &ids {
        let row = &TABLE[id as usize * DIM * 2..][..DIM * 2];
        for (m, b) in mean.iter_mut().zip(row.chunks_exact(2)) {
            *m += half(u16::from_le_bytes([b[0], b[1]]));
        }
    }
    unit(&mut mean);
    mean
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

/// The lower case words of a text, as Python `re.findall(r"\w+", s.lower())` finds them.
fn toks(text: &str) -> Vec<String> {
    let word = |c: char| c == '_' || category(c).starts_with(['L', 'N']);
    text.to_lowercase().split(|c| !word(c)).filter(|w| !w.is_empty()).map(String::from).collect()
}

fn words(text: &str) -> Vec<String> {
    toks(text)
        .into_iter()
        .map(|w| if w.chars().count() > 3 && w.ends_with('s') && !w.ends_with("ss") { w[..w.len() - 1].to_string() } else { w })
        .collect()
}

/// The words without the filler words. A text of filler words only keeps them.
fn content(ws: Vec<String>) -> Vec<String> {
    let kept: Vec<String> = ws.iter().filter(|w| !FILL.contains(&w.as_str())).cloned().collect();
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
    let qc: std::collections::HashSet<String> = content(words(query)).into_iter().collect();
    // Names, names with context and paths repeat among the candidates of a find: each text is encoded once.
    let mut seen: HashMap<String, [f32; DIM]> = HashMap::new();
    let mut vector = |text: &str| *seen.entry(text.to_string()).or_insert_with(|| embed(text));
    let qv = vector(&content(toks(query)).join(" "));
    let qroles: Vec<&str> = toks(query).iter().flat_map(|w| role_words(w)).copied().collect();
    let share = |set: &std::collections::HashSet<String>| qc.intersection(set).count() as f64 / qc.len().max(1) as f64;
    let mut rows: Vec<[f64; FEATURES]> = Vec::with_capacity(cands.len());
    for c in cands {
        let n = words(c.name);
        let ns: std::collections::HashSet<String> = n.iter().cloned().collect();
        let cx: std::collections::HashSet<String> = words(c.context).into_iter().collect();
        let link = href(c.flags);
        let hs: std::collections::HashSet<String> = words(&link).into_iter().collect();
        let (cov, prec) = (share(&ns), if ns.is_empty() { 0.0 } else { qc.intersection(&ns).count() as f64 / ns.len() as f64 });
        let name = head(c.name, 200);
        let s1 = dot(&vector(name), &qv);
        let s2 = dot(&vector(head(&format!("{name} {}", c.context), 300)), &qv);
        let s3 = if link.is_empty() { 0.0 } else { dot(&vector(&link), &qv) };
        let [_, y, w, h] = c.rect.map(f64::from);
        let place = c.place.split(' ').next().unwrap_or_default();
        let mut f = [0.0; FEATURES];
        let head = [
            cov, prec, cov * prec, (ns == qc) as u8 as f64, share(&cx), share(&hs), ns.is_empty() as u8 as f64, (n.len() as f64).ln_1p(), s1, s2, s3,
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
