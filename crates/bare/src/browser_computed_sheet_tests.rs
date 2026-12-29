//! A sheet that comes, goes or changes in the middle of the list keeps the rules of the other sheets, and the page restyles only what its rules match.

use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

const PAGE: &str = "<!doctype html><head><style id=s1>.a{width:10px;color:red}.b{width:20px}p{height:7px}</style><style id=s2>.a{width:11px}.c p{height:9px}</style></head>\
    <div id=d class=c><p id=x class=a>one<p id=y>two</div><div id=e><p>1<p>2<p>3<p>4<p>5<p>6</div>";

fn page(html: &str) -> Browser {
    let mut b = Browser::new(tree::parse(html), BrowserLimits::default(), EvalLimits::default(), HeapLimits::default()).expect("browser");
    js(&mut b, HELP);
    b
}

/// `all()` is the styles that the test looks at, of every element.
const HELP: &str = "var x = document.getElementById('x'), d = document.getElementById('d'), first = document.querySelector('style');\
    function sheet(text, before) { var s = document.createElement('style'); s.textContent = text; document.head.insertBefore(s, before || null); return s; }\
    function all() { return [...document.querySelectorAll('body, body *')].map((e) => { var c = getComputedStyle(e), g = getComputedStyle(e, '::before');\
        return [c.color, c.marginTop, c.paddingLeft, c.fontSize, c.zIndex, c.display, g.content, g.color].join(); }).join('|'); }";

fn js(b: &mut Browser, src: &str) -> String {
    let v = b.run_script(src).expect("script");
    b.it.display(v)
}

#[test]
fn a_sheet_in_the_middle_restyles_what_it_matches() {
    let mut b = page(PAGE);
    assert_eq!(js(&mut b, "x.offsetWidth + ' ' + x.offsetHeight"), "11 9");
    let one = b.computed_stats();
    // Before the first sheet, between the two, and out again. The place in the page settles a tie, not the time.
    assert_eq!(js(&mut b, "var s = sheet('.a{width:5px;margin-top:3px}', first); x.offsetWidth + getComputedStyle(x).marginTop"), "113px");
    assert_eq!(js(&mut b, "var t = sheet('.a{color:blue;width:6px}', document.getElementById('s2')); x.offsetWidth + getComputedStyle(x).color"), "11rgb(0, 0, 255)");
    assert_eq!(js(&mut b, "document.getElementById('s2').remove(); x.offsetWidth + ' ' + x.offsetHeight"), "6 7");
    assert_eq!(js(&mut b, "t.textContent = '.a{color:green}'; x.offsetWidth + getComputedStyle(x).color"), "10rgb(0, 128, 0)");
    // A sheet at the end after it.
    assert_eq!(js(&mut b, "sheet('.a{width:1px}'); x.offsetWidth"), "1");
    let now = b.computed_stats();
    assert_eq!(now.computes, one.computes, "no second cascade of the page");
    assert_eq!(now.builds, one.builds + 5);
}

#[test]
fn a_rule_that_left_with_the_class_that_it_read() {
    let mut b = page(PAGE);
    assert_eq!(js(&mut b, "x.offsetHeight"), "9");
    // The rule `.c p` goes, and so does the class, before the next read.
    assert_eq!(js(&mut b, "document.getElementById('s2').remove(); d.className = ''; x.offsetHeight"), "7");
}

#[test]
fn a_linked_sheet_that_arrives_with_no_change_of_the_tree() {
    let mut b = page("<!doctype html><head><link rel=stylesheet href=a.css><style>.a{color:red}</style></head><div id=d><p id=x class=a>one<p>two<p>three<p>four</div>");
    b.set_pending_sheets(true);
    assert_eq!(js(&mut b, "getComputedStyle(x).color + getComputedStyle(x).marginTop + x.offsetWidth * 0"), "rgb(255, 0, 0)16px0");
    let one = b.computed_stats().computes;
    b.set_external_stylesheet("a.css", vec![crate::browser_computed::SheetPart { text: std::rc::Rc::new(".a{color:blue;margin-top:2px}".into()), layer: None }]).expect("sheet");
    assert_eq!(js(&mut b, "getComputedStyle(x).color + getComputedStyle(x).marginTop"), "rgb(255, 0, 0)2px");
    assert_eq!(b.computed_stats().computes, one);
}

#[test]
fn keyframes_and_faces_follow_the_order_of_the_page() {
    let mut b = page(PAGE);
    js(&mut b, "x.offsetWidth; sheet('@keyframes k{to{width:1px}}@font-face{font-family:F;src:url(b.woff)}')");
    js(&mut b, "x.offsetWidth; var s = sheet('@keyframes k{to{width:2px}}@font-face{font-family:F;src:url(a.woff)}', first); x.offsetWidth");
    let faces = |b: &Browser| format!("{:?}", b.font_rules().expect("rules").font_faces());
    let text = faces(&b);
    assert!(text.find("a.woff").expect("a") < text.find("b.woff").expect("b"), "{text}");
    let last = |b: &Browser| b.font_rules().expect("rules").frames("k").iter().map(|f| f.1.to_string()).collect::<String>();
    assert_eq!(last(&b), "width:1px");
    js(&mut b, "s.remove(); x.offsetWidth");
    assert_eq!(last(&b), "width:1px");
    assert!(!faces(&b).contains("a.woff"));
}

/// Random edits of the sheets, the classes and the tree against a page that gets the same document at once.
#[test]
fn random_edits_give_the_styles_of_a_new_page() {
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as usize % n
    };
    const LEFT: [&str; 14] = [".a", ".b", ".c", "p", "div", ".a .b", ".c > p", ".a + p", "p:nth-child(2)", ":has(> .b)", "p::before", ".b::before", ".a:not(.b)", "p:last-child"];
    const RIGHT: [&str; 10] = ["color:red", "color:blue", "margin-top:1px", "margin-top:2px", "padding-left:3em", "font-size:20px", "z-index:4", "content:'x'", "display:none", "color:lime!important"];
    let mut kept = 0;
    for round in 0..60 {
        let mut b = page(PAGE);
        js(&mut b, "all()");
        let mut acts = Vec::new();
        for step in 0..12 {
            for _ in 0..=next(3) {
                let mut text = String::new();
                for _ in 0..=next(4) {
                    text += &format!("{}{{{};{}}}", LEFT[next(LEFT.len())], RIGHT[next(RIGHT.len())], RIGHT[next(RIGHT.len())]);
                }
                match next(24) {
                    0 => text = format!("@layer q{{{text}}}"),
                    1 => text = format!("@media (min-width:1px){{{text}}}"),
                    2 => text += "@property --q{syntax:'*';inherits:false}",
                    _ => {}
                }
                let (n, class) = (next(1000), ["a", "b", "c", "a b", ""][next(5)]);
                let pick = |list: &str| format!("var l = document.querySelectorAll('{list}'), n = l[{n} % l.length];");
                let act = match next(7) {
                    0 | 1 => pick("style") + &format!("sheet({text:?}, n)"),
                    2 => format!("sheet({text:?})"),
                    3 => pick("style") + "if (l.length > 1) n.remove()",
                    4 => pick("style") + &format!("n.textContent = {text:?}"),
                    5 => pick("body *") + &format!("n.className = '{class}'"),
                    _ => pick("body *") + &format!("var p = document.createElement('p'); p.className = '{class}'; if (n) n.before(p)"),
                };
                js(&mut b, &format!("{{ {act} }}"));
                acts.push(act);
            }
            let html = js(&mut b, "document.documentElement.outerHTML");
            let before = b.computed_stats();
            let now = js(&mut b, "all()");
            let after = b.computed_stats();
            acts.push(format!("read: {} builds, {} cascades", after.builds - before.builds, after.computes - before.computes));
            kept += usize::from(after.builds > before.builds && after.computes == before.computes);
            bare_css::rule_cache::clear();
            let mut new = page(&format!("<!doctype html>{html}"));
            assert_eq!(now, js(&mut new, "all()"), "round {round} step {step}: {acts:#?} {html}");
        }
    }
    assert!(kept > 100, "{kept}");
}

/// A page that writes the same sheet again and again: the rules that left do not pile up, and the page stays right.
#[test]
fn a_sheet_that_changes_many_times() {
    let mut b = page(PAGE);
    js(&mut b, "x.offsetWidth");
    let len = b.font_rules().expect("rules").len();
    for i in 1..2000 {
        let text = if i % 3 == 0 { String::new() } else { format!(".a{{width:{i}px;color:red}}.b{{width:20px}}p{{height:{i}px}}") };
        js(&mut b, &format!("first.textContent = '{text}'; document.getElementById('s2').textContent = '.c p{{margin:{i}px}}'"));
        if i % 97 == 0 || i > 1990 {
            assert_eq!(js(&mut b, "getComputedStyle(x).color + getComputedStyle(x).marginTop"), format!("{}{i}px", if i % 3 == 0 { "rgb(0, 0, 0)" } else { "rgb(255, 0, 0)" }));
        } else {
            js(&mut b, "x.offsetTop");
        }
    }
    let rules = b.font_rules().expect("rules");
    assert!(rules.len() <= len && rules.heap_bytes() < 2_000_000, "{} {}", rules.len(), rules.heap_bytes());
}
