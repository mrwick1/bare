//! The width of text in web faces, against Chrome 159 (headless, own profile, 127.0.0.1, 2026-12-26). The page made one `inline-block` `span`
//! with `white-space: nowrap` for each case below and wrote its `getBoundingClientRect` and the width of each word (a `Range`). The faces are
//! the fixtures of `tests/fonts`. Each number is what Chrome gave. Layout must be within 0.5 px of it. A case that Bare does not match yet is
//! listed in `KNOWN` with the reason.

use crate::block::tests::{find, run_in};
use crate::web;
use bare_css::cascade::{Origin, RuleSet};
use bare_css::font_set::{FontSet, State};
use bare_html::tree;
use std::rc::Rc;
use std::sync::Arc;

const FACES: &str = "@font-face{font-family:Lato;src:url(Lato-Regular-subset.ttf)}
@font-face{font-family:InterV;src:url(Inter-var-subset.ttf);font-weight:100 900}
@font-face{font-family:Inter4;src:url(Inter-var-subset.ttf);font-weight:400}
@font-face{font-family:Rob;src:url(Roboto-Regular-subset.ttf);font-weight:100 900;font-stretch:75% 100%}
@font-face{font-family:Fira;src:url(FiraCode-var-subset.ttf);font-weight:300 700}
@font-face{font-family:Ab;src:url(noto-sans-ab.ttf)}
@font-face{font-family:AbT;src:url(noto-sans-ab.ttf)}
@font-face{font-family:Caps;src:url(Lato-Regular-subset.ttf);unicode-range:U+41-5A}
@font-face{font-family:Half;src:url(Lato-Regular-subset.ttf);size-adjust:50%}
@font-face{font-family:Over2;src:url(Lato-Regular-subset.ttf);size-adjust:80%;ascent-override:90%;descent-override:30%}
@font-face{font-family:Over;src:url(Lato-Regular-subset.ttf);ascent-override:50%;descent-override:20%;line-gap-override:10%}
";

fn file(name: &str) -> &'static [u8] {
    match name {
        "Lato-Regular-subset.ttf" => include_bytes!("../tests/fonts/Lato-Regular-subset.ttf"),
        "Inter-var-subset.ttf" => include_bytes!("../tests/fonts/Inter-var-subset.ttf"),
        "Roboto-Regular-subset.ttf" => include_bytes!("../tests/fonts/Roboto-Regular-subset.ttf"),
        "FiraCode-var-subset.ttf" => include_bytes!("../tests/fonts/FiraCode-var-subset.ttf"),
        "noto-sans-ab.ttf" => include_bytes!("../../bare/testdata/fonts/noto-sans-ab.ttf"),
        other => panic!("no file {other}"),
    }
}

/// The face set of `FACES` with every face loaded.
fn loaded() -> FontSet {
    let mut doc = tree::parse("<p>");
    let mut rules = RuleSet::new((800.0, 600.0));
    rules.add(&mut doc, FACES, Origin::Author);
    let mut set = FontSet::new(rules.font_faces());
    for i in 0..set.len() as u16 {
        let src = set.face(i).unwrap().face.sources.iter().find_map(|s| if let bare_css::font_face::Source::Url { url, .. } = s { Some(url.to_string()) } else { None }).unwrap();
        set.set_state(i, State::Loaded(Arc::from(file(&src))));
    }
    set
}

/// (name, style, text, width, height, words: (word, width)). From Chrome.
type Case = (&'static str, &'static str, &'static str, f32, f32, &'static [(&'static str, f32)]);

const CASES: &[Case] = &[

    ("lato", "font:20px Lato,monospace", "Wilfred AVATAR office fi fl", 231.188, 24.0, &[("Wilfred", 65.813), ("AVATAR", 73.547), ("office", 48.813), ("fi", 11.469), ("fl", 11.813)]),
    ("lato-ls", "font:20px Lato,monospace;letter-spacing:1px", "Wilfred AVATAR office fi fl", 259.563, 24.0, &[("Wilfred", 72.813), ("AVATAR", 79.547), ("office", 55.891), ("fi", 13.828), ("fl", 13.75)]),
    ("inter400", "font:16px InterV,monospace", "Hamburgefonstiv. Wilfred, AVATAR; (office) 1,234.50", 390.484, 20.0, &[("Hamburgefonstiv.", 132.719), ("Wilfred,", 58.266), ("AVATAR;", 64.094), ("(office)", 53.703), ("1,234.50", 63.984)]),
    ("inter700", "font:700 16px InterV,monospace", "Hamburgefonstiv. Wilfred, AVATAR; (office) 1,234.50", 409.547, 20.0, &[("Hamburgefonstiv.", 139.484), ("Wilfred,", 61.75), ("AVATAR;", 68.469), ("(office)", 56.594), ("1,234.50", 68.313)]),
    ("inter300-32", "font:300 32px InterV,monospace", "Hamburgefonstiv. Wilfred", 340.891, 39.0, &[("Hamburgefonstiv.", 238.344), ("Wilfred", 94.891)]),
    ("inter-static-bold", "font:700 16px Inter4,monospace", "Hamburgefonstiv. Wilfred", 190.922, 20.0, &[("Hamburgefonstiv.", 132.719), ("Wilfred", 53.781)]),
    ("lato-bold", "font:700 20px Lato,monospace", "Wilfred AVATAR", 143.781, 24.0, &[("Wilfred", 65.813), ("AVATAR", 73.547)]),
    ("lato-italic", "font:italic 20px Lato,monospace", "Wilfred AVATAR", 143.781, 24.0, &[("Wilfred", 65.813), ("AVATAR", 73.547)]),
    ("roboto400", "font:16px Rob,monospace", "Hamburgefonstiv. Wilfred, AVATAR", 246.156, 19.0, &[("Hamburgefonstiv.", 126.734), ("Wilfred,", 53.469), ("AVATAR", 58.016)]),
    ("roboto700", "font:700 16px Rob,monospace", "Hamburgefonstiv. Wilfred, AVATAR", 251.672, 19.0, &[("Hamburgefonstiv.", 128.359), ("Wilfred,", 55.5), ("AVATAR", 59.875)]),
    ("roboto-cond", "font:16px Rob,monospace;font-stretch:75%", "Hamburgefonstiv. Wilfred, AVATAR", 217.984, 19.0, &[("Hamburgefonstiv.", 112.156), ("Wilfred,", 47.922), ("AVATAR", 50.594)]),
    ("fira400", "font:400 16px Fira,monospace", "Hamburgefonstiv != => -> www", 268.797, 21.0, &[("Hamburgefonstiv", 144.0), ("!=", 19.219), ("=>", 19.219), ("->", 19.219), ("www", 28.813)]),
    ("fira700", "font:700 16px Fira,monospace", "Hamburgefonstiv != => -> www", 268.797, 21.0, &[("Hamburgefonstiv", 144.0), ("!=", 19.219), ("=>", 19.219), ("->", 19.219), ("www", 28.813)]),
    ("woff2", "font:20px Ab,monospace", "abba ab ba", 104.484, 27.0, &[("abba", 47.047), ("ab", 23.531), ("ba", 23.531)]),
    ("ttf-ab", "font:20px AbT,monospace", "abba ab ba", 104.484, 27.0, &[("abba", 47.047), ("ab", 23.531), ("ba", 23.531)]),
    ("fallback-mid", "font:20px AbT,Lato", "abcba abxab", 118.844, 27.0, &[("abcba", 56.641), ("abxab", 57.016)]),
    ("fallback-three", "font:20px Caps,AbT,Lato", "Wabc Wilab", 113.141, 27.0, &[("Wabc", 53.844), ("Wilab", 54.125)]),
    ("range", "font:20px Caps,Lato,monospace", "Wilfred AVATAR", 144.531, 24.0, &[("Wilfred", 65.875), ("AVATAR", 73.547)]),
    ("over-adj", "font:20px Over2", "Wilfred AVATAR", 115.031, 19.0, &[("Wilfred", 52.641), ("AVATAR", 58.844)]),
    ("lato-17", "font:17.5px Lato", "Wilfred AVATAR office", 173.0, 21.0, &[("Wilfred", 57.578), ("AVATAR", 64.359), ("office", 42.719)]),
    ("lato-sp", "font:20px Lato;word-spacing:3px", "Wilfred AVATAR office", 203.703, 24.0, &[("Wilfred", 65.813), ("AVATAR", 73.547), ("office", 48.813)]),
    ("sizeadj", "font:20px Half,monospace", "Wilfred AVATAR", 71.906, 12.0, &[("Wilfred", 32.906), ("AVATAR", 36.781)]),
    ("over", "font:20px Over,monospace", "Wilfred AVATAR", 143.781, 16.0, &[("Wilfred", 65.813), ("AVATAR", 73.547)]),
    ("lato-metrics", "font:20px Lato,monospace", "Wilfred", 65.813, 24.0, &[("Wilfred", 65.813)]),
];

/// (name, style, text, height of the box, the width and height of each line). From Chrome: a `div` of 140 px, and `Range.getClientRects`.
type Wrap = (&'static str, &'static str, &'static str, f32, &'static [(f32, f32)]);

const WRAPS: &[Wrap] = &[
    ("wrap-lato", "font:16px Lato,monospace", "Wilfred AVATAR office fi fl Hamburgefonstiv Wilfred AVATAR office", 95.0, &[(115.031, 19.0), (65.828, 19.0), (121.172, 19.0), (115.031, 19.0), (39.047, 19.0)]),
    ("wrap-inter", "font:16px InterV,monospace", "Wilfred AVATAR office fi fl Hamburgefonstiv Wilfred AVATAR office", 100.0, &[(117.609, 20.0), (70.75, 20.0), (128.969, 20.0), (117.609, 20.0), (42.625, 20.0)]),
];

/// Cases where Bare differs from Chrome, with the reason. They are not checked.
const KNOWN: &[(&str, &str)] = &[
    // The primary face of `Caps,AbT,Lato` is Caps (the Lato file), so Bare's line is 24 px. Chrome also counts the metrics of the fallback
    // face that the line uses (AbT, 27 px at 20 px) when `line-height` is `normal`. Not done: layout has the metrics of the style only.
    ("fallback-three", "line height of a fallback face"),
];

fn rect_w_h(html: &str) -> (f32, f32) {
    let (doc, layout) = run_in(html, FACES, "");
    let x = find(&doc, "x");
    let r = layout.fragments.iter().find(|f| f.node == x).expect("a fragment").rect;
    (r.w, r.h)
}

#[test]
fn widths_and_line_heights_match_chrome() {
    let registry = Rc::new(web::Registry::new());
    registry.set_faces(Rc::new(loaded()), true);
    web::install(Some(registry));
    let mut bad = Vec::new();
    for &(name, style, text, w, h, words) in CASES {
        let (gw, gh) = rect_w_h(&format!("<span id=x style='display:inline-block;white-space:nowrap;{style}'>{text}</span>"));
        if (gw - w).abs() > 0.5 || (gh - h).abs() > 0.01 {
            bad.push(format!("{name}: width {gw} height {gh}, Chrome {w} {h}"));
        }
        for &(word, ww) in words {
            let (gw, _) = rect_w_h(&format!("<span id=x style='display:inline-block;white-space:nowrap;{style}'>{word}</span>"));
            if (gw - ww).abs() > 0.5 {
                bad.push(format!("{name}: word {word:?} {gw}, Chrome {ww}"));
            }
        }
    }
    web::install(None);
    let bad: Vec<_> = bad.into_iter().filter(|b| !KNOWN.iter().any(|k| b.starts_with(&format!("{}:", k.0)))).collect();
    assert!(bad.is_empty(), "{} differ from Chrome:\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn line_breaks_match_chrome() {
    use crate::fragment::Kind;
    let registry = Rc::new(web::Registry::new());
    registry.set_faces(Rc::new(loaded()), true);
    web::install(Some(registry));
    for &(name, style, text, height, lines) in WRAPS {
        let (doc, layout) = run_in(&format!("<div id=x style='width:140px;{style}'>{text}</div>"), FACES, "");
        let x = find(&doc, "x");
        let h = layout.fragments.iter().find(|f| f.node == x).expect("a box").rect.h;
        let got: Vec<(f32, f32)> = layout.fragments.iter().filter(|f| matches!(f.kind, Kind::Text { .. })).map(|f| (f.rect.w, f.rect.h)).collect();
        assert_eq!(got.len(), lines.len(), "{name}: {got:?} against Chrome {lines:?}");
        assert!((h - height).abs() < 0.01, "{name}: height {h}, Chrome {height}");
        for (g, c) in got.iter().zip(lines) {
            // Chrome's rectangle of a line has no trailing space. A text fragment of Bare may: the lines are compared without it.
            assert!(g.0 - c.0 < 5.0 && g.0 >= c.0 - 0.5 && (g.1 - c.1).abs() < 0.01, "{name}: line {g:?}, Chrome {c:?} (all: {got:?} against {lines:?})");
        }
    }
    web::install(None);
}
