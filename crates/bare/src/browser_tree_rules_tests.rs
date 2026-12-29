//! The rules of the shadow trees after changes of their sheets: only what changed is read again (`update_rules`, `RuleSet::add_tree`), and a big sheet that
//! trees with other lists share is read once.

use crate::browser::*;
use crate::browser_computed::NO_SHARING;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

fn js(b: &mut Browser, src: &str) -> String {
    match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(e) => format!("other {e:?}"),
    }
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

/// `B` in a text stands for a long comment: the sheet is then big enough for rules of its own (`UNIT_FROM`).
const SHEETS: [&str; 14] = [
    "B p { color: red } .a { width: 11px } :host { margin-top: 1px }",
    "B p { color: blue } :host { height: 7px } ::slotted(i) { color: red }",
    "B .a { color: green; width: 12px } p::before { content: 'x'; color: red } x-i::part(q) { color: blue }",
    "B @layer y, x; @layer y { p { color: green } } @layer x { p { color: red } }",
    "B @media (min-width: 1px) { .b { color: teal } } p { height: 3px } :host(.on) { width: 40px }",
    "p { color: red } .a { width: 13px }",
    "@layer x, y; @layer y { p { color: green } } @layer x { p { color: red !important } }",
    "::slotted(i) { color: blue } .a { color: red } p.a { width: 5px }",
    "x-i::part(q) { color: green; width: 9px } :host { color: red }",
    "p.a { color: red } p.b { color: blue } p { height: 2px } p::before { content: 'y'; color: lime }",
    "p { color: revert-layer } @layer z { p { width: 3px !important } }",
    "@property --z { syntax: '*'; inherits: true } :host { --z: 8px } p { width: var(--z) }",
    "@property --z { syntax: '<length>'; inherits: false; initial-value: 4px } p { width: var(--z) }",
    "",
];
const PAGE: [&str; 7] = ["x-a { color: olive }", "B x-a::part(q) { color: navy } i { width: 6px }", "@layer m { x-a { height: 9px } }", "body > x-a:first-child { width: 77px }", "B x-a { height: 8px } p { color: gold }", "x-a { margin-top: var(--z) }", "@property --z { syntax: '<length>'; inherits: false; initial-value: 21px }"];

fn random_page(seed: u64) -> String {
    let mut r = Rng(seed.wrapping_mul(2685821657736338717).wrapping_add(88172645463325252));
    let big = "/*".to_string() + &"-".repeat(5000) + "*/";
    let texts = |all: &[&str]| format!("{:?}", all.iter().map(|s| s.replacen("B ", &big, 1)).collect::<Vec<_>>());
    let mut js = format!("var SHEETS = {}, PAGE = {};\n", texts(&SHEETS), texts(&PAGE));
    js.push_str(
        "var T = [], out = [];
const sheet = t => { const s = new CSSStyleSheet(); s.replaceSync(t); return s; };
const style = t => Object.assign(document.createElement('style'), { textContent: t });
function tree(list, at) { const h = document.createElement('x-a'); document.body.insertBefore(h, document.body.children[at] || null); const r = h.attachShadow({ mode: 'open' });
 r.innerHTML = '<p class=a></p><p class=b></p><slot></slot><x-i exportparts=q></x-i>'; r.prepend(...list.map(s => style(SHEETS[s])));
 r.querySelector('x-i').attachShadow({ mode: 'open' }).innerHTML = '<style>p { color: black }</style><p part=q></p>'; h.innerHTML = '<i></i><b></b>'; T.push(h); }
function dump() { for (const h of T) { if (!h.isConnected) continue; const r = h.shadowRoot; for (const e of [h, ...h.children, ...r.querySelectorAll('p, x-i'), ...r.querySelector('x-i').shadowRoot.querySelectorAll('p')]) { const c = getComputedStyle(e), b = getComputedStyle(e, '::before'); out.push(c.color + '/' + c.width + '/' + c.height + '/' + c.marginTop + b.content + b.color); } } out.push('|'); }
",
    );
    let list = |r: &mut Rng| (0..1 + r.next(4)).map(|_| r.next(SHEETS.len()).to_string()).collect::<Vec<_>>().join(",");
    let trees = 3 + r.next(6);
    for _ in 0..trees {
        js.push_str(&format!("tree([{}], {});\n", list(&mut r), r.next(9)));
    }
    js.push_str("dump();\n");
    for _ in 0..6 {
        let (t, s) = (format!("T[{}]", r.next(trees)), format!("style(SHEETS[{}])", r.next(SHEETS.len())));
        let line = match r.next(12) {
            0 | 1 => format!("tree([{}], {});", list(&mut r), r.next(9)),
            2 => format!("{t}.shadowRoot.prepend({s});"),
            3 => format!("{t}.shadowRoot.append({s});"),
            4 => format!("{{ const s = {t}.shadowRoot.querySelector('style'); if (s) s.textContent = SHEETS[{}]; }}", r.next(SHEETS.len())),
            5 => format!("{{ const s = {t}.shadowRoot.querySelector('style'); if (s) s.remove(); }}"),
            6 => format!("{t}.remove();"),
            7 => format!("document.body.prepend({t});"),
            8 => format!("{t}.shadowRoot.adoptedStyleSheets = [{}].map(i => sheet(SHEETS[i]));", list(&mut r)),
            9 => format!("{t}.shadowRoot.adoptedStyleSheets = [];"),
            10 => format!("document.head.insertBefore(style(PAGE[{}]), document.head.children[{}] || null);", r.next(PAGE.len()), r.next(3)),
            _ => format!("{{ const s = document.head.children[{}]; if (s) s.remove(); }} {t}.className = 'on';", r.next(3)),
        };
        js.push_str(&line);
        // Two changes before one read, sometimes.
        js.push_str(if r.next(4) == 0 { "\n" } else { "\ndump();\n" });
    }
    js.push_str("dump(); out.join()");
    js
}

fn same_with_new_rules(seeds: std::ops::Range<u64>) {
    for seed in seeds {
        let src = random_page(seed);
        let run = |share: bool| {
            NO_SHARING.set(!share);
            let mut b = Browser::new(tree::parse("<!doctype html><html><head></head><body></body></html>"), BrowserLimits::default(), EvalLimits { max_steps: 500_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
            let out = js(&mut b, &src);
            NO_SHARING.set(false);
            out
        };
        let (kept, new) = (run(true), run(false));
        assert!(!new.starts_with("other"), "seed {seed}: {new}");
        assert_eq!(kept, new, "seed {seed}");
    }
}

#[test]
fn random_changes_of_the_sheets_give_the_styles_of_new_rules() {
    same_with_new_rules(1..40);
}

fn after(src: &str) -> String {
    let mut b = Browser::new(tree::parse("<!doctype html><body>"), BrowserLimits::default(), EvalLimits::default(), HeapLimits::default()).expect("browser");
    let make = "const out = [], big = '/*' + '-'.repeat(5000) + '*/', sheet = t => { const s = new CSSStyleSheet(); s.replaceSync(t); return s; };
function tree(...sheets) { const h = document.createElement('x-a'); document.body.append(h); h.attachShadow({ mode: 'open' }).innerHTML = '<p>t</p>'; h.shadowRoot.adoptedStyleSheets = sheets; return h; }
const read = h => { const g = (e, k) => getComputedStyle(e)[k]; out.push(g(h, 'marginTop') + ' ' + g(h.shadowRoot.firstChild, 'width')); };";
    js(&mut b, &format!("{make}\n{src}; out.join()"))
}

#[test]
fn a_tree_that_gets_or_loses_all_its_sheets_is_styled_again() {
    let src = "const a = tree(sheet('p { width: 3px }')), b = tree(); read(a); read(b);
b.shadowRoot.adoptedStyleSheets = [sheet(big + ':host { margin-top: 5px } p { width: 7px }')]; read(b); read(a);
b.shadowRoot.adoptedStyleSheets = [sheet('p { width: 8px }')]; read(b);
b.shadowRoot.adoptedStyleSheets = []; b.shadowRoot.firstChild.style.width = '9px'; read(b); read(a)";
    let got: Vec<String> = after(src).split(',').map(str::to_string).collect();
    assert_eq!((&got[0][..], &got[2][..], &got[3][..], &got[4][..], &got[5][..], &got[6][..]), ("0px 3px", "5px 7px", "0px 3px", "0px 8px", "0px 9px", "0px 3px"));
}

#[test]
fn a_big_sheet_with_a_layer_keeps_the_order_of_each_tree() {
    let src = "const s = big + '@layer y, x; @layer y { p { width: 1px } } @layer x { p { width: 2px } }';
read(tree(sheet(s))); read(tree(sheet('@layer x, y;'), sheet(s))); read(tree(sheet(s), sheet('i { color: red }')))";
    assert_eq!(after(src), "0px 2px,0px 1px,0px 2px");
}

/// `SEEDS=from..to`: more of the same.
#[test]
#[ignore = "slow"]
fn random_changes_for_many_seeds() {
    let seeds = std::env::var("SEEDS").unwrap_or("100..1000".into());
    let (from, to) = seeds.split_once("..").unwrap();
    same_with_new_rules(from.parse().unwrap()..to.parse().unwrap());
}
