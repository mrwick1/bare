//! Tests of the text that grows in place (`append_text_data`): the text, the UTF-16 length, the dead bytes and the buffer.

use super::*;

fn no_pins(_: &mut dyn FnMut(&mut Span)) {}

fn texts(doc: &mut Document, k: usize) -> (NodeId, Vec<NodeId>) {
    let root = doc.root();
    let html = doc.insert_element(root, None, "html", &[] as &[(&str, &str)]);
    let p = doc.insert_element(html, None, "p", &[("id", "keep")]);
    let mut v = Vec::new();
    for _ in 0..k {
        v.push(doc.create_text("seed"));
        doc.move_to(v[v.len() - 1], p, None);
        doc.insert_element(p, None, "i", &[] as &[(&str, &str)]);
    }
    (p, v)
}

fn text_of(doc: &Document, n: NodeId) -> String {
    match doc.data(n) {
        NodeData::Text(s) | NodeData::Comment(s) => doc.text(*s).to_string(),
        _ => unreachable!(),
    }
}

fn units(s: &str) -> u32 {
    s.encode_utf16().count() as u32
}

/// A small generator: the same sequence every run.
struct Rng(u64);
impl Rng {
    fn next(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) % n
    }
}

const PIECES: [&str; 6] = ["a", "xyz ", "é", "中€", "😀", "0123456789abcdef0123456789abcdef"];

#[test]
fn one_node_grows_in_place() {
    let mut doc = Document::new();
    let (_, t) = texts(&mut doc, 1);
    let mut want = String::from("seed");
    for _ in 0..3000 {
        doc.append_text_data(t[0], "0123456789", 10);
        want += "0123456789";
    }
    assert_eq!(text_of(&doc, t[0]), want);
    assert_eq!(doc.text_units(t[0]), units(&want));
    assert!(doc.text_bytes() < 2 * want.len() + 64, "{} bytes for {} live", doc.text_bytes(), want.len());
}

#[test]
fn nodes_that_take_turns_use_room_and_not_copies() {
    let mut doc = Document::new();
    let (_, t) = texts(&mut doc, 4);
    for i in 0..4000 {
        doc.append_text_data(t[i % 4], "0123456789", 10);
    }
    let live: usize = t.iter().map(|&n| text_of(&doc, n).len()).sum();
    assert_eq!(live, 4 * (4 + 10 * 1000));
    assert!(doc.text_bytes() < 5 * live + 1024, "{} bytes for {live} live", doc.text_bytes());
    for &n in &t {
        assert_eq!(doc.text_units(n), units(&text_of(&doc, n)));
    }
}

#[test]
fn random_appends_and_sets_match_strings() {
    for seed in 1..=8 {
        let mut doc = Document::new();
        let (_, t) = texts(&mut doc, 5);
        let mut want = vec![String::from("seed"); 5];
        let mut r = Rng(seed);
        for _ in 0..1500 {
            let i = r.next(5) as usize;
            let piece = PIECES[r.next(6) as usize];
            match r.next(10) {
                0 => {
                    let new = PIECES[r.next(6) as usize].repeat(r.next(40) as usize);
                    doc.set_text(t[i], &new);
                    want[i] = new;
                }
                1 => assert_eq!(doc.text_units(t[i]), units(&want[i])),
                _ => {
                    let times = 1 + r.next(3);
                    for _ in 0..times {
                        doc.append_text_data(t[i], piece, units(piece));
                        want[i] += piece;
                    }
                }
            }
        }
        for i in 0..5 {
            assert_eq!(text_of(&doc, t[i]), want[i], "seed {seed} node {i}");
            assert_eq!(doc.text_units(t[i]), units(&want[i]));
        }
        let live: usize = want.iter().map(|w| w.len()).sum();
        assert!(doc.live_text_bytes() >= live);
    }
}

#[test]
fn a_rebuild_drops_the_room_and_the_next_append_still_works() {
    let mut doc = Document::new();
    let (p, t) = texts(&mut doc, 3);
    let mut want = vec![String::from("seed"); 3];
    for i in 0..3000 {
        doc.append_text_data(t[i % 3], "abcdefghij", 10);
        want[i % 3] += "abcdefghij";
    }
    let live: usize = want.iter().map(|w| w.len()).sum();
    assert!(doc.text_bytes() > live, "the room is in the buffer");
    doc.reclaim(&[p], &mut no_pins, Free::Now);
    assert!(doc.text_bytes() <= live + 16, "a rebuild gives the room back: {} for {live}", doc.text_bytes());
    for i in 0..300 {
        doc.append_text_data(t[i % 3], "é", 1);
        want[i % 3] += "é";
    }
    for i in 0..3 {
        assert_eq!(text_of(&doc, t[i]), want[i]);
        assert_eq!(doc.text_units(t[i]), units(&want[i]));
    }
}

#[test]
fn the_watcher_reads_the_old_text_of_an_append() {
    use std::cell::RefCell;
    use std::rc::Rc;
    let mut doc = Document::new();
    let (_, t) = texts(&mut doc, 2);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    doc.set_watcher(Some(Box::new(move |d: &Document, c: Change| {
        if let Change::Text { node, old } = c {
            log.borrow_mut().push((node, d.text(old).to_string()));
        }
    })));
    let rev = doc.text_revision();
    doc.append_text_data(t[0], &"x".repeat(100), 100);
    doc.append_text_data(t[1], "b", 1);
    doc.append_text_data(t[0], "y", 1);
    doc.append_text_data(t[0], "", 0);
    assert_eq!(doc.text_revision(), rev + 4);
    let seen = seen.borrow();
    assert_eq!(seen.len(), 4);
    assert_eq!(seen[0], (t[0], "seed".to_string()));
    assert_eq!(seen[1], (t[1], "seed".to_string()));
    assert_eq!(seen[2], (t[0], format!("seed{}", "x".repeat(100))));
    assert_eq!(seen[3], (t[0], format!("seed{}y", "x".repeat(100))));
}

#[test]
fn a_comment_grows_and_other_nodes_do_nothing() {
    let mut doc = Document::new();
    let (p, _) = texts(&mut doc, 1);
    let c = doc.create_comment("c");
    doc.move_to(c, p, None);
    doc.append_text_data(c, "dd", 2);
    assert_eq!(text_of(&doc, c), "cdd");
    assert_eq!(doc.text_units(c), 3);
    let rev = doc.text_revision();
    doc.append_text_data(p, "no", 2);
    assert_eq!(doc.text_revision(), rev);
    assert_eq!(doc.text_units(p), 0);
}
