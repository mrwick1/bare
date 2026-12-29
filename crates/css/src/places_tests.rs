//! A node that comes or goes restyles only the siblings whose place some rule reads, and a partial restyle equals a full cascade.

use crate::cascade::{Origin, RuleSet, Styles, UA_CSS};
use bare_html::dom::{DAMAGE_FRAME, Document, NodeData, NodeId};
use bare_html::tree::parse;

const TAGS: [&str; 5] = ["div", "span", "li", "p", "ul"];
const CLASSES: [&str; 5] = ["a", "b", "c", "d", "e"];

fn elements(doc: &Document) -> Vec<NodeId> {
    let (mut all, mut k) = (vec![doc.root()], 0);
    while k < all.len() {
        let kids: Vec<_> = doc.children(all[k]).collect();
        all.extend(kids);
        k += 1;
    }
    all.retain(|&n| matches!(doc.data(n), NodeData::Element { .. }));
    all
}

fn rules(doc: &mut Document, css: &str) -> RuleSet {
    let mut rules = RuleSet::new((800.0, 600.0));
    rules.add(doc, UA_CSS, Origin::UserAgent);
    rules.add(doc, css, Origin::Author);
    rules
}

/// Restyle for the changes since the last call. Gives how many elements got a style.
fn restyle(doc: &mut Document, rules: &RuleSet, styles: &mut Styles, what: &str) -> u64 {
    let marks = doc.take_damage(DAMAGE_FRAME).unwrap();
    let mut roots = Vec::new();
    assert!(marks.iter().all(|&m| rules.roots(doc, m, &mut roots)));
    rules.place_roots(doc, &marks, &mut roots);
    assert!(rules.has_roots(doc, styles, &marks, &[], &mut roots));
    let before = rules.styled_elements();
    assert!(rules.restyle(doc, styles, &roots, &mut Vec::new()));
    let n = rules.styled_elements() - before;
    let full = rules.compute(doc);
    for el in elements(doc) {
        assert!(styles.style(el) == full.style(el), "{what}: {el:?}\nmarks {marks:?}\nroots {roots:?}\n{}", full.dump(doc));
    }
    n
}

/// A list of 100 items, with a `<b>` in each when the rule reads one. `edit` gets the list and its items.
fn styled(css: &str, edit: impl FnOnce(&mut Document, NodeId, &[NodeId])) -> u64 {
    let item = if css.contains(" b") { "<li class=item><b>text</b></li>" } else { "<li class=item>text</li>" };
    let mut doc = parse(&format!("<!doctype html><body><ul class=list>{}</ul></body>", item.repeat(100)));
    let rules = rules(&mut doc, css);
    let mut styles = rules.compute_kept(&doc);
    doc.track_damage(DAMAGE_FRAME);
    let list = elements(&doc).into_iter().find(|&n| doc.element_name(n) == "ul").unwrap();
    let items: Vec<_> = doc.children(list).collect();
    edit(&mut doc, list, &items);
    restyle(&mut doc, &rules, &mut styles, css)
}

#[test]
fn a_node_that_comes_restyles_what_reads_its_place() {
    let add = |css: &str, at: usize| styled(css, |d, list, items| {
        d.insert_element(list, items.get(at).copied(), "li", &[("class", "item")]);
    });
    // The new element, and with it: the next one, all after it, the one before it, or all before it. A `b` comes with its item.
    for (css, first, middle, last) in [
        ("li:first-child{margin-top:3px}", 2, 2, 1),
        ("li:last-child{margin-top:3px}", 1, 2, 2),
        ("li:first-child b{margin-top:3px}", 3, 3, 1),
        ("li + li{margin-top:3px}", 2, 2, 1),
        ("li:nth-child(2n){margin-top:3px}", 101, 51, 1),
        ("li ~ li{margin-top:3px}", 101, 51, 1),
        ("li:nth-last-child(2n){margin-top:3px}", 1, 51, 101),
        (".other:nth-child(2n){margin-top:3px}", 1, 1, 1),
        ("p ~ .x{margin-top:3px}", 1, 1, 1),
        ("nav > li:nth-child(2n){margin-top:3px}", 1, 1, 1),
        ("nav :nth-child(2n){margin-top:3px}", 1, 1, 1),
        ("ul:empty{margin-top:3px}", 2, 2, 2),
        (":where(.other > :not(:last-child)){margin-top:3px}", 1, 1, 1),
    ] {
        assert_eq!((add(css, 0), add(css, 50), add(css, 100)), (first, middle, last), "{css}");
    }
}

#[test]
fn a_node_that_goes_restyles_what_was_next_to_it() {
    let css = "li:first-child{margin-top:3px} li + li{margin-top:3px}";
    assert_eq!(styled(css, |d, _, items| d.detach(items[0])), 1);
    // The neighbour goes too, and then the one after it: only the element after the gap stays.
    assert_eq!(styled(css, |d, _, items| items[0..3].iter().for_each(|&i| d.detach(i))), 1);
    assert_eq!(styled(css, |d, _, items| items[0..3].iter().rev().for_each(|&i| d.detach(i))), 1);
    assert_eq!(styled("li:last-child{margin-top:3px}", |d, _, items| items[97..].iter().for_each(|&i| d.detach(i))), 1);
}

#[test]
fn text_moves_no_place() {
    assert_eq!(styled("li:nth-child(2n){color:red} li + li{color:blue}", |d, list, _| d.append_text(list, "t")), 0);
}

#[test]
fn many_new_nodes_restyle_each_sibling_once() {
    let n = styled(".item ~ .item b{color:red}", |d, list, items| {
        for i in items {
            d.insert_element(list, Some(*i), "li", &[("class", "item")]);
        }
    });
    assert_eq!(n, 300);
}

/// Random rules that read places, and random changes.
#[test]
fn a_partial_restyle_with_places_equals_a_full_cascade() {
    const PARTS: [&str; 34] = [
        ":first-child", ".a:first-child", ".b:last-child", ":only-child", "li:nth-child(2n)", ".a:nth-child(2)", ":nth-last-child(3)", "p:nth-of-type(2)", ":first-of-type", ".c:last-of-type",
        ".a + .b", ".a ~ .b", "* + *", ".a + .b + .c", ".a ~ .b + .c", ".d > .a:first-child", ".d .b:nth-child(2n+1)", "ul > :not(:last-child)", ":where(.d > :not(:last-child))",
        ":is(.a + .b, .c:first-child)", ":not(.a + *)", ":not(.a > :first-child)", ".b:empty", ":empty", ".a:not(:empty)", "#i1:first-child", "#i1 ~ .a", "[data-x] + .b", ".a:not(.b ~ .a)",
        ":is(.a, .b):first-child", ".c:is(:first-child, :last-child)", "li:is(.a > li:nth-child(2))", ".e:nth-last-of-type(1)", ".a:first-child:hover",
    ];
    const TAILS: [&str; 5] = ["", " .c", " > *", " + .d", " ~ .e"];
    const PROPS: [&str; 4] = ["color:#", "border-left-color:#", "background-color:#", "border-top-color:#"];
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut rnd = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let rounds = std::env::var("PLACE_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(170);
    let mut styled = [0, 0];
    for round in 0..rounds {
        let mut doc = parse("<!doctype html><body><div></div></body>");
        for _ in 0..20 {
            let els = elements(&doc);
            let parent = els[2 + rnd(els.len() - 2)];
            doc.insert_element(parent, None, TAGS[rnd(TAGS.len())], &[("class", CLASSES[rnd(CLASSES.len())])]);
        }
        let mut css = String::new();
        for (k, prop) in PROPS.iter().enumerate().take(1 + rnd(4)) {
            css += &format!("{}{}{{{prop}{}{}{}}}", PARTS[(round + k * 7) % PARTS.len()], TAILS[rnd(TAILS.len())], 1 + k, 2 + k, 3 + k);
        }
        let rules = rules(&mut doc, &css);
        let mut styles = rules.compute_kept(&doc);
        doc.track_damage(DAMAGE_FRAME);
        for step in 0..60 {
            for _ in 0..1 + rnd(4) {
                let els = elements(&doc);
                if els.len() < 5 {
                    break;
                }
                let pick = els[3 + rnd(els.len() - 3)];
                let other = els[2 + rnd(els.len() - 2)];
                match rnd(9) {
                    0 => doc.set_attr(pick, "class", &format!("{} {}", CLASSES[rnd(CLASSES.len())], CLASSES[rnd(CLASSES.len())])),
                    1 => doc.set_attr(pick, "id", ["i1", "i2"][rnd(2)]),
                    2 => doc.set_attr(pick, "data-x", ""),
                    3 | 4 => {
                        let kids: Vec<_> = doc.children(other).collect();
                        let before = kids.get(rnd(kids.len() + 1)).copied();
                        doc.insert_element(other, before, TAGS[rnd(TAGS.len())], &[("class", CLASSES[rnd(CLASSES.len())])]);
                    }
                    5 => doc.detach(pick),
                    // To another place, often in the same parent.
                    6 | 7 => {
                        let to = if rnd(2) == 0 { doc.parent(pick).unwrap() } else { other };
                        if !std::iter::successors(Some(to), |&n| doc.parent(n)).any(|n| n == pick) {
                            doc.detach(pick);
                            let kids: Vec<_> = doc.children(to).collect();
                            doc.move_to(pick, to, kids.get(rnd(kids.len() + 1)).copied());
                        }
                    }
                    _ => match doc.children(pick).find(|&n| matches!(doc.data(n), NodeData::Text(_))) {
                        Some(t) => doc.detach(t),
                        None => doc.append_text(pick, "t"),
                    },
                }
            }
            styled[0] += restyle(&mut doc, &rules, &mut styles, &format!("round {round} step {step}: {css}"));
            styled[1] += elements(&doc).len() as u64;
        }
    }
    println!("styled {} of {}", styled[0], styled[1]);
}
