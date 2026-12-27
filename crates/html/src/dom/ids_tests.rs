//! The id index answers as a walk of the tree does, after random edits.

use super::*;

/// Many names, so most are unique and some repeat; the empty one is there too.
fn pick(rng: &mut Rng) -> String {
    match rng.below(40) {
        0 => String::new(),
        k => format!("i{k}"),
    }
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// The elements under `root` (not `root`) with the id, in tree order. The old walk.
fn walk(doc: &Document, root: NodeId, want: &str) -> Vec<NodeId> {
    fn go(doc: &Document, n: NodeId, want: &str, out: &mut Vec<NodeId>) {
        for c in doc.children(n) {
            if doc.attr(c, Atom::ID) == Some(want) {
                out.push(c);
            }
            go(doc, c, want, out);
        }
    }
    let mut out = Vec::new();
    go(doc, root, want, &mut out);
    out
}

fn inside(doc: &Document, mut n: NodeId, top: NodeId) -> bool {
    loop {
        if n == top {
            return true;
        }
        match doc.parent(n) {
            Some(p) => n = p,
            None => return false,
        }
    }
}

fn padded() -> Document {
    let mut doc = Document::new();
    let root = doc.root();
    for _ in 0..super::ids::MIN_NODES {
        doc.insert_element::<&str, &str>(root, None, "p", &[]);
    }
    // The first look-ups walk; the next one builds the index, so the edits of the tests are hooked.
    for _ in 0..=super::ids::FREE_WALKS {
        doc.find_id(root, "warm", &mut 0);
    }
    doc
}

/// A lookup that answers must give the first element of the walk. Gives whether it answered.
fn check(doc: &Document, root: NodeId, want: &str) -> bool {
    let all = walk(doc, root, want);
    let mut work = 0;
    match doc.find_id(root, want, &mut work) {
        Some(got) => {
            assert_eq!(got, all.first().copied(), "#{want} under {root:?}");
            true
        }
        None => false,
    }
}

fn run(seed: u64, poison: bool) {
    let mut rng = Rng(seed);
    let mut doc = padded();
    doc.set_poison(poison);
    let top = doc.root();
    // The nodes that the test still holds. Trees that no pool node is in are dead after a `reclaim`.
    let mut pool: Vec<NodeId> = vec![top];
    let frag = doc.create_fragment();
    pool.push(frag);
    let mut answered = 0;
    let mut asked = 0;
    for step in 0..2500 {
        let n = pool[rng.below(pool.len())];
        let is_el = matches!(doc.data(n), NodeData::Element { .. });
        match rng.below(12) {
            0 | 1 => {
                let id = pick(&mut rng);
                let attrs: Vec<(&str, &str)> = if rng.below(4) == 0 { vec![] } else { vec![("id", &id)] };
                let parent = if is_el || n == top || n == frag { n } else { top };
                let before = doc.children(parent).nth(rng.below(3));
                pool.push(doc.insert_element(parent, before, "div", &attrs));
            }
            2 => {
                let el = doc.create_element("span");
                if rng.below(3) > 0 {
                    doc.set_attr(el, "id", &pick(&mut rng));
                }
                pool.push(el);
            }
            3 if is_el => {
                let id = pick(&mut rng);
                doc.set_attr(n, "id", &id);
            }
            4 if is_el => {
                doc.remove_attr(n, "id");
            }
            5 if is_el => {
                let c = doc.clone_element(n);
                pool.push(c);
            }
            6 if n != top && n != frag => {
                doc.detach(n);
            }
            7 | 8 if n != top && n != frag => {
                let p = pool[rng.below(pool.len())];
                if matches!(doc.data(p), NodeData::Element { .. } | NodeData::Document | NodeData::ShadowRoot) && !inside(&doc, p, n) {
                    let before = doc.children(p).nth(rng.below(3));
                    doc.move_to(n, p, before);
                }
            }
            9 if is_el && doc.shadow_root(n).is_none() && rng.below(4) == 0 => {
                let r = doc.attach_shadow(n, true);
                pool.push(r);
            }
            10 if step % 7 == 0 => {
                // Forget a whole detached tree, then free the dead ones.
                let tops: Vec<NodeId> = pool.iter().copied().filter(|&p| p != top && p != frag && doc.parent(p).is_none() && doc.shadow_host(p).is_none()).collect();
                if let Some(&t) = tops.get(rng.below(tops.len().max(1))) {
                    pool.retain(|&p| !inside(&doc, p, t));
                }
                let live = pool.clone();
                // A host and its shadow root live and die together: the root is in the pool when the host is.
                doc.reclaim(&live, &mut |_| {}, if rng.below(2) == 0 { Free::Wait } else { Free::Now });
            }
            _ => {}
        }
        // A pool node whose tree died or whose slot is free is not asked about again: `reclaim` only frees trees that hold no pool node.
        for _ in 0..3 {
            let root = pool[rng.below(pool.len())];
            if matches!(doc.data(root), NodeData::Text(_) | NodeData::Comment(_)) {
                continue;
            }
            let want = format!("i{}", 1 + rng.below(45));
            asked += 1;
            answered += usize::from(check(&doc, root, &want));
        }
    }
    assert!(answered * 2 > asked, "the index answered {answered} of {asked}");
}

#[test]
fn the_index_equals_a_walk_after_random_edits() {
    for seed in [0x9e37_79b9_7f4a_7c15, 0x2545_f491_4f6c_dd1d, 7, 12345, 0xdead_beef_cafe_f00d, 99] {
        run(seed, false);
    }
}

#[test]
fn the_index_equals_a_walk_with_poison() {
    for seed in [0x1234_5678_9abc_def1, 42, 31337] {
        run(seed, true);
    }
}

#[test]
fn a_small_document_is_walked_and_a_large_one_is_not() {
    let mut doc = Document::new();
    let root = doc.root();
    doc.insert_element(root, None, "div", &[("id", "a")]);
    let mut work = 0;
    assert_eq!(doc.find_id(root, "a", &mut work), None, "walked");
    let mut doc = padded();
    let root = doc.root();
    let a = doc.insert_element(root, None, "div", &[("id", "a")]);
    let mut work = 0;
    assert_eq!(doc.find_id(root, "a", &mut work), Some(Some(a)));
    assert_eq!(doc.find_id(root, "zz", &mut work), Some(None));
}

#[test]
fn a_parser_cut_walks() {
    let mut doc = padded();
    let root = doc.root();
    let a = doc.insert_element(root, None, "div", &[("id", "a")]);
    let mut work = 0;
    assert_eq!(doc.find_id(root, "a", &mut work), Some(Some(a)));
    let cut = doc.parse_cut(a);
    assert_eq!(doc.find_id(root, "a", &mut work), None);
    doc.parse_open(&cut);
    doc.parse_close(cut);
    assert_eq!(doc.find_id(root, "a", &mut work), Some(Some(a)));
}

#[test]
fn the_first_in_tree_order_wins() {
    let mut doc = padded();
    let root = doc.root();
    let first = doc.insert_element(root, None, "div", &[("id", "x")]);
    let mut work = 0;
    assert_eq!(doc.find_id(root, "x", &mut work), Some(Some(first)));
    // A second one: two hits need the tree order, so the index does not answer.
    let second = doc.insert_element(root, Some(first), "div", &[("id", "x")]);
    assert_eq!(doc.find_id(root, "x", &mut work), None);
    assert_eq!(walk(&doc, root, "x"), [second, first]);
    doc.detach(second);
    assert_eq!(doc.find_id(root, "x", &mut work), Some(Some(first)));
    doc.detach(first);
    assert_eq!(doc.find_id(root, "x", &mut work), Some(None));
    doc.move_to(second, root, None);
    assert_eq!(doc.find_id(root, "x", &mut work), Some(Some(second)));
}
