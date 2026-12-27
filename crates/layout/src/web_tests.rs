//! Web fonts in layout: the width of text, the metrics of the line, the fall back to the next face, and the requests for faces that are not
//! loaded. The fonts are the subsets in `tests/fonts`.

use crate::face_tables::FaceTables;
use crate::font::{self, Face, Metrics};
use crate::{block::tests::run_in, web};
use bare_css::cascade::{Origin, RuleSet};
use bare_css::font_set::{FontSet, State};
use bare_html::tree;
use std::rc::Rc;
use std::sync::Arc;

const LATO: &[u8] = include_bytes!("../tests/fonts/Lato-Regular-subset.ttf");
const INTER: &[u8] = include_bytes!("../tests/fonts/Inter-var-subset.ttf");

/// The face set of the rules in `css`, with the files `loaded` (face number, bytes) in the state `Loaded`.
fn set_of(css: &str, loaded: &[(u16, &[u8])]) -> FontSet {
    let mut doc = tree::parse("<p>");
    let mut rules = RuleSet::new((800.0, 600.0));
    rules.add(&mut doc, css, Origin::Author);
    let mut set = FontSet::new(rules.font_faces());
    for &(i, bytes) in loaded {
        set.set_state(i, State::Loaded(Arc::from(bytes)));
    }
    set
}

/// A guard: the registry is installed for the test and taken away at the end.
struct Installed;
impl Installed {
    fn new(set: FontSet) -> (Installed, Rc<web::Registry>) {
        let r = Rc::new(web::Registry::new());
        r.set_faces(Rc::new(set), true);
        web::install(Some(r.clone()));
        (Installed, r)
    }
}
impl Drop for Installed {
    fn drop(&mut self) {
        web::install(None);
    }
}

const FACE: &str = "@font-face { font-family: Lato; src: url(l.ttf) }";

/// The width of `text` in a `span` at 16 px with the style `style`, in the page that has the sheet `css`.
fn span_width(css: &str, style: &str, text: &str) -> f32 {
    let html = format!("<span id=x style='display:inline-block;font-size:16px;{style}'>{text}</span>");
    let (doc, layout) = run_in(&html, css, "");
    let node = crate::block::tests::find(&doc, "x");
    layout.fragments.iter().find(|f| f.node == node).expect("a fragment").rect.w
}

fn lato(text: &str) -> f32 {
    let t = FaceTables::new(Arc::from(LATO), &[]).expect("a font");
    t.unit_width(text, 0..text.len()) as f32 * 16.0 / (1000 * font::FINE) as f32
}

#[test]
fn a_loaded_face_measures_the_text() {
    let (_g, _r) = Installed::new(set_of(FACE, &[(0, LATO)]));
    let w = span_width(FACE, "font-family: Lato, sans-serif", "Wil");
    assert!((w - lato("Wil")).abs() < 0.02, "{w} against {}", lato("Wil"));
    let noto = (930 + 258 + 258) as f32 * 16.0 / 1000.0;
    assert!((w - noto).abs() > 0.2, "not the width of Noto Sans: {w}");
}

#[test]
fn a_face_that_is_not_loaded_measures_with_the_fallback_and_is_asked_for() {
    let (_g, _r) = Installed::new(set_of(FACE, &[]));
    let (_, layout) = run_in("<span style='font-family: Lato, sans-serif'>Wil</span>", FACE, "");
    assert_eq!(layout.font_requests, vec![0]);
    let w = span_width(FACE, "font-family: Lato, sans-serif", "Wil");
    assert!((w - (930 + 258 + 258) as f32 * 16.0 / 1000.0).abs() < 0.02, "{w}");
}

#[test]
fn a_page_with_no_family_of_the_set_uses_the_built_in_face() {
    let (_g, _r) = Installed::new(set_of(FACE, &[(0, LATO)]));
    let w = span_width(FACE, "font-family: Verdana, sans-serif", "Wil");
    assert!((w - (930 + 258 + 258) as f32 * 16.0 / 1000.0).abs() < 0.02, "{w}");
    let (_, layout) = run_in("<span style='font-family: Verdana'>Wil</span>", FACE, "");
    assert!(layout.font_requests.is_empty());
}

#[test]
fn a_letter_that_the_face_lacks_goes_to_the_next_face() {
    let (_g, _r) = Installed::new(set_of(FACE, &[(0, LATO)]));
    let both = span_width(FACE, "font-family: Lato, sans-serif", "Wi\u{4e2d}l");
    // The Chinese letter is 1 em in the built-in face. The run is cut there, so "Wi" and "l" are two runs.
    let want = lato("Wi") + 16.0 + lato("l");
    assert!((both - want).abs() < 0.02, "{both} against {want}");
}

#[test]
fn unicode_range_sends_the_letters_outside_it_to_the_fallback() {
    let css = "@font-face { font-family: Lato; src: url(l.ttf); unicode-range: U+41-5A }";
    let (_g, _r) = Installed::new(set_of(css, &[(0, LATO)]));
    let w = span_width(css, "font-family: Lato, sans-serif", "Wil");
    let want = lato("W") + (258 + 258) as f32 * 16.0 / 1000.0;
    assert!((w - want).abs() < 0.02, "{w} against {want}");
}

#[test]
fn size_adjust_scales_the_advances() {
    let css = "@font-face { font-family: Lato; src: url(l.ttf); size-adjust: 50% }";
    let (_g, _r) = Installed::new(set_of(css, &[(0, LATO)]));
    let w = span_width(css, "font-family: Lato", "Wil");
    assert!((w - lato("Wil") / 2.0).abs() < 0.02, "{w}");
}

#[test]
fn the_line_numbers_come_from_the_face() {
    let (_g, _r) = Installed::new(set_of(FACE, &[(0, LATO)]));
    let t = ttf_parser::Face::parse(LATO, 0).unwrap();
    let upem = f32::from(t.units_per_em());
    let (a, d, g) = (f32::from(t.ascender()) / upem, f32::from(-t.descender()) / upem, f32::from(t.line_gap()) / upem);
    let (_, layout) = run_in("<p id=x style='font-family: Lato; font-size: 20px; margin: 0'>a</p>", FACE, "");
    let m = Metrics::new(20.0, Face::web(0));
    assert_eq!(m.normal_line_height(), font::round(20.0 * a) + font::round(20.0 * d) + font::round(20.0 * g));
    assert_ne!(m.ascent, font::round(20.0 * 1.069), "not the numbers of Noto Sans");
    let _ = layout;
}

#[test]
fn the_letters_add_up_to_the_word() {
    let (_g, _r) = Installed::new(set_of(FACE, &[(0, LATO)]));
    let face = Face::web(0);
    // A chain exists only after a style asked for it: make it with a layout.
    let _ = span_width(FACE, "font-family: Lato", "x");
    for text in ["Wil", "AVATAR", "fi\u{fb01}ne office", "caf\u{e9}"] {
        let sum: u32 = font::widths(face, text).map(|(_, w)| w).sum();
        assert_eq!(sum, font::width(face, text), "{text}");
    }
    let fi: Vec<u32> = font::widths(face, "fi").map(|(_, w)| w).collect();
    assert_eq!(fi[1], 0, "the ligature gives its width to the first letter: {fi:?}");
}

#[test]
fn letter_spacing_turns_the_ligatures_off() {
    let (_g, _r) = Installed::new(set_of(FACE, &[(0, LATO)]));
    let plain = span_width(FACE, "font-family: Lato", "fifl");
    let spaced = span_width(FACE, "font-family: Lato; letter-spacing: 1px", "fifl");
    assert!((spaced - plain - 4.0).abs() > 0.05, "Lato joins fi: plain {plain}, spaced {spaced}");
}

#[test]
fn a_variable_face_is_measured_at_the_weight_of_the_style() {
    let css = "@font-face { font-family: Inter; src: url(i.ttf); font-weight: 100 900 }";
    let (_g, _r) = Installed::new(set_of(css, &[(0, INTER)]));
    let at = |w: u32| span_width(css, &format!("font-family: Inter; font-weight: {w}"), "Hamburgefonstiv");
    let t = |coords: &[([u8; 4], f32)]| {
        let t = FaceTables::new(Arc::from(INTER), coords).unwrap();
        t.unit_width("Hamburgefonstiv", 0.."Hamburgefonstiv".len()) as f32 * 16.0 / (1000 * font::FINE) as f32
    };
    // The font has an `opsz` axis (14 to 32, 14 at the default): the size of 16 px is the value of the axis.
    let opsz = (*b"opsz", 16.0);
    assert!((at(400) - t(&[opsz])).abs() < 0.02, "{} {}", at(400), t(&[opsz]));
    assert!((at(700) - t(&[(*b"wght", 700.0), opsz])).abs() < 0.02, "{} {}", at(700), t(&[(*b"wght", 700.0), opsz]));
    assert!((at(400) - t(&[])).abs() > 0.5, "the default instance has a different width");
    assert!(at(700) > at(400) + 0.5);
}


#[test]
fn the_space_of_a_built_in_face_is_in_its_table() {
    for face in [Face::Sans, Face::SansBold, Face::Mono, Face::MonoBold, Face::Serif, Face::SerifBold, Face::Upright] {
        assert_eq!(face.space(), face.ascii_built()[b' ' as usize] as font::Units, "{face:?}");
    }
}

#[test]
fn a_style_takes_the_new_chain_when_a_face_loads() {
    let css = format!("{FACE} @font-face {{ font-family: Inter; src: url(i.ttf) }} p {{ font-family: Lato, sans-serif }} b {{ font-family: Inter, Lato, sans-serif }}");
    let (_g, r) = Installed::new(set_of(&css, &[(0, LATO)]));
    let mut doc = tree::parse("<p id=p>a</p><b id=b>b</b>");
    let mut rules = RuleSet::new((800.0, 600.0));
    rules.add(&mut doc, &css, Origin::Author);
    let styles = rules.compute(&doc);
    let style = |name: &str| styles.style(crate::block::tests::find(&doc, name)).expect("a style");
    let instance = |name: &str| Face::of(style(name)).chain().map(|c| web::run_list(c, "i"));
    let first = instance("p");
    instance("b");
    r.edit(|s| s.set_state(1, State::Loaded(Arc::from(INTER))));
    // The other style asks first now, so the numbers of the chains turn round.
    assert_ne!(instance("b"), first, "Inter draws it");
    assert_eq!(instance("p"), first, "Lato still does");
}
