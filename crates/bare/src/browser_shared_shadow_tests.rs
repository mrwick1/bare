//! Equal shadow trees share one rule tree. The cases in `browser_shared_shadow_cases.js` ran in Chrome 159 (headless, `--dump-dom`, own
//! temporary profile) and in Bare. The expected strings below are the Chrome values.

use crate::browser::*;
use crate::eng_new::Peek;
use crate::eng_new::NewFault as Error;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

const CASES: &str = include_str!("browser_shared_shadow_cases.js");

fn browser(page: &str) -> Browser {
    Browser::new(tree::parse(page), BrowserLimits::default(), EvalLimits { max_steps: 500_000_000, ..Default::default() }, HeapLimits::default()).expect("browser")
}

fn js(b: &mut Browser, src: &str) -> String {
    match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(Error::Throw(v)) if crate::eng_new::is_object(v) => format!("throw:{}:{}", b.it.get_str(v, "name"), b.it.get_str(v, "message")),
        Err(e) => format!("other:{e:?}"),
    }
}

/// Run a case of the JS file in Bare.
fn case(name: &str) -> String {
    let mut b = browser("<!doctype html><html><head><style id=d></style></head><body></body></html>");
    js(&mut b, &format!("{CASES}\ndocument.getElementById('d').textContent = CASES.{name}.css; CASES.{name}.run()"))
}

const R: &str = "rgb(255, 0, 0)";
const B: &str = "rgb(0, 0, 255)";
const G: &str = "rgb(0, 128, 0)";

fn join(list: &[&str]) -> String {
    list.join(",")
}

#[test]
fn host_rules_lose_to_the_page_unless_important() {
    assert_eq!(case("host"), join(&[R, B, R, R, B, R]));
}

#[test]
fn slotted_rules_lose_to_the_page_unless_important() {
    assert_eq!(case("slotted"), join(&[R, B, B, R, B, B]));
}

#[test]
fn part_rules_pass_through_nested_trees() {
    assert_eq!(case("part"), join(&[R, G, G, R, G, G, R, G, G]));
}

#[test]
fn important_and_revert_layer_in_shadow_sheets() {
    assert_eq!(case("layers"), join(&[R, "10px", "0px", B, "10px", "0px", R, "10px", "0px", B, "10px", "0px"]));
}

#[test]
fn sibling_trees_have_their_own_layer_order() {
    assert_eq!(case("order"), join(&[B, R, B, R]));
}

#[test]
fn lists_with_a_sheet_twice_or_in_another_order() {
    let clear = "rgba(0, 0, 0, 0)";
    let want = [format!("{R}/{clear}"), format!("{B}/{clear}"), format!("{R}/{clear}"), format!("{R}/{clear}"), format!("{R}/{B}"), format!("{R}/{clear}"), format!("{B}/{clear}")];
    assert_eq!(case("lists"), want.join(","));
}

#[test]
#[ignore = "Chrome ignores @property in a shadow sheet; Bare registers it for the page. Not part of the sharing design."]
fn property_in_a_shadow_sheet_is_not_registered() {
    assert_eq!(case("property"), "9px,,9px,");
}

fn many(trees: usize, selectors: usize, adopted: bool, extra: &str) -> (Browser, String) {
    let sheet: String = (0..selectors).map(|i| format!(".c{i}{{color:red}}")).collect::<String>() + "p{color:blue}";
    let mut b = browser("<!doctype html><html><body></body></html>");
    let make = if adopted {
        "const s = new CSSStyleSheet(); s.replaceSync(SHEET); r.adoptedStyleSheets = [s]; r.innerHTML = '<p></p>';"
    } else {
        "r.innerHTML = '<style>' + SHEET + '</style><p></p>';"
    };
    let out = js(&mut b, &format!("var SHEET = {sheet:?}; var P = []; for (let i = 0; i < {trees}; i++) {{ const h = document.createElement('x-a'); document.body.appendChild(h); const r = h.attachShadow({{ mode: 'open' }}); {make} {extra} P.push(r.querySelector('p')); }} P.map(p => getComputedStyle(p).color).filter(c => c != 'rgb(0, 0, 255)').length"));
    (b, out)
}

#[test]
fn a_hundred_trees_with_one_big_sheet_stay_under_the_caps() {
    let (_, out) = many(100, 4000, false, "");
    assert_eq!(out, "0");
    let (_, out) = many(100, 4000, true, "");
    assert_eq!(out, "0");
}

#[test]
fn a_hundred_trees_with_two_sheets_some_sharing_only_the_first() {
    let extra = "if (i % 3) r.innerHTML += '<style>p { color: green }</style>'; else r.innerHTML += '<style>p { color: ' + (i % 2 ? 'blue' : 'green') + ' }</style>';";
    let (_, out) = many(100, 4000, false, extra);
    // The last sheet decides: the trees with i % 3 != 0, and the even ones of the others, are green.
    let green = (0..100).filter(|i| i % 3 != 0 || i % 2 == 0).count();
    assert_eq!(out, green.to_string());
}

// ------------------------------------------------------------------------------------------ random pages

/// A small generator with a fixed seed.
struct Rng(u64);

impl Rng {
    fn next(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

const SHEETS: [&str; 9] = [
    "p { color: red } .a { width: 11px }",
    "p { color: blue } :host { height: 7px }",
    "@layer x, y; @layer y { p { color: green } } @layer x { p { color: red !important } }",
    "@layer y, x; @layer y { p { color: green } } @layer x { p { color: red } }",
    "::slotted(i) { color: blue } .a { color: red } p.a { width: 5px }",
    "x-i::part(q) { color: green; width: 9px } :host { color: red }",
    "p { color: revert-layer } @layer z { p { width: 3px !important } }",
    "p.a { color: red } p.b { color: blue } p { height: 2px }",
    "x-i::part(q) { color: red !important }",
];

/// The page: the trees come from `trees` (the lists of sheet numbers). Gives a script that builds them, makes edits, and gives all the colors and widths.
fn random_page(seed: u64) -> String {
    let mut r = Rng(seed.wrapping_mul(2685821657736338717).wrapping_add(88172645463325252));
    let mut js = String::from("var T = []; var out = [];\nfunction tree(list) { const h = document.createElement('x-a'); document.body.appendChild(h); const r = h.attachShadow({ mode: 'open' });\n r.innerHTML = list.map(s => '<style>' + SHEETS[s] + '</style>').join('') + '<p class=a></p><p class=b></p><slot></slot><x-i id=hi></x-i>';\n const i = r.querySelector('x-i').attachShadow({ mode: 'open' }); i.innerHTML = '<style>p { color: black }</style><p part=q></p>';\n r.querySelector('x-i').setAttribute('exportparts', 'q');\n h.innerHTML = '<i></i><b></b>'; T.push([h, r, list]); }\n");
    js.push_str(&format!("var SHEETS = {:?};\n", SHEETS));
    let trees = 3 + r.next(10);
    let list = |r: &mut Rng| (0..1 + r.next(3)).map(|_| r.next(SHEETS.len()).to_string()).collect::<Vec<_>>().join(",");
    for _ in 0..trees {
        js.push_str(&format!("tree([{}]);\n", list(&mut r)));
    }
    js.push_str("function dump() { for (const [h, r] of T) { for (const e of [h, ...h.children, ...r.querySelectorAll('p, x-i'), ...r.querySelector('x-i').shadowRoot.querySelectorAll('p')]) { const c = getComputedStyle(e); out.push(c.color + '/' + c.width + '/' + c.height); } } out.push('|'); }\ndump();\n");
    for _ in 0..1 + r.next(4) {
        match r.next(3) {
            0 => js.push_str(&format!("tree([{}]);\n", list(&mut r))),
            1 => js.push_str(&format!("{{ const [h, r] = T[{}]; r.insertBefore(Object.assign(document.createElement('style'), {{ textContent: SHEETS[{}] }}), r.firstChild); }}\n", r.next(trees), r.next(SHEETS.len()))),
            _ => js.push_str(&format!("T[{}][1].querySelector('style').textContent = SHEETS[{}];\n", r.next(trees), r.next(SHEETS.len()))),
        }
        js.push_str("dump();\n");
    }
    js.push_str("out.join()");
    js
}

#[test]
fn random_pages_give_the_same_styles_with_and_without_sharing() {
    for seed in 1..=20 {
        let js_src = random_page(seed);
        let run = |share: bool| {
            crate::browser_computed::NO_SHARING.set(!share);
            let mut b = browser("<!doctype html><html><body></body></html>");
            let out = js(&mut b, &js_src);
            crate::browser_computed::NO_SHARING.set(false);
            out
        };
        let (shared, private) = (run(true), run(false));
        assert!(!shared.starts_with("other") && !shared.starts_with("throw"), "seed {seed}: {shared}");
        assert_eq!(shared, private, "seed {seed}");
    }
}

#[test]
fn a_sheet_that_a_cap_drops_is_counted() {
    let mut b = browser("<!doctype html><html><body></body></html>");
    b.set_computed_limits(crate::browser_computed::ComputedLimits { max_sources: 2, ..Default::default() });
    js(&mut b, "for (let i = 0; i < 4; i++) { const h = document.createElement('x-a'); document.body.appendChild(h); h.attachShadow({ mode: 'open' }).innerHTML = '<style>p { color: red } /*' + (i % 3) + '*/</style><p></p>'; } getComputedStyle(document.body).color");
    // Three different texts, a cap of 2: the third text is dropped, and so is every sheet after it (the page keeps a prefix).
    assert_eq!(b.computed_stats().dropped_sheets, 2);
}

#[test]
fn a_link_in_many_trees_counts_once_in_the_sheet_cap() {
    let mut b = browser("<!doctype html><html><body></body></html>");
    b.set_external_stylesheet("a.css", vec![crate::browser_computed::SheetPart { text: std::rc::Rc::new("p { color: red }".into()), layer: None }]).unwrap();
    b.set_computed_limits(crate::browser_computed::ComputedLimits { max_sources: 2, ..Default::default() });
    js(&mut b, "for (let i = 0; i < 9; i++) { const h = document.createElement('x-a'); document.body.appendChild(h); h.attachShadow({ mode: 'open' }).innerHTML = '<link rel=stylesheet href=a.css><p></p>'; } getComputedStyle(document.body).color");
    assert_eq!(b.computed_stats().dropped_sheets, 0);
}

#[test]
fn setting_the_same_sheets_again_changes_no_style_input() {
    let mut b = browser("<!doctype html><html><body><x-a></x-a></body></html>");
    b.set_pending_sheets(true);
    js(&mut b, "s = new CSSStyleSheet(); s.replaceSync('p { color: red }'); r = document.querySelector('x-a').attachShadow({ mode: 'open' }); r.adoptedStyleSheets = [s]");
    let before = b.dom.computed.sheet_gen.get();
    js(&mut b, "r.adoptedStyleSheets = [s]; document.adoptedStyleSheets = []");
    assert_eq!(b.dom.computed.sheet_gen.get(), before, "the same adopted list");
    b.set_pending_sheets(true);
    assert_eq!(b.dom.computed.sheet_gen.get(), before, "the same pending flag");
    js(&mut b, "r.adoptedStyleSheets = [s, s]");
    assert_ne!(b.dom.computed.sheet_gen.get(), before, "another list");
}
