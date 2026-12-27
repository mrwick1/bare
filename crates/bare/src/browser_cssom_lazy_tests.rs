//! A write through `rule.style` marks the sheet and publishes its text at the next read (`browser_cssom.rs`, `Rule::written`).
//! The expected values are the results of the eager publication that this replaced: each test passes on both.
use crate::browser::*;
use crate::eng_new::NewFault as Error;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap()
}

fn browser(html: &str) -> Browser {
    let mut b = Browser::new(tree::parse(html), BrowserLimits::default(), EvalLimits { max_steps: 2_000_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    b.use_virtual_clock_at(1000.0).unwrap();
    b
}

fn js(b: &mut Browser, src: &str) -> String {
    match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(Error::Throw(v)) if crate::eng_new::is_object(v) => format!("throw:{}", b.it.get_str(v, "name")),
        Err(e) => format!("other:{e:?}"),
    }
}

const PAGE: &str = "<!doctype html><style id=s>\
.a { color: red; margin-top: 1px; width: 10px; --v: 1px; height: 4px }\n\
.b { color: red }\n\
@media (min-width: 1px) { .m { color: red; height: 5px } }\n\
@media (max-width: 1px) { .n { color: red } }\n\
@supports (display: grid) { .q { color: red } }\n\
@layer L { .l { color: red } }\n\
.w { transition: color 1s linear; color: red }\n\
.v { margin-left: var(--v) }\n\
</style>\
<div id=a class=a></div><div id=b class=b></div><div id=m class=m></div><div id=n class=n></div><div id=q class=q></div><div id=l class=l></div><div id=w class=w></div><div id=v class=\"a v\"></div>";

/// Shared helpers of the page script: `r` the rules, `c(id, prop)` a computed value.
const HELP: &str = "var s = document.getElementById('s'), r = s.sheet.cssRules; function c(id, p) { return getComputedStyle(document.getElementById(id)).getPropertyValue(p); }";

fn run(script: &str) -> String {
    let script = script.to_owned();
    big(move || {
        let mut b = browser(PAGE);
        js(&mut b, HELP);
        js(&mut b, &script)
    })
}

#[test]
fn each_kind_of_write_reaches_the_next_style_read() {
    // setProperty, a property setter, removeProperty and cssText, one read after each.
    assert_eq!(run("r[1].style.setProperty('color', 'blue'); c('b', 'color')"), "rgb(0, 0, 255)");
    assert_eq!(run("r[1].style.color = 'green'; c('b', 'color')"), "rgb(0, 128, 0)");
    assert_eq!(run("r[0].style.removeProperty('margin-top'); c('a', 'margin-top')"), "0px");
    assert_eq!(run("r[1].style.cssText = 'color: blue; top: 3px'; c('b', 'color') + c('b', 'top')"), "rgb(0, 0, 255)3px");
    assert_eq!(run("var x = r[1].style; x.color = 'blue'; x.color = 'green'; x.setProperty('top', '2px'); x.removeProperty('top'); c('b', 'color') + c('b', 'top')"), "rgb(0, 128, 0)auto");
    // Several rules written, then one read.
    assert_eq!(run("r[0].style.width = '20px'; r[1].style.color = 'blue'; r[0].style.height = '7px'; r[1].style.top = '1px'; [c('a', 'width'), c('a', 'height'), c('b', 'color'), c('b', 'top')].join()"), "20px,7px,rgb(0, 0, 255),1px");
}

#[test]
fn each_kind_of_read_sees_the_write() {
    assert_eq!(run("r[0].style.width = '33px'; document.getElementById('a').offsetWidth"), "33");
    assert_eq!(run("r[1].style.color = 'blue'; r[1].cssText"), ".b { color: blue; }");
    assert_eq!(run("r[1].style.color = 'blue'; r[0].style.width = '9px'; r[0].cssText + '|' + r.length + '|' + r[1].style.color"), ".a { color: red; margin-top: 1px; width: 9px; --v: 1px; height: 4px; }|8|blue");
    assert_eq!(run("r[0].style.width = '33px'; var e = document.getElementById('a'); e.getBoundingClientRect().width"), "33");
    // The element text does not show a CSSOM edit.
    assert_eq!(run("var t = s.textContent; r[1].style.color = 'blue'; c('b', 'color'); s.textContent === t"), "true");
}

#[test]
fn a_write_in_a_nested_rule_reaches_the_read() {
    assert_eq!(run("r[2].cssRules[0].style.color = 'blue'; c('m', 'color') + c('m', 'height')"), "rgb(0, 0, 255)5px");
    assert_eq!(run("r[2].cssRules[0].style.height = '9px'; r[2].cssText"), "@media (min-width: 1px) { .m { color: red; height: 9px; } }");
    assert_eq!(run("r[3].cssRules[0].style.color = 'blue'; c('n', 'color')"), "rgb(0, 0, 0)");
    assert_eq!(run("r[4].cssRules[0].style.color = 'blue'; c('q', 'color')"), "rgb(0, 0, 255)");
    // `@layer` has no `cssRules` here: its rules keep the sheet text.
    assert_eq!(run("r[5].cssRules + '|' + c('l', 'color')"), "undefined|rgb(255, 0, 0)");
    // A nested write, then a top-level write in the same sheet, then a read of both.
    assert_eq!(run("r[2].cssRules[0].style.color = 'blue'; r[1].style.color = 'green'; c('m', 'color') + c('b', 'color')"), "rgb(0, 0, 255)rgb(0, 128, 0)");
}

#[test]
fn important_custom_properties_and_invalid_values() {
    assert_eq!(run("r[1].style.setProperty('color', 'blue', 'important'); document.getElementById('b').style.color = 'green'; c('b', 'color') + '|' + r[1].style.getPropertyPriority('color')"), "rgb(0, 0, 255)|important");
    assert_eq!(run("r[0].style.setProperty('--v', '8px'); c('v', 'margin-left')"), "8px");
    assert_eq!(run("r[0].style.setProperty('--v', '8px'); r[0].style.removeProperty('--v'); c('v', 'margin-left')"), "0px");
    assert_eq!(run("r[1].style.color = 'not-a-color'; r[1].style.top = 'zzz'; c('b', 'color') + c('b', 'top') + r[1].cssText"), "rgb(255, 0, 0)auto.b { color: red; }");
    assert_eq!(run("r[1].style.setProperty('color', 'blue'); r[1].style.color = 'nope'; c('b', 'color')"), "rgb(0, 0, 255)");
}

#[test]
fn selector_text_and_rule_list_edits_between_writes() {
    assert_eq!(run("r[1].style.color = 'blue'; r[1].selectorText = '.a'; r[1].style.top = '2px'; c('a', 'color') + c('a', 'top') + c('b', 'color')"), "rgb(0, 0, 255)2pxrgb(0, 0, 0)");
    assert_eq!(run("r[1].style.color = 'blue'; s.sheet.insertRule('.b { top: 5px }', 0); r[2].style.color = 'green'; [r.length, r[0].cssText, r[2].cssText, c('b', 'color'), c('b', 'top')].join('|')"), "9|.b { top: 5px; }|.b { color: green; }|rgb(0, 128, 0)|5px");
    assert_eq!(run("r[1].style.color = 'blue'; s.sheet.deleteRule(0); r[0].style.top = '7px'; [r.length, r[0].cssText, c('a', 'color'), c('b', 'color'), c('b', 'top')].join('|')"), "7|.b { color: blue; top: 7px; }|rgb(0, 0, 0)|rgb(0, 0, 255)|7px");
    assert_eq!(run("r[1].style.color = 'blue'; s.sheet.deleteRule(1); c('b', 'color') + r.length"), "rgb(0, 0, 0)7");
    assert_eq!(run("r[1].style.color = 'blue'; s.sheet.insertRule('.b { top: 5px }', 7); r[1].style.top = '1px'; [r.length, r[7].cssText, c('b', 'color'), c('b', 'top')].join('|')"), "9|.b { top: 5px; }|rgb(0, 0, 255)|5px");
    // The rule inside a group: insert and delete between writes.
    assert_eq!(run("var g = r[2]; g.cssRules[0].style.color = 'blue'; g.insertRule('.m { top: 2px }', 1); g.cssRules[1].style.top = '3px'; g.cssRules[0].style.height = '8px'; [g.cssText, c('m', 'color'), c('m', 'top'), c('m', 'height')].join('|')"), "@media (min-width: 1px) { .m { color: blue; height: 8px; } .m { top: 3px; } }|rgb(0, 0, 255)|3px|8px");
    assert_eq!(run("var g = r[2]; g.cssRules[0].style.color = 'blue'; g.deleteRule(0); c('m', 'color') + g.cssRules.length"), "rgb(0, 0, 0)0");
}

#[test]
fn a_removed_rule_and_two_objects_of_one_rule() {
    assert_eq!(run("var x = r[1]; s.sheet.deleteRule(1); x.style.color = 'blue'; [c('b', 'color'), r.length, x.parentStyleSheet === null, x.style.color, x.cssText].join('|')"), "rgb(0, 0, 0)|7|true|blue|.b { color: blue; }");
    assert_eq!(run("var x = r[1]; s.sheet.deleteRule(1); x.style.color = 'blue'; r[0].style.width = '5px'; [c('b', 'color'), c('a', 'width'), r.length].join('|')"), "rgb(0, 0, 0)|5px|7");
    assert_eq!(run("var x = r[2]; var y = r[2].cssRules[0]; s.sheet.deleteRule(2); y.style.color = 'blue'; r[1].style.top = '1px'; [c('m', 'color'), r.length, y.cssText].join('|')"), "rgb(0, 0, 0)|7|.m { color: blue; height: 5px; }");
    assert_eq!(run("var d1 = r[1].style, d2 = r[1].style; d1.color = 'blue'; d2.setProperty('top', '2px'); [d1 === d2, c('b', 'color'), c('b', 'top'), r[1].cssText].join('|')"), "true|rgb(0, 0, 255)|2px|.b { color: blue; top: 2px; }");
    assert_eq!(run("var x = r[1], y = document.styleSheets[0].cssRules[1]; x.style.color = 'blue'; y.style.top = '4px'; [x === y, c('b', 'color'), c('b', 'top')].join('|')"), "true|rgb(0, 0, 255)|4px");
    // A write to a rule whose sheet text was replaced by the element text.
    assert_eq!(run("var x = r[1]; x.style.color = 'blue'; s.textContent = '.b { color: green }'; x.style.top = '1px'; [c('b', 'color'), c('b', 'top'), s.sheet.cssRules.length, s.sheet.cssRules[0] === x].join('|')"), "rgb(0, 128, 0)|auto|1|false");
}

#[test]
fn a_disabled_or_removed_sheet_and_a_sheet_that_returns() {
    assert_eq!(run("r[1].style.color = 'blue'; s.disabled = true; var off = c('b', 'color'); s.disabled = false; off + '|' + c('b', 'color')"), "rgb(0, 0, 255)|rgb(0, 0, 255)");
    assert_eq!(run("r[1].style.color = 'blue'; var p = s.parentNode; p.removeChild(s); var off = c('b', 'color'); r[1].style.top = '2px'; p.appendChild(s); off + '|' + c('b', 'color') + c('b', 'top')"), "rgb(0, 0, 0)|rgb(0, 0, 255)2px");
    assert_eq!(run("r[1].style.color = 'blue'; r[1].style.top = '2px'; s.disabled = true; r[1].style.top = '3px'; c('b', 'top'); s.disabled = false; c('b', 'color') + c('b', 'top')"), "rgb(0, 0, 255)3px");
}

#[test]
fn media_queries_follow_a_write() {
    // `matchMedia` and the `@media` rule agree after a write, and a write inside a `max-width` rule shows when it matches.
    assert_eq!(run("r[3].cssRules[0].style.color = 'blue'; r[2].cssRules[0].style.color = 'green'; [matchMedia('(min-width: 1px)').matches, c('m', 'color'), c('n', 'color')].join()"), "true,rgb(0, 128, 0),rgb(0, 0, 0)");
}

#[test]
fn a_transition_starts_from_the_written_value() {
    big(|| {
        let mut b = browser(PAGE);
        js(&mut b, HELP);
        assert_eq!(js(&mut b, "c('w', 'color')"), "rgb(255, 0, 0)");
        js(&mut b, "r[6].style.color = 'blue'; 0");
        b.advance_time(500.0, 100).unwrap();
        assert_eq!(js(&mut b, "c('w', 'color')"), "rgb(132, 0, 123)");
        b.advance_time(600.0, 100).unwrap();
        assert_eq!(js(&mut b, "c('w', 'color')"), "rgb(0, 0, 255)");
    });
}

#[test]
fn a_frame_sees_the_write() {
    big(|| {
        let mut b = browser(PAGE);
        js(&mut b, HELP);
        js(&mut b, "var seen = []; r[0].style.width = '41px'; requestAnimationFrame(function () { seen.push(document.getElementById('a').offsetWidth); r[0].style.width = '42px'; requestAnimationFrame(function () { seen.push(document.getElementById('a').offsetWidth); }); }); 0");
        b.advance_time(100.0, 100).unwrap();
        assert_eq!(js(&mut b, "seen.join()"), "41,42");
    });
}

#[test]
fn a_constructed_sheet_adopted_by_the_document_or_a_shadow_root() {
    let run = |script: &str| {
        let script = script.to_owned();
        big(move || {
            let mut b = browser("<!doctype html><div id=a class=a></div><div id=h></div>");
            js(&mut b, "var sh = new CSSStyleSheet(); sh.replaceSync('.a { color: red; top: 1px } .b { color: red } @media (min-width: 1px) { .a { left: 2px } }'); var r = sh.cssRules; document.adoptedStyleSheets = [sh]; var root = document.getElementById('h').attachShadow({ mode: 'open' }); root.innerHTML = '<p id=sp class=a></p>'; var sh2 = new CSSStyleSheet(); sh2.replaceSync('.a { color: red }'); root.adoptedStyleSheets = [sh2]; function c(el, p) { return getComputedStyle(typeof el == 'string' ? document.getElementById(el) : el).getPropertyValue(p); }");
            js(&mut b, &script)
        })
    };
    assert_eq!(run("r[0].style.color = 'blue'; r[0].style.top = '9px'; c('a', 'color') + c('a', 'top')"), "rgb(0, 0, 255)9px");
    assert_eq!(run("r[0].style.color = 'blue'; sh.insertRule('.a { width: 3px }', 1); r[0].style.top = '9px'; sh.deleteRule(1); [r.length, c('a', 'color'), c('a', 'top'), c('a', 'width')].join()"), "3,rgb(0, 0, 255),9px,1264px");
    assert_eq!(run("r[2].cssRules[0].style.left = '7px'; c('a', 'left')"), "7px");
    assert_eq!(run("var x = sh2.cssRules[0]; x.style.color = 'blue'; c(root.getElementById('sp'), 'color')"), "rgb(0, 0, 255)");
    assert_eq!(run("r[0].style.color = 'blue'; document.adoptedStyleSheets = []; var off = c('a', 'color'); r[0].style.color = 'green'; document.adoptedStyleSheets = [sh]; off + '|' + c('a', 'color')"), "rgb(0, 0, 0)|rgb(0, 128, 0)");
    assert_eq!(run("r[1].style.color = 'blue'; sh.replaceSync('.a { color: green }'); r[0].style.top = '1px'; [r.length, c('a', 'color'), c('a', 'top')].join()"), "1,rgb(0, 128, 0),1px");
    // Existing behavior (Chrome keeps the new text): a write to a rule of the replaced text, before any read of the new rules, empties the sheet.
    assert_eq!(run("var x = r[1]; x.style.color = 'blue'; sh.replaceSync('.a { color: green }'); x.style.top = '1px'; [r.length, c('a', 'color'), c('a', 'top')].join()"), "0,rgb(0, 0, 0),auto");
    assert_eq!(run("var x = r[1]; x.style.color = 'blue'; sh.replaceSync('.a { color: green }'); r.length; x.style.top = '1px'; [r.length, c('a', 'color'), c('a', 'top')].join()"), "1,rgb(0, 128, 0),auto");
}

#[test]
fn a_write_after_the_element_text_changed_follows_the_new_text() {
    assert_eq!(run("r[1].style.color = 'blue'; s.textContent = '.b { color: green }'; c('b', 'color')"), "rgb(0, 128, 0)");
    assert_eq!(run("var x = r[1]; x.style.color = 'blue'; s.textContent = '.b { color: green } '; var y = s.sheet.cssRules[0]; y.style.top = '1px'; [c('b', 'color'), c('b', 'top'), s.sheet.cssRules.length].join('|')"), "rgb(0, 128, 0)|1px|1");
}

#[test]
fn many_writes_cost_no_more_with_more_rules() {
    use crate::browser_cssom::take_work;
    big(|| {
        let measure = |n: usize| {
            let mut css = String::new();
            for i in 0..n {
                css.push_str(&format!(".c{i} {{ color: red; margin: {i}px }}\n"));
            }
            let mut b = browser(&format!("<style id=s>{css}</style><p class=c3>x</p>"));
            js(&mut b, "var s = document.getElementById('s'), r = s.sheet.cssRules, p = document.querySelector('p'); r[0].style.top = '1px'; 0");
            // The first write makes the sheet text the text in use: it costs once.
            js(&mut b, "getComputedStyle(p).color");
            take_work();
            js(&mut b, "for (var i = 0; i < 50; i++) r[i % 3].style.setProperty('top', i + 'px'); 0");
            let writes = take_work();
            assert_eq!(js(&mut b, "r[3].style.color = 'blue'; getComputedStyle(p).color"), "rgb(0, 0, 255)");
            (writes, take_work())
        };
        let (small, large) = (measure(100), measure(1000));
        // No entry is written by the writes. One read after them publishes the sheet once.
        assert_eq!(small.0, (2, 0));
        assert_eq!(large.0, (2, 0));
        assert_eq!(small.1, (1, 100));
        assert_eq!(large.1, (1, 1000));
    });
}

/// A random run of writes and reads on a sheet, then the same final sheet in a page that is built from nothing.
#[test]
fn a_random_run_gives_the_styles_of_the_final_sheet() {
    big(|| {
        let mut seed = 0x9e3779b97f4a7c15_u64;
        let mut next = move |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        let classes = 8;
        let body: String = (0..classes).map(|i| format!("<div id=e{i} class=\"k{i}\"></div>")).collect();
        let mut css = String::new();
        for i in 0..classes {
            match i % 4 {
                0 => css.push_str(&format!(".k{i} {{ color: red; width: {i}px }}\n")),
                1 => css.push_str(&format!("@media (min-width: 1px) {{ .k{i} {{ color: red; height: {i}px }} }}\n")),
                2 => css.push_str(&format!("@supports (display: grid) {{ .k{i} {{ color: red; top: {i}px }} }}\n")),
                _ => css.push_str(&format!("@layer L{i} {{ .k{i} {{ color: red; left: {i}px }} }}\n")),
            }
        }
        let probe = "function snap() { var o = []; for (var i = 0; i < 8; i++) { var cs = getComputedStyle(document.getElementById('e' + i)); o.push([cs.color, cs.width, cs.height, cs.top, cs.left, cs.marginTop, cs.getPropertyValue('--z')].join()); } return o.join(';'); }";
        for round in 0..12 {
            let mut b = browser(&format!("<!doctype html><style id=s>{css}</style>{body}"));
            js(&mut b, &format!("var s = document.getElementById('s'), sh = s.sheet, r = sh.cssRules; {probe} function target(i) {{ var x = r[i % r.length]; return x.cssRules && x.cssRules.length ? x.cssRules[0] : x; }} 0"));
            let props = [("color", "blue"), ("color", "green"), ("width", "30px"), ("height", "8px"), ("top", "2px"), ("left", "3px"), ("margin-top", "4px"), ("--z", "5px"), ("color", "bad")];
            let mut reads = Vec::new();
            for _ in 0..60 {
                let script = match next(10) {
                    0..=4 => {
                        let (p, v) = props[next(props.len() as u64) as usize];
                        format!("target({}).style.setProperty('{p}', '{v}', '{}'); 0", next(16), if next(5) == 0 { "important" } else { "" })
                    }
                    5 => format!("target({}).style.removeProperty('{}'); 0", next(16), props[next(props.len() as u64) as usize].0),
                    6 => format!("target({}).style.cssText = 'color: {}; top: {}px'; 0", next(16), ["red", "blue"][next(2) as usize], next(9)),
                    7 => format!("sh.insertRule('.k{} {{ margin-top: {}px }}', {}); 0", next(8), next(9), next(10)),
                    8 => "if (r.length > 4) sh.deleteRule(r.length - 1 - 0); 0".to_owned(),
                    _ => {
                        reads.push(js(&mut b, "snap()"));
                        continue;
                    }
                };
                let out = js(&mut b, &script);
                assert!(!out.starts_with("other:"), "round {round}: {script}: {out}");
            }
            let live = js(&mut b, "snap()");
            let text = js(&mut b, "Array.prototype.map.call(r, function (x) { return x.cssText; }).join('\\n')");
            let mut fresh = browser(&format!("<!doctype html><style id=s>{text}</style>{body}"));
            js(&mut fresh, probe);
            assert_eq!(live, js(&mut fresh, "snap()"), "round {round}: {text}");
            assert!(reads.iter().all(|r| !r.is_empty()));
        }
    });
}
