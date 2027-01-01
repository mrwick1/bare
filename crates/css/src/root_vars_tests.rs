//! A custom property that a page writes on the root element restyles only what reads it (`RuleSet::move_vars`).

use bare_html::dom::{DAMAGE_FRAME, Document, NodeData, NodeId};

use crate::cascade::{Change, ComputedStyle, Origin, RuleSet, Styles, UA_CSS};
use crate::restyle_part_tests::{elements, restyle};
use crate::selector::{AFTER, BEFORE};
use crate::values::{Length, Property, Value};

/// The values of a style that are not a number in a table, and its custom properties.
fn text(styles: &Styles, s: Option<&ComputedStyle>) -> String {
    let Some(s) = s else { return "none".into() };
    let mut out = format!("{:?} ", styles.custom_properties(s));
    for (i, &p) in Property::ALL.iter().enumerate() {
        match if i < Property::CORE { s.get(p) } else { s.picture(p) } {
            Value::Grid(g) => out.push_str(&format!("{:?} ", styles.grid(g))),
            Value::Length(Length::Calc(c)) => out.push_str(&format!("{:?} ", styles.calc(c))),
            v => out.push_str(&format!("{v:?} ")),
        }
    }
    out
}

fn same(doc: &Document, rules: &RuleSet, st: &Styles, why: &str) {
    let full = rules.compute_kept(doc);
    assert!(st.change(&full) == Change::Same, "{why}");
    for n in elements(doc) {
        assert_eq!(text(st, st.style(n)), text(&full, full.style(n)), "{why} {n:?}");
        for which in [BEFORE, AFTER] {
            assert_eq!(text(st, st.generated(n, which)), text(&full, full.generated(n, which)), "{why} {n:?} box {which}");
        }
    }
}

fn html(doc: &Document) -> NodeId {
    doc.children(doc.root()).find(|&n| matches!(doc.data(n), NodeData::Element { .. })).unwrap()
}

#[test]
fn a_name_that_few_elements_read_styles_few_elements() {
    let mut doc = bare_html::tree::parse(&format!("<!doctype html><main><b class=r></b><i class=c></i>{}</main>", "<p>t</p>".repeat(300)));
    let mut rules = RuleSet::new((800.0, 600.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    rules.add(&mut doc, ":root{--k:1px;--n:0px;--chain:var(--n)}* {--tw:0} .r{left:var(--n)} .c::before{content:'x';top:var(--chain)}", Origin::Author);
    let mut st = rules.compute_kept(&doc);
    doc.track_damage(DAMAGE_FRAME);
    let top = html(&doc);
    let mut bytes = 0;
    for i in 0..1200 {
        doc.set_attr(top, "style", &format!("--n:{i}px;--other:{i}"));
        // The root element two times (the look, and the walk), and the two that read it.
        let n = restyle(&mut doc, &rules, &mut st).expect("no full cascade");
        assert!(n <= 4, "step {i}: {n} elements");
        if i % 300 == 1 {
            same(&doc, &rules, &st, &format!("step {i}"));
        }
        if i == 10 {
            bytes = st.kept_sets();
        }
    }
    assert_eq!(st.kept_sets(), bytes, "a set stays for each step");
}

#[test]
fn random_changes_equal_a_full_cascade() {
    const CSS: &str = "@property --reg{syntax:'<length>';inherits:false;initial-value:3px} @property --up{syntax:'<length>';inherits:true;initial-value:4px}\
        :root{--a:1px;--b:var(--a);--text:'q';--c:red;font-size:var(--rem,16px)} :root.d{--a:9px;--c:blue} .d .u{left:1px}\
        * {--tw:0} .r{left:var(--a);color:var(--c)} .s{margin-left:var(--late,var(--b));height:var(--reg);width:var(--up)} .g::before{content:var(--text);top:var(--a)} .g::after{content:'y'}\
        .own{--a:5px} .mix{--z:calc(var(--late) + 1px);right:var(--z)} .kid{top:var(--z,2px)} .h{display:none} .v{display:var(--show,block)}\
        .op{opacity:var(--o,.5)} .in{opacity:inherit;margin-left:inherit} .em{padding-left:calc(var(--a) + 10%)}";
    const CLASSES: [&str; 18] = ["r", "s", "g", "own", "mix", "kid", "h", "v", "op", "in", "em", "u", "r s", "g r", "s h", "", "op v", "in kid"];
    const TOP: [&str; 14] = ["--a:2px", "--a:3px", "--a:3px;--late:7px", "--late:8px", "--late:initial", "--zz:1", "--zz:2;--b:4px", "--text:'w'", "--show:none", "--o:.25;--c:green", "--reg:6px;--up:7px", "--z:1px", "", "--rem:20px"];
    const KID: [&str; 6] = ["left:var(--a)", "--a:11px", "--q:var(--late)", "right:var(--zz-none,var(--o))", "", "--zz:5"];
    let mut seed = 0x51_7C_C1_B7_27_22_0A_95u64;
    let mut rnd = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let (mut full, mut few) = (0, 0);
    for round in 0..16 {
        let mut doc = bare_html::tree::parse("<!doctype html><body><p>t</p></body>");
        let shadow = round % 4 == 3;
        for _ in 0..40 {
            let all = elements(&doc);
            let at = all[2 + rnd(all.len() - 2)];
            // Most pages have few elements that set a name of their own: with one, the names that it sets take the long way.
            let class = CLASSES[rnd(18)];
            let class = if round % 2 == 0 && matches!(class, "own" | "mix") { "r" } else { class };
            let el = doc.insert_element(at, None, "div", &[("class", class)]);
            if shadow && rnd(6) == 0 {
                let root = doc.attach_shadow(el, true);
                doc.insert_element(root, None, "b", &[("class", CLASSES[rnd(18)])]);
                doc.insert_element(root, None, "slot", &[("class", "")]);
            }
        }
        let mut rules = RuleSet::new((800.0, 600.0));
        rules.add(&mut doc, UA_CSS, Origin::UserAgent);
        // On some pages the root element sets nothing at times.
        let css = if round % 4 == 2 { CSS.replace(":root{", ":root.d{").replace("* {--tw:0}", ".r{--tw:0}") } else { CSS.to_string() };
        rules.add(&mut doc, &css, Origin::Author);
        for t in elements(&doc).into_iter().filter_map(|n| doc.shadow_root(n)).collect::<Vec<_>>() {
            rules.add_scoped(&mut doc, ".r{left:var(--a)} :host{top:var(--late,1px)} .s{--b:var(--a);right:var(--b)}", Origin::Author, None, t);
        }
        let mut st = rules.compute_kept(&doc);
        doc.track_damage(DAMAGE_FRAME);
        let top = html(&doc);
        for step in 0..50 {
            let all = elements(&doc);
            let pick = all[2 + rnd(all.len() - 2)];
            for _ in 0..1 + rnd(2) {
                match rnd(10) {
                    0..=5 => doc.set_attr(top, "style", TOP[rnd(14)]),
                    6 => doc.set_attr(top, "class", ["d", "e", ""][rnd(3)]),
                    7 if round % 2 == 1 => doc.set_attr(pick, "style", KID[rnd(6)]),
                    8 => doc.set_attr(pick, "class", if round % 2 == 0 { ["r", "g", "s", "h"][rnd(4)] } else { CLASSES[rnd(18)] }),
                    _ => drop(doc.insert_element(pick, None, "i", &[("class", ["r", "g s", "in"][rnd(3)])])),
                }
            }
            let why = format!("round {round} step {step}");
            match restyle(&mut doc, &rules, &mut st) {
                Some(n) => few += usize::from(n < 12),
                None => {
                    full += 1;
                    st = rules.compute_kept(&doc);
                }
            }
            same(&doc, &rules, &st, &why);
            // An element that is not shown: its way down uses the same caches.
            if let Some(&n) = elements(&doc).iter().find(|&&n| st.style(n).is_none()) {
                let want = rules.compute_for(&doc, Some(n));
                if let Some(s) = rules.style_hidden(&doc, &mut st, n) {
                    assert_eq!(text(&st, Some(&s)), text(&want, want.style(n)), "{why} hidden {n:?}");
                }
            }
        }
    }
    assert!(few > 250 && full < 100, "few {few}, full {full}");
}

/// `[a=x]` reads a change only when its answer moves. With more tests than the table keeps, each change counts.
#[test]
fn a_value_that_no_selector_tests_styles_nothing() {
    for many in [false, true] {
        let mut css = "[data-s=open] p{left:1px} [data-s^=o] + p{left:2px} [style*=background] p{left:3px} p:not([data-s~=z]){top:4px} [lang|=en I] p{left:5px}".to_string();
        if many {
            css.extend((0..40).map(|i| format!("[data-s=v{i}] p{{width:{i}px}}")));
        }
        let mut doc = bare_html::tree::parse(&format!("<!doctype html><div>{}</div><p>t</p>", "<p>t</p>".repeat(50)));
        let mut rules = RuleSet::new((800.0, 600.0));
        rules.add(&mut doc, UA_CSS, Origin::UserAgent);
        rules.add(&mut doc, &css, Origin::Author);
        let mut st = rules.compute_kept(&doc);
        doc.track_damage(DAMAGE_FRAME);
        let div = elements(&doc).into_iter().find(|&n| doc.element_name(n) == "div").unwrap();
        // The attribute, its value, and whether a selector sees it.
        for (name, value, seen) in [("data-s", "1", false), ("data-s", "2", false), ("data-s", "open", true), ("data-s", "only", true), ("data-s", "or", false), ("data-s", "a z", true), ("data-s", "z", false),
            ("style", "left:1px", false), ("style", "background:red", true), ("style", "background:blue", false), ("data-s", "v39", true), ("data-s", "v38", true), ("data-s", "", many)] {
            doc.set_attr(div, name, value);
            let n = restyle(&mut doc, &rules, &mut st).expect("no full cascade");
            if !many {
                let few = u64::from(name == "style");
                assert!(seen || n <= few, "{name}={value}: {n}");
            }
            same(&doc, &rules, &st, &format!("{name}={value} {many}"));
        }
    }
}
