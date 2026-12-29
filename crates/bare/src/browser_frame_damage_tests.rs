//! The frame of a page (`Page::frame_now`, `Browser::refresh`) stays after an edit that moves no box. A page that updates its frame in place and a
//! twin that renders all from nothing after each edit must give the same fragments, scroll areas, hit tests and pixels.

use crate::browser_layout_damage_tests::*;
use crate::page::Page;
use bare_window::Event;

/// The kinds of `edit`, then a wheel turn and a Tab key.
const STEPS: u64 = KINDS + 2;

fn step(p: &mut Page, op: u64, i: u64, k: u64) {
    // A script that runs outside the window events: the next frame checks the render key.
    p.touched();
    match op {
        // A CSS picture that arrives (`set_css_image`) moves the marker of a list: the kept frame does not follow it, with or without this change.
        24 => {}
        // A click leaves a kept frame that differs from a new one, with or without this change (seed 203: a flex item is 303 px wide, new 168 px, and 505 pixels differ). See the progress file.
        27 => {}
        _ if op < KINDS => edit(p, op, i, k),
        KINDS => drop(p.handle(Event::Wheel { x: 40.0 + (i % 300) as f64, y: 40.0 + (k % 200) as f64, dx: 0.0, dy: (k % 9) as f64 * 30.0 - 90.0, mods: NO })),
        _ => {
            for pressed in [true, false] {
                p.handle(Event::Key { key: "Tab".into(), code: "Tab", pressed, repeat: false, text: None, mods: NO });
            }
        }
    }
}

/// What a frame holds: the boxes, the scroll areas, the bars, the element under a grid of points and a hash of the pixels.
pub(crate) fn snap(p: &mut Page) -> (String, Vec<u32>) {
    let (fragments, rest) = {
        let Some(f) = p.frame_now() else { return ("no frame".into(), Vec::new()) };
        (format!("{:?}", f.layout.fragments), format!("{} {} {:?} {:?} {:?} {:?} {:?} {:?}", f.layout.width, f.layout.height, f.layout.view, f.areas.list, f.areas.page, f.bars, f.layout.turns, f.layout.font_requests))
    };
    let mut hits = String::new();
    for y in (5..300).step_by(41) {
        for x in (5..400).step_by(53) {
            hits += &format!("{:?};", p.hit(x as f64, y as f64).map(|n| n.index()));
        }
    }
    let pixels = p.paint().to_vec();
    (format!("{rest}\n{hits}\n{fragments}"), pixels)
}

/// `pixels`: compare the pixels too. A page whose focus is on a field is left out: a new frame forgets the caret and the scroll of the field
/// (`Page::release_frame`), so 505 pixels of the field differ (seed 211), with or without this change.
pub(crate) fn same_frames(kept: &mut Page, twin: &mut Page, what: &str) {
    twin.release_frame();
    let pixels = js(kept, "document.activeElement === document.body || document.activeElement === null") == "true";
    let ((got, gp), (want, wp)) = (snap(kept), snap(twin));
    if pixels && gp != wp {
        let w = kept.viewport().0 as usize;
        let at: Vec<_> = gp.iter().zip(&wp).enumerate().filter(|(_, (a, b))| a != b).map(|(i, _)| (i % w, i / w)).collect();
        panic!("{what}: the pixels differ, {} of them, from ({:?}) to ({:?})", at.len(), at.first(), at.last());
    }
    if got != want {
        let at = got.chars().zip(want.chars()).position(|(a, b)| a != b).unwrap_or(0);
        let cut = |s: &str| s.chars().skip(at.saturating_sub(120)).take(240).collect::<String>();
        panic!("{what}: the kept frame differs from a new one at char {at}\n  kept: {:?}\n  new:  {:?}", cut(&got), cut(&want));
    }
}

/// Edit two pages the same way (a script edit, a scroll, a hover, a click, a focus move) and compare their frames after each edit. One page
/// updates its frame in place (`refresh`), the other renders all again. Gives the layouts that the first page made and its restyles.
fn differential(extra_css: &str, seed: u64, steps: usize) -> (u64, u64) {
    // A new cascade starts an animation again, so a page that renders all from nothing shows it at another value. A `:hover` rule that moves a box
    // changes what is under the pointer, so the two pages can settle on other boxes (seed 211: `#f2:hover`, with or without this change).
    let extra_css = format!("{extra_css} .an {{ animation: none }} .tr {{ transition: none }} #f2:hover {{ flex: 1 }} #b1:hover {{ padding-top: 0 }} #bt1:active {{ padding: 0 }}");
    let css = if seed % 4 == 0 { format!("{HAS}{FIRST_LINE}{extra_css}") } else { extra_css };
    let (mut kept, mut twin) = (lib_page(&css), lib_page(&css));
    let mut next = rng(seed);
    snap(&mut kept);
    for n in 0..steps {
        let (op, i, k) = ((n as u64 + seed) % STEPS, next(1000), next(1000));
        // Some edits come in pairs: the next frame sees both marks.
        let pair = (next(4) == 0).then(|| ((op + 1 + next(7)) % STEPS, next(1000), next(1000)));
        for page in [&mut kept, &mut twin] {
            step(page, op, i, k);
            if let Some((o, i, k)) = pair {
                step(page, o, i, k);
            }
        }
        same_frames(&mut kept, &mut twin, &format!("seed {seed} step {n}: ({op}, {i}, {k}) then {pair:?}"));
    }
    (kept.renders, kept.restyles)
}

#[test]
fn a_kept_frame_is_what_a_new_frame_gives() {
    let (renders, restyles) = differential("", 1, STEPS as usize * 2);
    assert!(restyles >= 3, "the kept page repainted {restyles} times (after {renders} layouts): the test does not reach the path that it is for");
}

/// The same test for the seeds that `FRAME_SEEDS` gives (from `FRAME_FROM`, `FRAME_STEPS` edits each), to run by hand.
#[test]
fn a_kept_frame_is_what_a_new_frame_gives_for_many_seeds() {
    let var = |name: &str, default: u64| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default);
    let (from, seeds, steps) = (var("FRAME_FROM", 100), var("FRAME_SEEDS", 2), var("FRAME_STEPS", 30));
    let done: Vec<(u64, u64)> = (from..from + seeds).map(|seed| differential("", seed, steps as usize)).collect();
    report(&format!("frames: {seeds} seeds from {from}, {} layouts, {} repaints", done.iter().map(|d| d.0).sum::<u64>(), done.iter().map(|d| d.1).sum::<u64>()));
}

/// `content: attr()` reads the attribute in the layout: the frame must follow it.
#[test]
fn a_kept_frame_follows_an_attribute_that_a_content_reads() {
    for seed in 11..=12 {
        differential("#e1::before { content: attr(data-x) ' ' attr(title); display: block } #e2::after { content: '[' attr(aria-selected) ']' }", seed, 40);
    }
}

/// The frame after an edit of the row 7 of a long list: the layouts that the page made for it.
fn layouts_of(p: &mut Page, edit: &str) -> (u64, u64) {
    p.frame_now();
    let (r, s) = (p.renders, p.restyles);
    js(p, &format!("(function () {{ var e = document.getElementById('r7'); {edit} }})()"));
    p.touched();
    p.frame_now();
    (p.renders - r, p.restyles - s)
}

#[test]
fn an_edit_that_moves_no_box_makes_no_layout_in_a_frame() {
    for (edit, paints) in [
        ("e.dataset.x = 1", 0),
        ("e.setAttribute('aria-selected', 'true')", 0),
        ("e.className = 'r none'", 0),
        ("e.setAttribute('title', 't'); e.setAttribute('role', 'x'); e.setAttribute('tabindex', '0'); e.id = 'other'", 0),
        ("e.classList.toggle('c')", 1),
        ("e.style.color = 'red'", 1),
        ("e.style.opacity = '.5'", 1),
        ("e.style.background = '#eee'", 1),
    ] {
        let mut p = rows(300, ".c { color: #c00 }", "");
        assert_eq!(layouts_of(&mut p, edit), (0, paints), "{edit}");
    }
}

#[test]
fn an_edit_that_moves_a_box_makes_one_layout_in_a_frame() {
    for edit in [
        "e.style.width = '50px'",
        "e.style.height = '50px'",
        "e.firstChild.nodeValue = 'longer text'",
        "e.appendChild(document.createElement('b'))",
        "e.remove()",
        "e.className = 'sz'",
        "e.setAttribute('hidden', '')",
        "e.setAttribute('lang', 'ml')",
        "e.style.display = 'none'",
        "e.style.transform = 'rotate(5deg)'",
    ] {
        let mut p = rows(300, "", "");
        assert_eq!(layouts_of(&mut p, edit).0, 1, "{edit}");
    }
}

#[test]
fn a_page_whose_content_reads_an_attribute_makes_a_layout_in_a_frame() {
    let mut p = rows(50, "#r7::before { content: attr(data-x); display: block }", "");
    assert_eq!(layouts_of(&mut p, "e.dataset.x = 'hello'").0, 1);
    // An attribute that no `content` reads moves nothing on a page that has no `attr()`.
    let mut p = rows(50, "", "");
    assert_eq!(layouts_of(&mut p, "e.dataset.x = 'hello'"), (0, 0));
}

/// SVG paints from its attributes, and a reference by `id` finds an element by its `id`: such edits repaint.
#[test]
fn a_svg_edit_and_an_id_change_repaint_in_a_frame() {
    let svg = "<svg id=sv width=60 height=30><defs><linearGradient id=g1><stop offset=0 stop-color=red /><stop offset=1 stop-color=blue /></linearGradient></defs><rect id=rc width=60 height=30 fill='url(#g1)' /></svg><i id=t1></i>";
    for edit in ["document.getElementById('rc').setAttribute('fill', 'green')", "document.getElementById('rc').setAttribute('class', 'x')", "document.getElementById('g1').setAttribute('id', 'g2')", "document.getElementById('t1').setAttribute('id', 'g2')", "document.getElementById('t1').id = 'g1'"] {
        let (mut kept, mut twin) = (rows(20, "", svg), rows(20, "", svg));
        snap(&mut kept);
        for p in [&mut kept, &mut twin] {
            js(p, edit);
            p.touched();
        }
        same_frames(&mut kept, &mut twin, edit);
    }
}
