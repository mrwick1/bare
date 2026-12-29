//! A change that no `:has()` argument reads keeps the restyle to its part of the page, and a partial restyle equals a full cascade.

use crate::cascade::{Origin, RuleSet, Scopes, UA_CSS};
use crate::selector::{USES_ACTIVE, USES_FOCUS, USES_HOVER};
use bare_html::dom::{DAMAGE_FRAME, Document, NodeData, NodeId, UI_CHECKED, UI_CHECKED_DIRTY};
use bare_html::tree::parse;

const VIEW: (f32, f32) = (800.0, 600.0);
const NO_ATTRS: &[(&str, &str)] = &[];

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
    let mut rules = RuleSet::new(VIEW);
    rules.add(doc, UA_CSS, Origin::UserAgent);
    rules.add(doc, css, Origin::Author);
    rules
}

/// Does no `:has()` of the rules read the change `edit` of the page?
pub(crate) fn partial(css: &str, edit: impl FnOnce(&mut Document, NodeId)) -> bool {
    let mut doc = parse("<!doctype html><body><main><p id=t class='a x'>text</p><i class=x></i></main></body>");
    let rules = rules(&mut doc, css);
    let t = elements(&doc).into_iter().find(|&n| doc.element_name(n) == "p").unwrap();
    doc.track_damage(DAMAGE_FRAME);
    edit(&mut doc, t);
    let marks = doc.take_damage(DAMAGE_FRAME).unwrap();
    assert!(!marks.is_empty());
    !marks.into_iter().any(|m| rules.has_reads(&doc, m))
}

#[test]
fn a_change_that_no_argument_reads_keeps_the_restyle_partial() {
    let css = "body:has(.x) main { color: red } body:has(dialog[open]) main { color: blue }";
    assert!(partial(css, |d, t| d.set_attr(t, "class", "b x")));
    assert!(partial(css, |d, t| d.set_attr(t, "id", "x")));
    assert!(partial(css, |d, t| d.set_image(t, None)));
    assert!(partial(css, |d, t| d.append_text(t, "more")));
    assert!(partial(css, |d, t| {
        d.insert_element(t, None, "div", &[("class", "b")]);
    }));
    assert!(!partial(css, |d, t| d.set_attr(t, "class", "a")));
    assert!(!partial(css, |d, t| d.set_attr(t, "open", "")));
    assert!(!partial(css, |d, t| d.detach(t)));
    assert!(!partial(css, |d, t| {
        let el = d.insert_element(t, None, "div", NO_ATTRS);
        d.insert_element(el, None, "b", &[("class", "x")]);
    }));
}

#[test]
fn an_argument_with_no_name_reads_each_link() {
    let link = |css| partial(css, |d, t| {
        d.insert_element(t, None, "div", NO_ATTRS);
    });
    for css in ["body:has(*) p{color:red}", "body:has(:not(.x)) p{color:red}", "body:has(.a:empty) p{color:red}", "body:has(:empty) p{color:red}", "body:has(:is(.x, *)) p{color:red}", "body:has(:read-only) p{color:red}"] {
        assert!(!link(css), "{css}");
    }
    for css in ["body:has(.x + .y) p{color:red}", "body:has(.x:first-child) p{color:red}", "body:has(.y:empty) p{color:red}", "body:has(.x .y) p{color:red}", "body:has(div .y) p{color:red}", "body:has(.x:not(.y)) p{color:red}", "body:has(:is(.x, #y)) p{color:red}", "body:has(:checked) p{color:red}", "body:has(a:link) p{color:red}"] {
        assert!(link(css), "{css}");
    }
    assert!(!link("body:has(div ~ .y) p{color:red}"));
}

#[test]
fn a_place_reads_the_elements_next_to_a_link() {
    // A `div` comes before or after `p.a.x`, which has `i.x` after it.
    let link = |css, after: bool| partial(css, |d, t| {
        let (main, next) = (d.parent(t).unwrap(), d.next_sibling(t));
        d.insert_element(main, if after { next } else { Some(t) }, "div", NO_ATTRS);
    });
    for (css, before, after) in [
        ("body:has(.a:first-child) p{color:red}", false, false),
        ("body:has(i:first-child) p{color:red}", true, false),
        ("body:has(.a + .x) p{color:red}", false, false),
        ("body:has(p + i) p{color:red}", true, false),
        ("body:has(i:nth-child(2)) p{color:red}", false, false),
        ("body:has(b:nth-child(2)) p{color:red}", true, true),
    ] {
        assert_eq!((link(css, false), link(css, true)), (before, after), "{css}");
    }
    assert!(!partial("body:has(i:first-child) p{color:red}", |d, t| d.detach(t)));
    assert!(partial("body:has(b:first-child) p{color:red}", |d, t| d.detach(t)));
}

#[test]
fn an_attribute_counts_when_the_answer_of_a_test_moves() {
    let set = |css, to: &str| partial(css, |d, t| d.set_attr(t, "style", to));
    let css = "body:has([style*='display: none']) i{color:red}";
    assert!(set(css, "width: 1px"));
    assert!(!set(css, "display: none"));
    assert!(!set("body:has(:not([style])) i{color:red}", "width: 1px"));
}

/// Pages with random `:has()` rules and random edits. Each round has few rules, so one rule that reads everything does not hide a name that
/// the table misses.
#[test]
fn a_partial_restyle_with_has_rules_equals_a_full_cascade() {
    const ARGS: [&str; 44] = [
        ".a", "#i1", "[data-x]", "[data-x=y]", "span", "> .b", "~ .b", "+ .b", ".a .b", ".a > .b", ".a ~ .b", ".a + .b", ".a ~ .b .c", "span ~ .c",
        ":not(.a)", ".b:not(.a)", ".b:not(.a .b)", ".b:not(.a ~ .b)", ":is(.a, #i2)", ":is(.a .b, .c)", ":is(.a ~ .b, .c)", "span:is(.a, .b)", "*", ".a:empty",
        ".a:first-child", "li:nth-child(2n)", "a:link", ":checked", "input:checked", ":disabled", ":hover", ".a:hover", ":focus", ".a, .c:focus-visible",
        ".a:last-child", ".b:not(:first-child)", ".a:nth-last-child(2)", ".a:not(.b + .a)", ".a + .b > .c", ".a:not(:empty)", ":is(.a:only-child, .c)",
        ".b:first-child .c", "[data-x=y]:not([data-x=z] *)", ".b:not(:nth-child(2n)) ~ .c",
    ];
    const ANCHORS: [&str; 6] = ["body:has(@) .c", "div:has(@)", ".b:has(@) > .a", ".c:has(@) + .d", ".d:not(:has(@))", "ul:has(@) *"];
    const PROPS: [&str; 4] = ["color:#", "border-left-color:#", "background-color:#", "border-top-color:#"];
    const CLASSES: [&str; 5] = ["a", "b", "c", "d", "e"];
    const TAGS: [&str; 7] = ["div", "span", "li", "ul", "input", "a", "fieldset"];
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut rnd = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let chain = |doc: &Document, n: Option<NodeId>| std::iter::successors(n, |&p| doc.parent(p)).filter(|&p| matches!(doc.data(p), NodeData::Element { .. })).collect::<Vec<_>>();
    let (mut restyled, mut full_runs) = (0, 0);
    for round in 0..240 {
        let mut doc = parse("<!doctype html><body></body>");
        for _ in 0..16 {
            let els = elements(&doc);
            let parent = els[2 + rnd(els.len() - 2)];
            doc.insert_element(parent, None, TAGS[rnd(TAGS.len())], &[("class", CLASSES[rnd(CLASSES.len())])]);
        }
        let mut css = String::from(".e .a{padding-top:1px}");
        for k in 0..1 + rnd(3) {
            // Each argument has its turn. An odd round has only anchors in the last compound (`Scope::Own`).
            let arg = ARGS[(round + k * 7) % ARGS.len()];
            let anchor = if round / ARGS.len() % 2 == 1 { ["div:has(@)", ".d:not(:has(@))"][rnd(2)] } else { ANCHORS[rnd(ANCHORS.len())] };
            css += &format!("{}{{{}{}{}{}}}", anchor.replace('@', arg), PROPS[k], 1 + k, 2 + k, 3 + k);
        }
        let rules = rules(&mut doc, &css);
        let sc = rules.scopes();
        let mut st = rules.compute_kept(&doc);
        doc.track_damage(DAMAGE_FRAME);
        let mut chains = [Vec::new(), Vec::new(), Vec::new()];
        for step in 0..60 {
            // Some restyles follow two or three edits: an unlinked tree can change before the restyle reads it.
            for _ in 0..1 + rnd(3) {
                let els = elements(&doc);
                if els.len() < 4 {
                    break;
                }
                let pick = els[3 + rnd(els.len() - 3)];
                match rnd(12) {
                    0 | 1 => doc.set_attr(pick, "class", &format!("{} {}", CLASSES[rnd(CLASSES.len())], CLASSES[rnd(CLASSES.len())])),
                    2 => doc.set_attr(pick, "id", ["i1", "i2", "i3"][rnd(3)]),
                    3 if rnd(2) == 0 => drop(doc.remove_attr(pick, "data-x")),
                    3 => doc.set_attr(pick, "data-x", ["y", "z"][rnd(2)]),
                    4 | 5 => {
                        let before = doc.children(pick).next().filter(|_| rnd(2) == 0);
                        doc.insert_element(pick, before, TAGS[rnd(TAGS.len())], &[("class", CLASSES[rnd(CLASSES.len())])]);
                    }
                    6 => {
                        if rnd(2) == 0 {
                            doc.set_attr(pick, "class", "e");
                        }
                        doc.detach(pick);
                        if rnd(2) == 0 {
                            doc.set_attr(pick, "class", "e");
                        }
                    }
                    7 => {
                        // Move it to the end of the body.
                        doc.detach(pick);
                        doc.move_to(pick, els[2], None);
                    }
                    8 => doc.append_text(pick, "t"),
                    9 => match rnd(4) {
                        0 => doc.set_ui(pick, [UI_CHECKED | UI_CHECKED_DIRTY, 0][rnd(2)]),
                        1 => doc.set_attr(pick, "type", ["checkbox", "radio"][rnd(2)]),
                        2 => doc.set_attr(pick, ["disabled", "checked"][rnd(2)], ""),
                        _ => doc.set_attr(pick, "href", "#"),
                    },
                    10 => drop(doc.set_hover((rnd(3) > 0).then_some(pick))),
                    _ => drop(doc.set_focus((rnd(3) > 0).then_some(pick), rnd(2) == 0)),
                }
            }
            let mut roots = Vec::new();
            let Some(marks) = doc.take_damage(DAMAGE_FRAME) else {
                st = rules.compute_kept(&doc);
                doc.track_damage(DAMAGE_FRAME);
                chains = [chain(&doc, doc.user().hover), Vec::new(), chain(&doc, doc.user().focus)];
                continue;
            };
            let new = [chain(&doc, doc.user().hover), Vec::new(), chain(&doc, doc.user().focus)];
            let mut ok = marks.iter().all(|&m| rules.roots(&doc, m, &mut roots));
            rules.place_roots(&doc, &marks, &mut roots);
            ok = ok && rules.has_roots(&doc, &mut st, &marks, &[(USES_HOVER, &chains[0], &new[0]), (USES_ACTIVE, &chains[1], &new[1]), (USES_FOCUS, &chains[2], &new[2])], &mut roots);
            for k in 0..3 {
                Scopes::user_roots([sc.hover, sc.active, sc.focus][k], &chains[k], &new[k], &doc, &mut roots);
            }
            chains = new;
            if !ok || !rules.restyle(&doc, &mut st, &roots, &mut Vec::new()) {
                full_runs += 1;
                st = rules.compute_kept(&doc);
                continue;
            }
            restyled += 1;
            let full = rules.compute(&doc);
            for n in elements(&doc) {
                assert!(st.style(n) == full.style(n), "round {round} step {step}: node {n:?}, {css}\nmarks {marks:?}\nroots {roots:?}\n{}", full.dump(&doc));
            }
        }
    }
    println!("restyled {restyled}, full {full_runs}");
    assert!(restyled > 9000, "restyled {restyled}, full {full_runs}");
}
