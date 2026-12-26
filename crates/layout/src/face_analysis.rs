//! Which letters the table path may do, read from the `GSUB` and `GPOS` rules of a font (`face_tables.rs`).
//!
//! A word of letters that no rule can change has the width of its advances plus the pair kerning of `GPOS`. The analysis finds the
//! letters for which this holds. A `GSUB` rule that can change a letter takes the letter out of the set. A ligature rule gives a
//! forbidden glyph sequence instead: a word that holds it goes to the shaper. A `GPOS` rule that is not a pair rule takes out the
//! letters that it covers. The analysis is conservative: a rule fires on a letter when each glyph that it needs is in the set.
//! It runs once for each font, on the loader side, and reads the default instance.

use ttf_parser::opentype_layout::{ClassDefinition, Coverage, LayoutTable};
use ttf_parser::{Face, GlyphId};
use std::cell::Cell;
use std::collections::HashSet;

/// A letter and its glyph.
pub(crate) type Entry = (char, GlyphId);

/// The steps that the analysis of one font may take. The offsets of a hostile font can point many rules at the same bytes, so the number of
/// rules is not bound by the file size. A font that needs more has no table path: the shaper does each word.
pub(crate) const MAX_WORK: usize = 20_000_000;

struct Work(Cell<usize>);

impl Work {
    /// Takes `n` steps. `false` when none are left.
    fn take(&self, n: usize) -> bool {
        self.0.set(self.0.get().saturating_sub(n));
        self.0.get() > 0
    }
}

/// The characters that the table path may take: ASCII, Latin-1, Latin Extended-A and the common punctuation of English text.
pub(crate) fn candidates() -> impl Iterator<Item = char> {
    let punctuation = [0x2013, 0x2014, 0x2018, 0x2019, 0x201a, 0x201c, 0x201d, 0x201e, 0x2022, 0x2026, 0x20ac, 0x2212, 0x2122];
    (0x20u32..0x7f).chain(0xa0..=0x17f).filter(|&c| c != 0xad).chain(punctuation).filter_map(char::from_u32)
}

fn tag(b: &[u8; 4]) -> ttf_parser::Tag {
    ttf_parser::Tag::from_bytes(b)
}

/// The lookup indexes of the features `on` of the `latn` and `DFLT` default language systems.
fn lookups_of(t: &LayoutTable, on: &[&[u8; 4]], work: &Work) -> Vec<u16> {
    let mut out = vec![];
    for st in [b"latn", b"DFLT"] {
        let Some(s) = t.scripts.find(tag(st)) else { continue };
        let Some(ls) = s.default_language else { continue };
        let mut feats: Vec<u16> = ls.feature_indices.into_iter().collect();
        if let Some(r) = ls.required_feature {
            feats.push(r);
        }
        for fi in feats {
            let Some(f) = t.features.get(fi) else { continue };
            if !work.take(1 + f.lookup_indices.len() as usize) {
                return vec![];
            }
            if on.iter().any(|o| tag(o) == f.tag) {
                out.extend(f.lookup_indices);
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// Chars of `set` that a default-on GSUB rule can change in a word made only of chars of `set`. Repeats until no rule can fire.
fn gsub_touched_set(face: &Face, set: &mut Vec<Entry>, forbidden: &mut Vec<Vec<u16>>, stop: &dyn Fn(&[Entry]) -> bool, work: &Work) {
    use ttf_parser::gsub::SubstitutionSubtable as St;
    use ttf_parser::opentype_layout::{ChainedContextLookup as Ch, ContextLookup as Cx};
    let Some(gsub) = face.tables().gsub else { return };
    let on: [&[u8; 4]; 10] = [b"ccmp", b"locl", b"rlig", b"liga", b"clig", b"calt", b"rclt", b"mark", b"mkmk", b"rvrn"];
    let lookups = lookups_of(&gsub, &on, work);
    loop {
        forbidden.clear();
        let a: HashSet<u16> = set.iter().map(|x| x.1 .0).collect();
        let ina = |g: u16| a.contains(&g);
        let any_in = |c: &Coverage| set.iter().any(|x| c.contains(x.1));
        let mut touched: HashSet<u16> = Default::default();
        let mark_cov = |c: &Coverage, touched: &mut HashSet<u16>| {
            for x in set.iter() {
                if c.contains(x.1) {
                    touched.insert(x.1 .0);
                }
            }
        };
        let class_has = |cd: &ClassDefinition, class: u16| set.iter().any(|x| cd.get(x.1) == class);
        let class_mark = |cd: &ClassDefinition, class: u16, touched: &mut HashSet<u16>| {
            for x in set.iter() {
                if cd.get(x.1) == class {
                    touched.insert(x.1 .0);
                }
            }
        };
        for &li in &lookups {
            let Some(l) = gsub.lookups.get(li) else { continue };
            for st in l.subtables.into_iter::<St>() {
                if !work.take(set.len()) {
                    return;
                }
                match st {
                    St::Single(_) | St::Multiple(_) | St::Alternate(_) => mark_cov(&st.coverage(), &mut touched),
                    St::Ligature(lg) => {
                        for x in set.iter() {
                            let Some(i) = lg.coverage.get(x.1) else { continue };
                            let Some(ls) = lg.ligature_sets.get(i) else { continue };
                            for k in 0..ls.len() {
                                let Some(lig) = ls.get(k) else { continue };
                                if !work.take(1 + lig.components.len() as usize) {
                                    return;
                                }
                                if lig.components.into_iter().all(|c| ina(c.0)) {
                                    let mut seq = vec![x.1 .0];
                                    seq.extend(lig.components.into_iter().map(|c| c.0));
                                    forbidden.push(seq);
                                }
                            }
                        }
                    }
                    St::ReverseChainSingle(r) => {
                        if !work.take((r.backtrack_coverages.len() as usize + r.lookahead_coverages.len() as usize) * set.len()) {
                            return;
                        }
                        if r.backtrack_coverages.into_iter().all(|c| any_in(&c)) && r.lookahead_coverages.into_iter().all(|c| any_in(&c)) {
                            mark_cov(&r.coverage, &mut touched);
                        }
                    }
                    St::Context(Cx::Format1 { coverage, sets }) => {
                        for x in set.iter() {
                            let Some(i) = coverage.get(x.1) else { continue };
                            let Some(rs) = sets.get(i) else { continue };
                            for k in 0..rs.len() {
                                let Some(r) = rs.get(k) else { continue };
                                if !work.take(1 + r.input.len() as usize) {
                                    return;
                                }
                                if r.input.into_iter().all(|g| ina(g)) {
                                    touched.insert(x.1 .0);
                                    for g in r.input.into_iter() {
                                        touched.insert(g);
                                    }
                                }
                            }
                        }
                    }
                    St::Context(Cx::Format2 { coverage, classes, sets }) => {
                        for x in set.iter() {
                            if !coverage.contains(x.1) {
                                continue;
                            }
                            let Some(rs) = sets.get(classes.get(x.1)) else { continue };
                            for k in 0..rs.len() {
                                let Some(r) = rs.get(k) else { continue };
                                if !work.take(1 + r.input.len() as usize * set.len()) {
                                    return;
                                }
                                if r.input.into_iter().all(|c| class_has(&classes, c)) {
                                    touched.insert(x.1 .0);
                                    for c in r.input.into_iter() {
                                        class_mark(&classes, c, &mut touched);
                                    }
                                }
                            }
                        }
                    }
                    St::Context(Cx::Format3 { coverage, coverages, .. }) => {
                        if !work.take(coverages.len() as usize * set.len()) {
                            return;
                        }
                        if any_in(&coverage) && coverages.into_iter().all(|c| any_in(&c)) {
                            mark_cov(&coverage, &mut touched);
                            for c in coverages.into_iter() {
                                mark_cov(&c, &mut touched);
                            }
                        }
                    }
                    St::ChainContext(Ch::Format1 { coverage, sets }) => {
                        for x in set.iter() {
                            let Some(i) = coverage.get(x.1) else { continue };
                            let Some(rs) = sets.get(i) else { continue };
                            for k in 0..rs.len() {
                                let Some(r) = rs.get(k) else { continue };
                                if !work.take(1 + r.input.len() as usize + r.backtrack.len() as usize + r.lookahead.len() as usize) {
                                    return;
                                }
                                if r.input.into_iter().chain(r.backtrack.into_iter()).chain(r.lookahead.into_iter()).all(|g| ina(g)) {
                                    touched.insert(x.1 .0);
                                    for g in r.input.into_iter() {
                                        touched.insert(g);
                                    }
                                }
                            }
                        }
                    }
                    St::ChainContext(Ch::Format2 { coverage, backtrack_classes, input_classes, lookahead_classes, sets }) => {
                        for x in set.iter() {
                            if !coverage.contains(x.1) {
                                continue;
                            }
                            let Some(rs) = sets.get(input_classes.get(x.1)) else { continue };
                            for k in 0..rs.len() {
                                let Some(r) = rs.get(k) else { continue };
                                if !work.take(1 + (r.input.len() as usize + r.backtrack.len() as usize + r.lookahead.len() as usize) * set.len()) {
                                    return;
                                }
                                if r.input.into_iter().all(|c| class_has(&input_classes, c)) && r.backtrack.into_iter().all(|c| class_has(&backtrack_classes, c)) && r.lookahead.into_iter().all(|c| class_has(&lookahead_classes, c)) {
                                    touched.insert(x.1 .0);
                                    for c in r.input.into_iter() {
                                        class_mark(&input_classes, c, &mut touched);
                                    }
                                }
                            }
                        }
                    }
                    St::ChainContext(Ch::Format3 { coverage, backtrack_coverages, input_coverages, lookahead_coverages, .. }) => {
                        if !work.take((backtrack_coverages.len() as usize + input_coverages.len() as usize + lookahead_coverages.len() as usize) * set.len()) {
                            return;
                        }
                        if any_in(&coverage) && backtrack_coverages.into_iter().all(|c| any_in(&c)) && input_coverages.into_iter().all(|c| any_in(&c)) && lookahead_coverages.into_iter().all(|c| any_in(&c)) {
                            mark_cov(&coverage, &mut touched);
                            for c in input_coverages.into_iter() {
                                mark_cov(&c, &mut touched);
                            }
                        }
                    }
                }
            }
        }
        if touched.is_empty() {
            return;
        }
        set.retain(|x| !touched.contains(&x.1 .0));
        if stop(set) {
            return;
        }
    }
}

/// Drops the chars that a non-pair rule of the kern / dist lookups can change (contextual or single positioning).
fn gpos_touched_set(face: &Face, set: &mut Vec<Entry>, work: &Work) {
    use ttf_parser::gpos::PositioningSubtable as P;
    use ttf_parser::opentype_layout::{ChainedContextLookup as Ch, ContextLookup as Cx};
    let Some(gpos) = face.tables().gpos else { return };
    for li in lookups_of(&gpos, &[b"kern", b"dist"], work) {
        let Some(l) = gpos.lookups.get(li) else { continue };
        for st in l.subtables.into_iter::<P>() {
            if !work.take(set.len()) {
                return;
            }
            let cov = match st {
                P::Pair(_) => continue,
                P::Single(s) => s.coverage(),
                P::Context(Cx::Format1 { coverage, .. } | Cx::Format2 { coverage, .. } | Cx::Format3 { coverage, .. }) => coverage,
                P::ChainContext(Ch::Format1 { coverage, .. } | Ch::Format2 { coverage, .. } | Ch::Format3 { coverage, .. }) => coverage,
                _ => continue,
            };
            // conservative: a rule that starts at any covered glyph may fire
            set.retain(|x| !cov.contains(x.1));
        }
    }
}

/// Does a kerning pair with the space glyph (first or second) have a value other than 0, against the glyphs of `set`?
fn space_in_gpos_pairs(gpos: &LayoutTable, lookups: &[u16], space: GlyphId, set: &[Entry], work: &Work) -> bool {
    use ttf_parser::gpos::{PairAdjustment, PositioningSubtable};
    let nz = |r: Option<(ttf_parser::gpos::ValueRecord, ttf_parser::gpos::ValueRecord)>| r.map(|(a, b)| a.x_advance != 0 || b.x_advance != 0 || a.x_advance_device.is_some() || b.x_advance_device.is_some()).unwrap_or(false);
    for &li in lookups {
        let Some(l) = gpos.lookups.get(li) else { continue };
        for st in l.subtables.into_iter::<PositioningSubtable>() {
            if !work.take(set.len()) {
                return true;
            }
            let PositioningSubtable::Pair(p) = st else { continue };
            match p {
                PairAdjustment::Format1 { coverage, sets } => {
                    if coverage.get(space).and_then(|i| sets.get(i)).map(|ps| set.iter().any(|x| nz(ps.get(x.1)))).unwrap_or(false) {
                        return true;
                    }
                    for x in set {
                        if coverage.get(x.1).and_then(|i| sets.get(i)).map(|ps| nz(ps.get(space))).unwrap_or(false) {
                            return true;
                        }
                    }
                }
                PairAdjustment::Format2 { coverage, classes, matrix } => {
                    if coverage.contains(space) && set.iter().any(|x| nz(matrix.get((classes.0.get(space), classes.1.get(x.1))))) {
                        return true;
                    }
                    if set.iter().any(|x| coverage.contains(x.1) && nz(matrix.get((classes.0.get(x.1), classes.1.get(space))))) {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// What the analysis finds in one font.
pub(crate) struct Analysis {
    /// The letters of the table path, with their glyphs, in code point order.
    pub set: Vec<Entry>,
    /// Glyph sequences that a ligature rule can join: a word that holds one goes to the shaper.
    pub forbidden: Vec<Vec<u16>>,
    /// The font kerns or ligates the space: the width of a word is then measured with its single neighbour spaces.
    pub space_kern: bool,
    /// ASCII letters that the analysis took out of the set (it stops past `max_dropped`, so the number is then only a lower bound).
    pub dropped_letters: usize,
    /// The font has `FeatureVariations`: another instance can use other rules, and the analysis reads only the default one.
    pub varies: bool,
}

pub(crate) fn analyse(face: &Face, max_dropped: usize, max_work: usize) -> Analysis {
    let mut set: Vec<Entry> = candidates().filter_map(|c| Some((c, face.glyph_index(c)?))).collect();
    let before: Vec<char> = set.iter().map(|e| e.0).collect();
    let mut forbidden = vec![];
    let dropped = |set: &[Entry]| before.iter().filter(|c| c.is_ascii_alphabetic() && !set.iter().any(|e| e.0 == **c)).count();
    // A font that loses more than `max_dropped` letters shapes every word, so the analysis stops as soon as it knows.
    let over = |set: &[Entry]| dropped(set) > max_dropped;
    let work = Work(Cell::new(max_work));
    gsub_touched_set(face, &mut set, &mut forbidden, &over, &work);
    if !over(&set) {
        gpos_touched_set(face, &mut set, &work);
    }
    forbidden.retain(|f| f.iter().all(|g| set.iter().any(|e| e.1.0 == *g)));
    let space = face.glyph_index(' ');
    let kern_lookups = face.tables().gpos.map(|g| lookups_of(&g, &[b"kern", b"dist"], &work)).unwrap_or_default();
    let space_kern = match (space, face.tables().gpos) {
        (Some(s), t) => t.is_some_and(|t| space_in_gpos_pairs(&t, &kern_lookups, s, &set, &work)) || forbidden.iter().any(|f| f.contains(&s.0)),
        _ => false,
    };
    // Out of steps: nothing is proven, so no letter may take the table path, and the spaces are measured.
    let (dropped_letters, space_kern) = if work.take(0) { (dropped(&set), space_kern) } else { (usize::MAX, true) };
    let tables = face.tables();
    let varies = tables.gsub.is_some_and(|t| t.variations.is_some()) || tables.gpos.is_some_and(|t| t.variations.is_some());
    Analysis { set, forbidden, space_kern, dropped_letters, varies }
}
