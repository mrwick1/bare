//! A sheet that a script changes (`insertRule`, a new text) as a list of pieces, each some whole rules: the pieces that stay the same keep their rules in the
//! rule set (`RuleSet::edit`), and only the new piece says which elements to style again. The rules of the pieces, one after the other, are the rules of the sheet.

use crate::browser_computed::PlanPart;
use bare_css::parser::rule_starts;
use std::rc::Rc;

/// More pieces than this for one sheet: start again with one piece.
const MAX_PIECES: usize = 512;
/// An unchanged stretch is cut at about this many bytes, so that the next change is in a small piece.
const PIECE: usize = 4096;

/// Cut each sheet of `new` as the same sheet is cut in `old`. `sizes`: how many parts of `old` each sheet has. The sheets are of the document, not of a shadow tree.
pub(crate) fn cut(old: &[PlanPart], sizes: &[u32], new: Vec<PlanPart>) -> (Vec<PlanPart>, Vec<u32>) {
    let mut rest = old;
    let sheets: Vec<&[PlanPart]> = sizes.iter().map(|&n| rest.split_off(..n as usize).expect("the sizes are of `old`")).collect();
    let start = sheets.iter().zip(&new).take_while(|(a, b)| same(a, b)).count();
    let end = sheets[start..].iter().rev().zip(new[start..].iter().rev()).take_while(|(a, b)| same(a, b)).count();
    let (went, came) = (sheets.len() - end, new.len() - end);
    let (mut parts, mut counts) = (Vec::with_capacity(old.len() + 2), Vec::with_capacity(new.len()));
    for (i, part) in new.into_iter().enumerate() {
        let had = parts.len();
        if i < start {
            parts.extend_from_slice(sheets[i]);
        } else if i >= came {
            parts.extend_from_slice(sheets[i - came + went]);
        } else if went == came && part.1.is_none() && sheets[i][0].1.is_none() {
            pieces(sheets[i], part, &mut parts);
        } else {
            parts.push(part);
        }
        counts.push((parts.len() - had) as u32);
    }
    (parts, counts)
}

fn same(pieces: &[PlanPart], sheet: &PlanPart) -> bool {
    if let [one] = pieces {
        return one == sheet;
    }
    let mut rest = sheet.2.as_bytes();
    sheet.1.is_none() && pieces.iter().all(|p| rest.strip_prefix(p.2.as_bytes()).map(|r| rest = r).is_some()) && rest.is_empty()
}

/// Where the rules of `text` start, and does a rule after `text` start a new one (no block, string or comment is open at the end)?
fn starts(text: &str) -> (Vec<usize>, bool) {
    let mut all = rule_starts(&format!("{text}a{{}}"));
    let closed = all.pop_if(|s| *s == text.len()).is_some();
    all.retain(|&s| s < text.len());
    (all, closed)
}

fn pieces(old: &[PlanPart], sheet: PlanPart, out: &mut Vec<PlanPart>) {
    let (had, text) = (out.len(), sheet.2.clone());
    // The pieces that stay at the start and at the end.
    let (mut a, mut from) = (0, 0);
    while let Some(p) = old.get(a).filter(|p| text.as_bytes()[from..].starts_with(p.2.as_bytes())) {
        (a, from) = (a + 1, from + p.2.len());
    }
    // A cut is always between two rules, but the end of a sheet can be inside one.
    if a == old.len() && !starts(&old[a - 1].2).1 {
        (a, from) = (a - 1, from - old[a - 1].2.len());
    }
    let (mut b, mut to) = (old.len(), text.len());
    while b > a && text.as_bytes()[from..to].ends_with(old[b - 1].2.as_bytes()) {
        (b, to) = (b - 1, to - old[b - 1].2.len());
    }
    let (mut rules, closed) = starts(&text[from..to]);
    if !closed && b < old.len() {
        (b, to) = (old.len(), text.len());
        rules = starts(&text[from..to]).0;
    }
    // The rules that stay in the pieces between them.
    let (was, now) = (old[a..b].iter().map(|p| p.2.as_str()).collect::<String>(), &text[from..to]);
    let head = was.bytes().zip(now.bytes()).take_while(|(x, y)| x == y).count();
    let tail = was.as_bytes()[head..].iter().rev().zip(now.as_bytes()[head..].iter().rev()).take_while(|(x, y)| x == y).count();
    let lo = rules.iter().rev().copied().find(|&s| s <= head).unwrap_or(0);
    let hi = rules.iter().copied().find(|&s| s >= lo && s >= now.len() - tail).unwrap_or(now.len());
    let mut put = |text: &str| {
        if !text.is_empty() {
            out.push((sheet.0, None, Rc::new(text.to_string())));
        }
    };
    let mut last = 0;
    let size = PIECE.max(text.len() / 64);
    for s in rules.into_iter().chain([now.len()]) {
        if s == lo || s == hi || s == now.len() || s - last >= size && !(lo..hi).contains(&s) {
            put(&now[last..s]);
            last = s;
        }
    }
    out.splice(had..had, old[..a].iter().cloned());
    out.extend_from_slice(&old[b..]);
    if out.len() == had || out.len() - had > MAX_PIECES {
        out.truncate(had);
        out.push(sheet);
    }
}
