//! `outline`: the same lines and spans as before, in a number of steps that grows with the rows. The old function is kept here as the
//! reference.

use super::*;

fn old_outline(rows: &[Row], mark: bool, fold: bool) -> (Vec<String>, Vec<std::ops::Range<usize>>) {
    let link = |r: &Row| r.node.is_some() && !(mark && r.changed) && r.text.split_once("] ").is_some_and(|(_, t)| t.starts_with("link"));
    let (mut lines, mut spans) = (Vec::with_capacity(rows.len()), Vec::with_capacity(rows.len()));
    let mut i = 0;
    while i < rows.len() {
        let mut end = i + 1;
        if fold && link(&rows[i]) {
            while end < rows.len() && rows[end].depth == rows[i].depth && link(&rows[end]) {
                end += 1;
            }
        }
        let root = rows[..i].iter().rev().find(|r| r.depth < rows[i].depth).and_then(|r| r.text.strip_prefix("[e")).and_then(|t| t.split(']').next());
        if let (true, Some(root)) = (end - i >= FOLD, root) {
            let first: Vec<&str> = rows[i..i + 3].iter().map(|r| r.text.split_once(" \"").map_or("\"\"", |(_, n)| n)).collect();
            lines.push(format!("{}links x{} (first 3: {}) -> snapshot root=e{root}", indent(rows[i].depth), end - i, first.iter().map(|n| format!("\"{n}")).collect::<Vec<_>>().join(", ")));
        } else {
            end = i + 1;
            lines.push(rows[i].render(mark));
        }
        spans.push(i..end);
        i = end;
    }
    (lines, spans)
}

struct Rng(u64);

impl Rng {
    fn next(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

/// Random rows: runs of 0 to `max` links at a depth, with rows that have a ref, rows that have none, text runs and changed marks around them.
fn rows(rng: &mut Rng, max: usize, parts: usize) -> Vec<Row> {
    let node = bare_html::dom::Document::new().root();
    let (mut rows, mut n) = (Vec::new(), 0);
    let mut row = |rng: &mut Rng, depth: usize, kind: usize| {
        n += 1;
        let (text, node) = match kind {
            0 => (format!("[e{n}] link \"L{n}\""), Some(node)),
            1 => (format!("[e{n}] button \"B{n}\""), Some(node)),
            2 => (format!("[e{n}] list"), Some(node)),
            3 => ("main".to_string(), Some(node)),
            _ => (format!("\"T{n}\""), None),
        };
        Row { depth, text, changed: rng.next(8) == 0, node }
    };
    for _ in 0..parts {
        let depth = rng.next(4);
        for _ in 0..rng.next(max + 1) {
            let r = row(rng, depth, 0);
            rows.push(r);
        }
        for _ in 0..rng.next(3) {
            let (d, k) = (rng.next(4), 1 + rng.next(4));
            let r = row(rng, d, k);
            rows.push(r);
        }
    }
    rows
}

#[test]
fn the_outline_is_the_same_as_before_on_random_rows() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut folded = 0;
    for round in 0..400 {
        let rows = rows(&mut rng, [0, 5, 9, 20, 50][round % 5], 1 + round % 12);
        for (mark, fold) in [(true, true), (false, true), (true, false), (false, false)] {
            let (new, old) = (outline(&rows, mark, fold), old_outline(&rows, mark, fold));
            assert_eq!(new, old, "round {round}, mark {mark}, fold {fold}");
            folded += new.0.iter().filter(|l| l.contains("links x")).count();
        }
    }
    // The input reaches a folded run and a run that stays in the outline.
    assert!(folded > 500, "folded runs: {folded}");
}

fn flat(links: usize, parent: Option<&str>) -> Vec<Row> {
    let node = bare_html::dom::Document::new().root();
    let mut rows: Vec<Row> = parent.map(|t| Row { depth: 0, text: t.into(), changed: false, node: Some(node) }).into_iter().collect();
    let depth = parent.map_or(0, |_| 1);
    rows.extend((0..links).map(|n| Row { depth, text: format!("[e{}] link \"L{n}\"", n + 2), changed: false, node: Some(node) }));
    rows
}

fn work(rows: &[Row]) -> usize {
    WORK.with(|w| w.set(0));
    let _ = outline(rows, true, true);
    WORK.with(|w| w.get())
}

#[test]
fn a_long_run_with_no_root_costs_steps_in_step_with_its_links() {
    let (a, b) = (work(&flat(2000, None)), work(&flat(16000, None)));
    assert!(b <= a * 8 + 16 && b < 16000 * 4, "2000 links: {a} steps, 16000 links: {b} steps");
}

#[test]
fn a_run_with_a_root_stays_one_line_and_costs_steps_in_step_with_its_links() {
    let rows = flat(16000, Some("[e1] list"));
    let (lines, spans) = outline(&rows, true, true);
    assert_eq!((lines.len(), spans), (2, vec![0..1, 1..16001]));
    assert!(work(&rows) < 16000 * 4);
}

#[test]
fn many_short_runs_between_rows_of_their_depth_cost_steps_in_step_with_the_rows() {
    // 8 links and a button at depth 1, over and over, under a row with no ref: the root of each run is a row far above it.
    let node = bare_html::dom::Document::new().root();
    let rows = |runs: usize| -> Vec<Row> {
        let mut rows = vec![Row { depth: 0, text: "main".into(), changed: false, node: Some(node) }];
        for r in 0..runs {
            rows.extend((0..8).map(|n| Row { depth: 1, text: format!("[e{}] link \"L{n}\"", r * 9 + n + 2), changed: false, node: Some(node) }));
            rows.push(Row { depth: 1, text: format!("[e{}] button \"B\"", r * 9 + 10), changed: false, node: Some(node) });
        }
        rows
    };
    let (a, b) = (work(&rows(500)), work(&rows(4000)));
    assert!(b <= a * 8 + 16, "500 runs: {a} steps, 4000 runs: {b} steps");
    assert_eq!(outline(&rows(40), true, true), old_outline(&rows(40), true, true));
}
