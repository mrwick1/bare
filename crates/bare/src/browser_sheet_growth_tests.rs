//! A script that adds rules to one big sheet (`insertRule`, as the libraries that write CSS from a script do) keeps the styles of the page, also when the other
//! rules of the sheet style most of it.

use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

const RULES: &str = ".a{color:red}.b{margin-top:calc(1px + 1em)}.c .a{padding-left:2px}p::before{content:'x';color:blue}.g{display:grid;grid-template-columns:1fr 20px}.v{--w:7px}.v p{z-index:3;width:var(--w)}\
@media (min-width:1px){.a.b{font-size:19px}}@keyframes k{to{width:1px}}";

fn page(html: &str) -> Browser {
    let mut b = Browser::new(tree::parse(html), BrowserLimits::default(), EvalLimits::default(), HeapLimits::default()).expect("browser");
    js(&mut b, "var S = document.querySelector('#big');\
        function all() { return [...document.querySelectorAll('body, body *')].map((e) => { var c = getComputedStyle(e), g = getComputedStyle(e, '::before');\
            return [c.color, c.marginTop, c.paddingLeft, c.fontSize, c.zIndex, c.display, c.width, c.height, c.gridTemplateColumns, g.content, g.color].join(); }).join('|'); }");
    b
}

fn js(b: &mut Browser, src: &str) -> String {
    let v = b.run_script(src).expect("script");
    b.it.display(v)
}

fn big(more: &str) -> String {
    (0..700).map(|i| format!(".z{i} p{{color:rgb({},1,1)}}", i % 250)).collect::<String>() + RULES + more
}

const BODY: &str = "<div class='c v'><p class=a>1<p class='a b'>2<p>3</div><div class=g><p class=b>4<p>5</div><p>6<p>7<p>8<p>9";

fn whole(sheet: &str, body: &str) -> String {
    format!("<!doctype html><head><style>.a{{color:green}}p{{height:7px}}</style><style id=big>{sheet}</style><style>.c{{z-index:1}}</style></head><body>{body}</body>")
}

#[test]
fn rules_that_a_script_adds_one_by_one_make_no_cascade_of_the_page() {
    let mut b = page(&whole(&big(""), BODY));
    js(&mut b, "all()");
    let one = b.computed_stats();
    for i in 0..60 {
        // A rule at the end for a class that an element gets, a read after each.
        let got = js(&mut b, &format!("S.sheet.insertRule('p.n{i}{{z-index:{i};width:{}px}}', S.sheet.cssRules.length); var p = document.querySelectorAll('p')[{i} % 9]; p.className += ' n{i}'; getComputedStyle(p).zIndex + ' ' + getComputedStyle(p).width", i + 10));
        assert_eq!(got, format!("{i} {}px", i + 10));
    }
    let now = b.computed_stats();
    // The first change cuts the sheet in pieces (`sheet_pieces`): all its rules are new.
    assert_eq!((now.computes - one.computes, now.builds - one.builds), (1, 60));
}

#[test]
fn random_rules_in_a_big_sheet_give_the_styles_of_a_new_page() {
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let mut next = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as usize % n
    };
    const LEFT: [&str; 12] = [".a", ".b", ".c", "p", ".a .b", ".c > p", ".a + p", "p:nth-child(2)", "p::before", ".b::before", ".a:not(.b)", ".v"];
    const RIGHT: [&str; 12] = ["color:blue", "margin-top:1px", "margin-top:calc(2px + 1em)", "padding-left:3em", "font-size:20px", "z-index:4", "content:'y'", "display:none", "display:grid", "grid-template-columns:2fr 30px", "--w:11px", "color:lime!important"];
    let mut b = page(&whole(&big(""), BODY));
    js(&mut b, "all()");
    let one = b.computed_stats();
    for step in 0..120 {
        for _ in 0..=next(2) {
            let rule = format!("{}{{{};{}}}", LEFT[next(LEFT.len())], RIGHT[next(RIGHT.len())], RIGHT[next(RIGHT.len())]);
            let (n, class) = (next(1000), ["a", "b", "c", "a b", "g", "v", ""][next(7)]);
            js(&mut b, &match next(6) {
                0..=2 => format!("S.sheet.insertRule({rule:?}, {n} % 3 ? S.sheet.cssRules.length : {n} % S.sheet.cssRules.length)"),
                3 => "if (S.sheet.cssRules.length > 700) S.sheet.deleteRule(S.sheet.cssRules.length - 1)".to_string(),
                4 => format!("{{ let l = document.querySelectorAll('body *'); l[{n} % l.length].className = '{class}' }}"),
                _ => format!("{{ let l = document.querySelectorAll('body *'), p = document.createElement('p'); p.className = '{class}'; l[{n} % l.length].before(p) }}"),
            });
        }
        let now = js(&mut b, "all()");
        let (sheet, body) = (js(&mut b, "[...S.sheet.cssRules].map((r) => r.cssText).join('')"), js(&mut b, "document.body.innerHTML"));
        // The new page must not take the set of the other one.
        bare_css::rule_cache::clear();
        let mut new = page(&whole(&sheet, &body));
        assert_eq!(now, js(&mut new, "all()"), "step {step}");
    }
    let now = b.computed_stats();
    // A rule for more than half of the page styles all of it.
    assert!(now.builds - one.builds > 60 && now.computes - one.computes < 40, "{} builds, {} cascades", now.builds - one.builds, now.computes - one.computes);
}
