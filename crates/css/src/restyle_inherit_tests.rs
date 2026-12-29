//! A new parent style goes down only as far as the children read it.

use bare_html::{dom::{ContainerBox, DAMAGE_FRAME, Document, NodeData, NodeId}, tree::parse};

use crate::{cascade::{Origin, RuleSet, Styles, UA_CSS}, values::{Property, Value}};

fn elements(doc: &Document) -> Vec<NodeId> {
    let (mut all, mut i) = (vec![doc.root()], 0);
    while i < all.len() {
        let kids: Vec<_> = doc.children(all[i]).chain(doc.shadow_root(all[i]).into_iter().flat_map(|r| doc.children(r))).collect();
        all.extend(kids);
        i += 1;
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

fn restyle(doc: &mut Document, rules: &RuleSet, st: &mut Styles) -> Option<usize> {
    let mut roots = Vec::new();
    let marks = doc.take_damage(DAMAGE_FRAME)?;
    rules.place_roots(doc, &marks, &mut roots);
    if !marks.into_iter().all(|m| rules.roots(doc, m, &mut roots)) {
        return None;
    }
    let before = rules.styled_elements();
    rules.restyle(doc, st, &roots, &mut Vec::new()).then(|| (rules.styled_elements() - before) as usize)
}

#[test]
fn an_opacity_styles_one_element_and_a_color_styles_what_inherits_it() {
    let mut html = String::from("<div id=a>");
    for _ in 0..50 {
        html += "<p style='margin:1px'><b class=x>t</b></p>";
    }
    html += "<i class=own><u>t</u></i></div>";
    let mut doc = parse(&html);
    let rules = rules(&mut doc, "* { box-sizing: inherit } .own { opacity: inherit } .x { left: 3px }");
    let mut st = rules.compute_kept(&doc);
    doc.track_damage(DAMAGE_FRAME);
    let a = elements(&doc).into_iter().find(|&n| doc.attr(n, bare_html::dom::Atom::ID) == Some("a")).unwrap();
    let mut set = |css: &str| {
        doc.set_attr(a, "style", css);
        let n = restyle(&mut doc, &rules, &mut st).unwrap();
        let full = rules.compute(&doc);
        for e in elements(&doc) {
            assert_eq!(st.style(e), full.style(e), "{css}: {e:?}");
        }
        n
    };
    // The element, and the child with `opacity: inherit`: its own child reads nothing of that.
    assert_eq!(set("opacity: .5"), 2);
    assert_eq!(set("opacity: .6; transform: translateX(3px); width: 40px"), 2);
    assert_eq!(set("opacity: .6; color: red"), 103);
    // The children had no style in the hidden element.
    assert_eq!(set("display: none"), 1);
    assert_eq!(set("opacity: .5"), 103);
}

#[test]
fn random_styles_equal_a_full_cascade() {
    const CSS: &str = "@property --p { syntax: '*'; inherits: false; initial-value: 5px }\
        .a { opacity: inherit; margin-left: inherit } .b { background: inherit; color: var(--c, blue) } .c { width: var(--p); --p: inherit }\
        .d { transform: inherit; float: inline-start } .e { display: inherit } .f { font: inherit; height: 2em } .g { all: inherit } .h { all: unset; box-sizing: inherit }\
        .i { --c: inherit; border: 1px solid; outline-offset: inherit } .j { zoom: inherit; padding-left: inherit } .k::before { content: 'x'; opacity: inherit; color: inherit }\
        .l { color: light-dark(red, blue); vertical-align: inherit } .m { background-color: revert; max-width: inherit; clip-path: inherit } .d .a { top: 1px }\
        .c { height: 3cqw } .f { letter-spacing: calc(1px + 1cqh) } @container (width > 200px) { .b { top: 4px } .e { --c: pink } } .l { padding-top: var(--w) } .m { --w: 2cqmin }";
    const STYLES: [&str; 30] = [
        "opacity:.5", "opacity:.7", "transform:translateX(4px)", "transform:rotate(9deg)", "color:red", "--c:green", "--c:red", "--p:9px", "margin-left:7px", "margin-left:3px", "background:#abc", "background:linear-gradient(red,blue)", "display:none",
        "display:block", "display:flex", "font-size:30px", "direction:rtl", "writing-mode:vertical-rl", "zoom:2", "zoom:1.5;padding-left:4px", "color-scheme:dark", "outline-offset:3px", "width:50px;max-width:60px", "clip-path:circle(5px)", "vertical-align:top",
        "box-sizing:border-box", "visibility:hidden", "white-space:pre", "", "padding-left:9px",
    ];
    const ROUNDS: usize = 12;
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut rnd = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let class = |i: usize| ((b'a' + i as u8) as char).to_string();
    let mut restyled = 0;
    for round in 0..ROUNDS {
        let mut doc = parse("<!doctype html><body></body>");
        for _ in 0..40 {
            let els = elements(&doc);
            let el = doc.insert_element(els[2 + rnd(els.len() - 2)], None, ["div", "span", "p"][rnd(3)], &[("class", &class(rnd(14)))]);
            doc.append_text(el, "x");
        }
        if round % 3 == 1 {
            let host = elements(&doc)[4];
            let root = doc.attach_shadow(host, true);
            let el = doc.insert_element(root, None, "div", &[("style", "opacity:inherit")]);
            doc.insert_element(el, None, "slot", &[("class", "a")]);
        }
        let rules = rules(&mut doc, CSS);
        let mut st = rules.compute_kept(&doc);
        doc.track_damage(DAMAGE_FRAME);
        for step in 0..150 {
            for _ in 0..1 + rnd(3) {
                let els = elements(&doc);
                let pick = els[2 + rnd(els.len() - 2)];
                match rnd(9) {
                    8 if round % 2 == 0 => {
                        let size = |w| ContainerBox { w, h: 100.0, em: 16.0, rem: 16.0, axes: 3, names: Box::default() };
                        doc.set_containers((0..rnd(4)).map(|_| (els[2 + rnd(els.len() - 2)], size([100.0, 300.0][rnd(2)]))).collect());
                    }
                    0 => doc.set_attr(pick, "class", &class(rnd(14))),
                    1 => drop(doc.insert_element(pick, None, "div", &[("class", &class(rnd(14)))])),
                    2 if doc.children(pick).count() < 3 && els.len() > 20 && pick != els[2] => doc.detach(pick),
                    _ => doc.set_attr(pick, "style", STYLES[rnd(STYLES.len())]),
                }
            }
            if restyle(&mut doc, &rules, &mut st).is_none() {
                st = rules.compute_kept(&doc);
                continue;
            }
            restyled += 1;
            let full = rules.compute(&doc);
            let (now, right) = (st.dump(&doc), full.dump(&doc));
            if let Some((i, (a, b))) = now.lines().zip(right.lines()).filter(|l| !l.0.starts_with('#')).enumerate().find(|(_, (a, b))| a != b) {
                let up: Vec<_> = std::iter::successors(elements(&doc).into_iter().find(|&e| st.style(e) != full.style(e)), |&n| doc.style_parent(n)).map(|n| (doc.attr(n, bare_html::dom::Atom::CLASS), doc.find_atom("style").and_then(|a| doc.attr(n, a)))).collect();
                panic!("round {round} step {step} line {i}:\n{a}\n{b}\n{up:?}");
            }
            for e in elements(&doc) {
                let customs = |s: &Styles| s.style(e).map(|x| s.custom_properties(x).into_iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<Vec<_>>());
                assert_eq!(customs(&st), customs(&full), "round {round} step {step}");
                // A list has another number in another cascade.
                let pictures = |s: &Styles| s.style(e).map(|x| x.pictures().iter().filter(|v| !matches!(v.1, Value::Grid(_))).collect::<Vec<_>>());
                assert_eq!(pictures(&st), pictures(&full), "round {round} step {step}");
                for which in 0..2 {
                    assert_eq!(st.generated(e, which).map(|s| (s.px(Property::MarginLeft), s.color(Property::TextColor))), full.generated(e, which).map(|s| (s.px(Property::MarginLeft), s.color(Property::TextColor))));
                }
            }
        }
    }
    assert!(restyled > 1000, "{restyled}");
}

#[test]
fn new_style_texts_do_not_pile_up() {
    let mut doc = parse("<!doctype html><body><p>x</p></body>");
    let rules = rules(&mut doc, "p { color: red }");
    let mut st = rules.compute_kept(&doc);
    doc.track_damage(DAMAGE_FRAME);
    let p = elements(&doc)[3];
    let mut most = 0;
    for i in 0..10_000 {
        doc.set_attr(p, "style", &format!("color:blue;nothing:{i}"));
        restyle(&mut doc, &rules, &mut st).expect("kept");
        if i % 50 == 0 {
            most = most.max(st.kept_texts());
        }
    }
    assert!((2..5000).contains(&most), "{most}");
}
