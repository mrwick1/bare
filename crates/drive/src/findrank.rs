//! The learned ranker of find: a static word-vector table (model2vec `potion-base-8M`, MIT), a learned 256×256 projection and a logistic
//! regression over about 65 features per candidate. It runs only when `BARE_FIND_RANKER=model`. The data files come from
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
static PROJECTION: &[u8] = include_bytes!("../data/findrank/projection.f32");
static LINEAR: &str = include_str!("../data/findrank/linear.json");

pub struct Model {
    vocab: HashMap<&'static str, u32>,
    /// Row-major: a projected vector is `projection @ v`.
    projection: Vec<f32>,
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
        let projection = PROJECTION.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
        let json: serde_json::Value = serde_json::from_str(LINEAR).expect("linear.json");
        let list = |k: &str| json[k].as_array().expect("array").iter().map(|v| v.as_f64().expect("number") as f32).collect::<Vec<_>>();
        Model { vocab, projection, mean: list("mean"), scale: list("scale"), coef: list("coef"), intercept: json["intercept"].as_f64().expect("number") as f32 }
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

/// The vector of a text: the mean of the rows of its tokens, then length 1, then the projection. A text without tokens is the zero vector.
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
    let w = &model().projection;
    std::array::from_fn(|i| w[i * DIM..][..DIM].iter().zip(&mean).map(|(a, b)| a * b).sum())
}

/// Scale a vector to length 1. The zero vector stays zero.
fn unit(v: &mut [f32]) {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 0.0 {
        v.iter_mut().for_each(|x| *x /= norm);
    }
}
