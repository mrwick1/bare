//! A change of transforms only (`Change::Move`) lays nothing out: the boxes of the last layout get their moves again (`Dom::layout_moved`).

use crate::browser_frame_damage_tests::{same_frames, snap};
use crate::browser_layout_damage_tests::*;
use crate::page::Page;

fn list(css: &str) -> Page {
    let rows: String = (0..300).map(|i| format!("<div id=r{i} class=r><b>row</b> {i}</div>")).collect();
    let mut p = page(&format!("<!doctype html><style>body {{ margin: 0 }} .r {{ height: 20px }} {css}</style>{rows}"));
    js(&mut p, "document.body.offsetWidth");
    // The first read after a change makes the layout that keeps its results.
    js(&mut p, "(r3.style.width = '90px', r3.offsetWidth)");
    p
}

/// The layouts that `src` makes, and what it gives.
fn made(p: &mut Page, src: &str) -> (u64, String) {
    let before = layouts(p);
    let out = js(p, src);
    (layouts(p) - before, out)
}

#[test]
fn a_read_after_a_new_transform_makes_no_layout() {
    let mut p = list("");
    for (edit, x, w) in [
        ("transform = 'translateX(30px)'", 30, 90),
        ("transform = 'translate(50%, 0)'", 45, 90),
        ("transform = 'translate(40px) scale(2)'", -5, 180),
        ("translate = '5px'", 0, 180),
        ("transform = ''", 5, 90),
        ("translate = ''", 0, 90),
        ("rotate = '180deg'", 0, 90),
        ("transformOrigin = '0 0'", -90, 90),
        ("scale = '2 1'", -180, 180),
    ] {
        let (n, out) = made(&mut p, &format!("(r3.style.{edit}, (function (r) {{ return Math.round(r.x) + ' ' + Math.round(r.width) }})(r3.getBoundingClientRect()))"));
        assert_eq!((n, out), (0, format!("{x} {w}")), "{edit}");
    }
    // The text in the box moves with it, and the box after it stays.
    js(&mut p, "r3.style.cssText = 'transform: translate(7px, 3px)'");
    assert_eq!(js(&mut p, "[r3.firstChild.getBoundingClientRect().x, r3.getBoundingClientRect().y, r4.getBoundingClientRect().y].join()"), "7,63,80");
}

#[test]
fn a_transform_and_a_size_in_one_step_make_a_layout() {
    let mut p = list("");
    let (n, out) = made(&mut p, "(r3.style.cssText = 'width: 90px; transform: translateX(9px); height: 50px', [r3.getBoundingClientRect().x, r4.getBoundingClientRect().y].join())");
    assert_eq!((n, out.as_str()), (1, "9,110"));
    let (n, out) = made(&mut p, "(r3.style.transform = 'translateX(4px)', r5.style.height = '30px', [r3.getBoundingClientRect().x, r6.getBoundingClientRect().y].join())");
    assert_eq!((n, out.as_str()), (1, "4,160"));
}

/// A box that a transform moves out of the page makes the page wider: the horizontal bar comes, the window is less high, and the page is laid out for it.
#[test]
fn a_transform_that_brings_a_bar_lays_the_page_out() {
    let mut p = list("#r299 { height: 20px } .low { position: absolute; bottom: 0; height: 5px }");
    js(&mut p, "(function () { var d = document.createElement('div'); d.id = 'low'; d.className = 'low'; document.body.appendChild(d) })()");
    let read = "[document.documentElement.scrollWidth, document.documentElement.clientHeight, low.getBoundingClientRect().y].join()";
    let before = js(&mut p, read);
    js(&mut p, "r3.style.transform = 'translateX(900px)'");
    let wide = js(&mut p, read);
    fresh(&mut p);
    assert_eq!((wide.clone(), wide != before), (js(&mut p, read), true), "{before}");
    js(&mut p, "r3.style.transform = ''");
    assert_eq!(js(&mut p, read), before);
}

#[test]
fn an_animation_of_a_transform_makes_no_layout_in_its_frames() {
    let mut p = list("@keyframes go { to { transform: translateX(100px) } } .go { animation: go 1s linear infinite }");
    js(&mut p, "(window.seen = 0, new ResizeObserver(function () { seen++ }).observe(r5), new IntersectionObserver(function () {}).observe(r5), r3.className = 'r go')");
    let _ = p.browser().unwrap().advance_time(100.0, 100);
    js(&mut p, "r3.getBoundingClientRect().x");
    let before = layouts(&mut p);
    let mut last = String::new();
    for _ in 0..5 {
        let _ = p.browser().unwrap().advance_time(50.0, 100);
        let x = js(&mut p, "r3.getBoundingClientRect().x");
        assert_ne!(x, last);
        last = x;
    }
    assert_eq!((layouts(&mut p) - before, js(&mut p, "seen").as_str()), (0, "1"));
}

const EDIT: &str = r#"
var TV = ['translateX(12px)', 'translate(50%, -3px)', 'translate(.4px, .7px)', 'rotate(30deg)', 'rotateY(180deg)', 'scale(1.5)', 'scale(0)', 'translate(900px)', 'translateX(calc(10% + 3px))', 'matrix(1, 0, 0, 1, 5, 6)', 'none', ''];
var TP = [['translate', '7px 2px'], ['rotate', '40deg'], ['scale', '.5'], ['perspective', '60px'], ['transform-origin', '0 0'], ['transform-style', 'preserve-3d'], ['backface-visibility', 'hidden'], ['perspective-origin', '10px 0'],
  ['offset-path', 'path("M 0 0 L 50 20")'], ['offset-distance', '40%'], ['transform-box', 'content-box']];
var ID = TG.concat(['f3', 'g3', 'td2', 's2', 'r1', 'tl1', 'l3', 'cq2', 'h1']);
function M(i, k) {
  var e = $(ID[i % ID.length]);
  if (k % 3) e.style.transform = TV[k % TV.length]; else { var t = TP[k % TP.length]; if (k % 4 == 0) e.style.removeProperty(t[0]); else e.style.setProperty(t[0], t[1]); }
}
"#;

/// Random transforms, with another edit now and then. The page that keeps its layout, and the one that makes all again, give the same reads
/// and the same frames.
#[test]
fn random_transforms_give_what_a_new_layout_gives() {
    let still = ".an { animation: none } .tr { transition: none } #f2:hover { flex: 1 } #b1:hover { padding-top: 0 } #bt1:active { padding: 0 }";
    let mut moves = 0;
    for seed in 1..=4 {
        let css = if seed == 4 { format!("{still}{FIRST_LINE}") } else { still.to_string() };
        let (mut kept, mut twin) = (lib_page(&css), lib_page(&css));
        for p in [&mut kept, &mut twin] {
            p.browser().unwrap().run_script(EDIT).expect("edit");
        }
        snap(&mut kept);
        let mut next = rng(seed);
        for n in 0..70 {
            let (i, k) = (next(1000), next(1000));
            // The kinds that change styles, classes, attributes and texts.
            let other = (next(6) == 0).then(|| (next(9), next(1000), next(1000)));
            let before = layouts(&mut kept);
            for p in [&mut kept, &mut twin] {
                js(p, &format!("M({i}, {k})"));
                if let Some((op, i, k)) = other {
                    edit(p, op, i, k);
                }
                p.touched();
            }
            let what = format!("seed {seed} step {n}: M({i}, {k}) then {other:?}");
            if !same(&mut kept, &mut twin, &what) {
                break;
            }
            moves += u64::from(layouts(&mut kept) == before);
            same_frames(&mut kept, &mut twin, &what);
        }
    }
    assert!(moves > 40, "only {moves} steps made no layout");
}

/// A turned box whose place is all out of the window was drawn into a row of the window that it does not reach: a panic.
#[test]
fn a_turned_box_out_of_the_window_paints() {
    let moves = ["translateX(900px)", "translateX(900px) rotate(30deg)", "translateX(-900px) rotate(30deg)", "rotate(30deg) translateX(900px)", "translate(900px) scale(1.5)", "translate(1px, 900px) scale(1.5)", "scale(1.5)", "translateX(.4px)"];
    for outer in moves {
        for inner in moves {
            let mut p = page(&format!("<!doctype html><body style='margin:0'><div style='transform:{outer};width:90px;height:40px'>a<div style='transform:{inner};background:red;height:20px'>b</div></div>"));
            assert!(!p.paint().is_empty(), "{outer} {inner}");
        }
    }
}
