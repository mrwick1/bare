//! The letters of Chinese, Japanese and Korean text that no rule of a font starts at.
//!
//! A line may break after almost each of these letters, so layout asks for the width of each one, and of each pair, and the table path (`face_analysis.rs`)
//! knows no such letter. A rule of `GSUB` or `GPOS` can only change a text at a glyph that its coverage holds. So a text of letters that no coverage
//! of a default rule holds is as wide as the sum of the advances. Most ideographs are such letters. Kana often are not: the font can kern them.

use crate::face_tables::Fx;
use std::collections::HashMap;
use std::hash::BuildHasherDefault;
use std::sync::Mutex;
use ttf_parser::opentype_layout::{Coverage, LayoutTable};
use ttf_parser::{gpos::PositioningSubtable, gsub::SubstitutionSubtable, Face, Tag};

/// The features that the shaper turns on for horizontal text in some script, as in HarfBuzz.
const ON: [&[u8; 4]; 23] = [
    b"rvrn", b"ltra", b"ltrm", b"rand", b"HARF", b"BUZZ", b"abvm", b"blwm", b"ccmp", b"locl", b"mark", b"mkmk", b"rlig", b"calt", b"clig", b"curs", b"dist", b"kern", b"liga", b"rclt", b"ljmo", b"vjmo", b"tjmo",
];

/// The most glyphs that the coverages of one font may name in all (a hostile font can point many rules at the same bytes).
const MAX_WORK: usize = 4_000_000;

/// Letters with no mark and no joining form: CJK punctuation, kana, ideographs, Hangul syllables and full-width forms.
pub(crate) fn is_wide(c: char) -> bool {
    matches!(c, '\u{3001}'..='\u{3029}' | '\u{3041}'..='\u{3096}' | '\u{30a0}'..='\u{30ff}' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{ac00}'..='\u{d7a3}' | '\u{ff01}'..='\u{ff60}')
}

pub(crate) struct Wide {
    /// One bit for each glyph: a default rule starts at it.
    touched: Box<[u64]>,
    /// The advances found so far. `None`: the font has no glyph, or a rule starts at it.
    pub(crate) known: Mutex<HashMap<char, Option<i32>, BuildHasherDefault<Fx>>>,
}

impl Wide {
    /// `None`: the font has no such letters, or its rules are not all in `GSUB` and `GPOS`.
    pub(crate) fn read(face: &Face) -> Option<Wide> {
        if !['一', '人', 'の', '가'].iter().any(|&c| face.glyph_index(c).is_some()) {
            return None;
        }
        if [b"kern", b"kerx", b"morx", b"mort", b"trak"].iter().any(|t| face.raw_face().table(Tag::from_bytes(t)).is_some()) {
            return None;
        }
        let mut w = Wide { touched: vec![0; usize::from(face.number_of_glyphs()).div_ceil(64)].into(), known: Mutex::default() };
        let mut work = MAX_WORK;
        if let Some(t) = face.tables().gsub {
            for l in lookups(&t, &mut work)? {
                for st in t.lookups.get(l)?.subtables.into_iter::<SubstitutionSubtable>() {
                    w.touch(&st.coverage(), &mut work)?;
                }
            }
        }
        if let Some(t) = face.tables().gpos {
            for l in lookups(&t, &mut work)? {
                for st in t.lookups.get(l)?.subtables.into_iter::<PositioningSubtable>() {
                    w.touch(&st.coverage(), &mut work)?;
                }
            }
        }
        Some(w)
    }

    fn touch(&mut self, c: &Coverage, work: &mut usize) -> Option<()> {
        let mut set = |from: u16, to: u16| {
            *work = work.checked_sub(1 + usize::from(to.saturating_sub(from)))?;
            for g in from..=to {
                if let Some(w) = self.touched.get_mut(usize::from(g) / 64) {
                    *w |= 1 << (g % 64);
                }
            }
            Some(())
        };
        match c {
            Coverage::Format1 { glyphs } => glyphs.into_iter().try_for_each(|g| set(g.0, g.0)),
            Coverage::Format2 { records } => records.into_iter().try_for_each(|r| set(r.start.0, r.end.0)),
        }
    }

    pub(crate) fn touched(&self, glyph: u32) -> bool {
        self.touched.get(glyph as usize / 64).is_none_or(|w| w >> (glyph % 64) & 1 != 0)
    }
}

/// The lookups of the default features of each script. `None`: too many, or the rules differ between the places of a variable font.
fn lookups(t: &LayoutTable, work: &mut usize) -> Option<Vec<u16>> {
    if t.variations.is_some() {
        return None;
    }
    let mut out = vec![];
    for l in t.scripts.into_iter().filter_map(|s| s.default_language) {
        let own = l.feature_indices.into_iter().filter_map(|i| t.features.get(i)).filter(|f| ON.iter().any(|o| Tag::from_bytes(o) == f.tag));
        for f in own.chain(l.required_feature.and_then(|i| t.features.get(i))) {
            *work = work.checked_sub(1 + usize::from(f.lookup_indices.len()))?;
            out.extend(f.lookup_indices);
        }
    }
    out.sort_unstable();
    out.dedup();
    Some(out)
}
