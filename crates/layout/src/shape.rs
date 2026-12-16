//! Shaping of Malayalam (U+0D00 to U+0D7F) with rustybuzz, the Rust port of HarfBuzz.
//!
//! Malayalam needs shaping: a virama between two consonants makes one conjunct glyph (ക്ക), a vowel sign can go before its consonant
//! (കെ), and some vowel signs split in two parts around it (കൊ). The rest of `bare` has no shaping: the width of a text is the sum of
//! the widths of its letters (`font.rs`). So Malayalam is shaped one cluster at a time: a consonant, the consonants that a virama
//! joins to it, and its signs. The width of the cluster goes on its first letter, and the other letters are 0 (`font::widths`).
//! A line never breaks inside a cluster: the grapheme rules keep a conjunct whole (`text::grapheme_breaks`).
//!
//! The faces are subsets of Noto Sans Malayalam Regular and Bold (the Malayalam block, the joiners and the dotted circle, with their
//! layout tables; about 60 KB each; license in `data/fonts/OFL-Malayalam.txt`). Every face of `bare` draws Malayalam with them. Paint
//! draws the glyphs that `shape` gives (`bare_paint::glyphs`). A page with no Malayalam never reads the faces.
//!
//! A shaped cluster is kept in a cache for each thread, so a word that comes back is shaped once.

use crate::font::Units;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::OnceLock;

pub static REGULAR: &[u8] = include_bytes!("../../../data/fonts/NotoSansMalayalam-Regular-subset.ttf");
pub static BOLD: &[u8] = include_bytes!("../../../data/fonts/NotoSansMalayalam-Bold-subset.ttf");

/// The cache starts again from empty past this many clusters.
const MAX_CACHED: usize = 4096;

/// One glyph of a cluster, in 1/1000 em (the faces have 1000 units to the em): `x` from the start of the cluster, `y` up from the baseline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glyph {
    pub id: u16,
    pub x: i32,
    pub y: i32,
}

#[derive(Debug)]
pub struct Shaped {
    pub glyphs: Box<[Glyph]>,
    pub width: Units,
}

pub fn is_malayalam(c: char) -> bool {
    matches!(c as u32, 0xd00..=0xd7f)
}

fn is_consonant(c: char) -> bool {
    matches!(c as u32, 0xd15..=0xd3a)
}

/// A sign that belongs to the letter before it.
fn is_sign(c: char) -> bool {
    matches!(c as u32, 0xd00..=0xd03 | 0xd3b | 0xd3c | 0xd3e..=0xd44 | 0xd46..=0xd48 | 0xd4a..=0xd4d | 0xd57 | 0xd62 | 0xd63 | 0x200c | 0x200d)
}

/// The end (a byte offset) of the cluster that starts at `start`. A letter that is not Malayalam is a cluster of its own.
pub fn cluster_end(text: &str, start: usize) -> usize {
    let mut chars = text[start..].char_indices();
    let Some((_, mut prev)) = chars.next() else { return start };
    if !is_malayalam(prev) {
        return start + prev.len_utf8();
    }
    for (i, c) in chars {
        // ് (virama), ൎ (dot reph) and a zero-width joiner join the next consonant to the cluster.
        let joined = is_consonant(c) && matches!(prev, '\u{d4d}' | '\u{d4e}' | '\u{200d}');
        if !(joined || is_sign(c)) {
            return start + i;
        }
        prev = c;
    }
    text.len()
}

fn face(bold: bool) -> &'static rustybuzz::Face<'static> {
    static FACES: OnceLock<[rustybuzz::Face<'static>; 2]> = OnceLock::new();
    let faces = FACES.get_or_init(|| {
        let face = |data| rustybuzz::Face::from_slice(data, 0).expect("the built-in Malayalam font is a valid TrueType file");
        [face(REGULAR), face(BOLD)]
    });
    &faces[bold as usize]
}

/// The advance of one letter, as `hmtx` has it, with no shaping. 0 for a letter that the face lacks.
pub fn advance(bold: bool, c: char) -> Units {
    let f = face(bold);
    f.glyph_index(c).and_then(|g| f.glyph_hor_advance(g)).unwrap_or(0) as Units
}

/// The glyphs and the width of one cluster (`cluster_end`).
pub fn shape(bold: bool, cluster: &str) -> Rc<Shaped> {
    thread_local! {
        static CACHE: RefCell<[HashMap<Box<str>, Rc<Shaped>>; 2]> = RefCell::new([HashMap::new(), HashMap::new()]);
    }
    CACHE.with_borrow_mut(|caches| {
        let cache = &mut caches[bold as usize];
        if let Some(s) = cache.get(cluster) {
            return s.clone();
        }
        if cache.len() >= MAX_CACHED {
            cache.clear();
        }
        let mut buffer = rustybuzz::UnicodeBuffer::new();
        buffer.push_str(cluster);
        buffer.set_script(rustybuzz::script::MALAYALAM);
        buffer.set_direction(rustybuzz::Direction::LeftToRight);
        let out = rustybuzz::shape(face(bold), &[], buffer);
        let mut pen = 0;
        let glyphs = out
            .glyph_infos()
            .iter()
            .zip(out.glyph_positions())
            .map(|(info, pos)| {
                let g = Glyph { id: info.glyph_id as u16, x: pen + pos.x_offset, y: pos.y_offset };
                pen += pos.x_advance;
                g
            })
            .collect();
        let s = Rc::new(Shaped { glyphs, width: pen.max(0) as Units });
        cache.insert(cluster.into(), s.clone());
        s
    })
}
