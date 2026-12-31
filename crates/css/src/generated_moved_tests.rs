//! `generated::sync` after a restyle makes only the boxes that moved. The result is that of a `sync` with new styles.

use bare_html::dom::{DAMAGE_FRAME, Document, NodeData, NodeId};

use crate::cascade::{RuleSet, Styles};
use crate::generated::sync;
use crate::restyle_part_tests::{elements, page, restyle};
use crate::values::Property;

const PLAIN: &str = "
    .a::before { content: 'a' } .b::after { content: 'b' } .a.b::before { content: 'ab'; color: red } .d { display: none }
    .on .a::after { content: 'on' } .e::before { content: 'x'; display: none } p { color: blue } .c { color: green }";
const COUNTS: &str = "
    .a::before { content: counter(n) '.'; counter-increment: n } .b { counter-reset: n } .c { counter-increment: n 2 } .d { display: none }
    .b::after { content: close-quote } .a.b::before { content: open-quote; color: red } .e::before { content: counters(list-item, '-') }
    .on .a::after { content: 'on' } .f { display: list-item } p { color: blue }";
const ATTRS: &str = ".a::before { content: attr(data-x) } .b::after { content: attr(title) 'b' } .d { display: none } .c::first-letter { color: red } .on .a { color: green }";
const CLASSES: [&str; 10] = ["a", "b", "c", "d", "e", "f", "a b", "on", "c f", ""];

/// The text and the style of each `::before` and `::after` box that the document shows, and the first letters.
fn boxes(doc: &Document, st: &Styles) -> (Vec<String>, Vec<(u32, (u32, u32))>) {
    // Kept styles hold the box of an element that left the tree.
    let live = elements(doc);
    let mut out: Vec<_> = doc
        .shown_pseudo()
        .into_iter()
        .filter(|b| live.contains(&b.0))
        .map(|(el, which)| {
            let node = doc.pseudo(el, which).expect("it is shown");
            let NodeData::Text(t) = *doc.data(doc.children(node).next().unwrap()) else { panic!() };
            assert_eq!(st.style(node), st.generated(el, which), "{el:?} {which}");
            // The number of a list of values is not the same in two `Styles`.
            let style = st.style(node).unwrap();
            format!("{:06} {which} {:?} {:?} {:?}", el.index(), doc.text(t), style.get(Property::Display), style.color(Property::TextColor))
        })
        .collect();
    out.sort();
    let mut letters: Vec<_> = st.letters().into_iter().filter(|&(n, _)| doc.tree_root(doc.node_at(n as usize).unwrap()) == doc.root()).map(|(n, l)| (n, (l.0, l.1))).collect();
    letters.sort();
    (out, letters)
}

fn change(doc: &mut Document, r: [usize; 4]) {
    let els = elements(doc);
    let pick = els[2 + r[0] % (els.len() - 2)];
    match r[1] % 12 {
        0..=2 => doc.set_attr(pick, "class", CLASSES[r[2] % CLASSES.len()]),
        3 => doc.set_attr(pick, "style", ["display: none", "color: red", "", "counter-reset: n 7", "counter-increment: list-item 3"][r[2] % 5]),
        4 => doc.set_attr(pick, ["data-x", "title", "start", "value"][r[2] % 4], ["1", "7", ""][r[3] % 3]),
        5 => _ = doc.remove_attr(pick, ["data-x", "title", "start", "class"][r[2] % 4]),
        6 if els.len() > 25 && doc.children(pick).all(|c| doc.children(c).next().is_none()) => doc.detach(pick),
        6 | 7 => {
            let tag = ["p", "ol", "li", "i"][r[2] % 4];
            let new = doc.insert_element(pick, None, tag, &[("class", CLASSES[r[3] % CLASSES.len()])]);
            doc.append_text(new, "word");
        }
        8 => {
            let first = doc.children(pick).find(|&n| matches!(doc.data(n), NodeData::Text(_)));
            if let Some(t) = first {
                doc.set_text(t, ["", " (x)y", "z"][r[2] % 3]);
            }
        }
        _ => _ = doc.set_animated(pick, [Some("opacity: .5"), Some("color: red"), Some("display: none"), None][r[2] % 4]),
    }
}

/// Two equal documents get the same changes. One keeps its styles and its boxes; the other makes all again.
fn check(css: &str, mut seed: u64) -> usize {
    let mut rnd = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let body: String = (0..30).map(|i| format!("<{0} class='{1}'>t{i}</{0}>", ["p", "div", "li"][rnd(3)], CLASSES[rnd(CLASSES.len())])).collect();
    let mut pages: [(Document, RuleSet); 2] = [page(css, &body), page(css, &body)];
    let mut st = pages[0].1.compute_kept(&pages[0].0);
    pages[0].0.track_damage(DAMAGE_FRAME);
    sync(&mut pages[0].0, &st);
    // The two documents make the same nodes at the same times, so an element has the same number in both.
    let full = pages[1].1.compute(&pages[1].0);
    sync(&mut pages[1].0, &full);
    let mut kept = 0;
    for step in 0..400 {
        for _ in 0..1 + rnd(2) {
            let r = [rnd(1 << 20), rnd(1 << 20), rnd(1 << 20), rnd(1 << 20)];
            pages.iter_mut().for_each(|p| change(&mut p.0, r));
        }
        let [(doc, rules), (other, fresh)] = &mut pages;
        if restyle(doc, rules, &mut st).is_none() {
            st = rules.compute_kept(doc);
        }
        // Other styles can take the boxes between two uses: a copy that knows nothing of the last `sync`.
        if step % 9 == 0 {
            sync(doc, &rules.compute(doc));
            sync(other, &fresh.compute(other));
        }
        // Some changes come before the next `sync`.
        if rnd(4) == 0 {
            continue;
        }
        let made = st.synced().made;
        sync(doc, &st);
        kept += usize::from(st.synced().made == made);
        let full = fresh.compute(other);
        sync(other, &full);
        assert_eq!(boxes(doc, &st), boxes(other, &full), "step {step}");
    }
    kept
}

#[test]
fn random_changes_give_the_boxes_of_new_styles() {
    for (css, least) in [(PLAIN, 40), (COUNTS, 40), (ATTRS, 40)] {
        for seed in 1..=8u64 {
            let kept = check(css, seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
            assert!(kept > least, "only {kept} kept");
        }
    }
}

fn shown(doc: &Document, el: NodeId) -> String {
    let node = doc.pseudo(el, 0).expect("it is shown");
    let NodeData::Text(t) = *doc.data(doc.children(node).next().unwrap()) else { panic!() };
    doc.text(t).to_string()
}

#[test]
fn a_step_of_an_animation_makes_no_box_again() {
    let (mut doc, rules) = page("body { counter-reset: n } li::before { content: counter(n); counter-increment: n } .r { counter-reset: n 5 }", "<div id=x>m</div><li>1</li><li>2</li>");
    let els = elements(&doc);
    let (x, last) = (els[els.len() - 3], els[els.len() - 1]);
    let mut st = rules.compute_kept(&doc);
    doc.track_damage(DAMAGE_FRAME);
    sync(&mut doc, &st);
    let made = st.synced().made;
    let window = rules.compute(&doc);
    sync(&mut doc, &window);
    // The boxes of an element that moves get its colors: the text stays.
    for (el, text) in [(x, "width: 10px"), (x, "width: 20px"), (last, "color: red")] {
        doc.set_animated(el, Some(text));
        restyle(&mut doc, &rules, &mut st).expect("a restyle");
        sync(&mut doc, &st);
        // The styles of the window take turns with those of the scripts. They want the same boxes.
        sync(&mut doc, &window);
        assert_eq!((st.synced().made, shown(&doc, last)), (made, "2".into()), "{text}");
        assert_eq!(st.style(doc.pseudo(last, 0).unwrap()), st.generated(last, 0));
    }
    doc.set_attr(x, "class", "r");
    restyle(&mut doc, &rules, &mut st).expect("a restyle");
    sync(&mut doc, &st);
    assert_eq!((st.synced().made, shown(&doc, last)), (made + 1, "7".into()));
}
