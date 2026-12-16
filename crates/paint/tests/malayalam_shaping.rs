//! Malayalam is shaped with rustybuzz, one cluster at a time: a consonant, the consonants it joins with a virama, and its signs.
//! A conjunct is one glyph, a vowel sign that comes before its consonant is drawn before it, and bold text has its own face.

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_html::tree;
use bare_layout::font::{self, Face};
use bare_layout::shape;
use bare_paint::Painter;
use bare_paint::canvas::Canvas;

/// Glyph ids in data/fonts/NotoSansMalayalam-Regular-subset.ttf: ക (U+0D15) 20, the sign െ (U+0D46) 68, the virama ് (U+0D4D) 74.
const KA: u16 = 20;
const E_SIGN: u16 = 68;
const VIRAMA: u16 = 74;

fn ids(bold: bool, text: &str) -> Vec<u16> {
    shape::shape(bold, text).glyphs.iter().map(|g| g.id).collect()
}

#[test]
fn a_vowel_sign_before_its_consonant_comes_first() {
    assert_eq!(ids(false, "കെ"), [E_SIGN, KA]);
    // ൊ is െ and ാ: the first part goes before the consonant, the second after it.
    let o = ids(false, "കൊ");
    assert_eq!(o.len(), 3, "{o:?}");
    assert_eq!(&o[..2], [E_SIGN, KA]);
}

#[test]
fn a_conjunct_is_one_glyph() {
    let kka = ids(false, "ക്ക");
    assert_eq!(kka.len(), 1, "{kka:?}");
    assert!(![KA, VIRAMA].contains(&kka[0]));
    // A zero-width non-joiner keeps the visible virama: no conjunct.
    assert!(ids(false, "ക്\u{200c}").contains(&VIRAMA));
}

#[test]
fn clusters_end_where_the_next_syllable_starts() {
    let t = "സ്ത്രീ കെട്ടിടം";
    let mut ends = vec![];
    let mut at = 0;
    while at < t.len() {
        let end = shape::cluster_end(t, at);
        ends.push(t[at..end].to_string());
        at = end;
    }
    assert_eq!(ends, ["സ്ത്രീ", " ", "കെ", "ട്ടി", "ടം"]);
}

#[test]
fn a_cluster_has_its_shaped_width_on_its_first_letter() {
    for face in [Face::Sans, Face::SansBold, Face::Mono, Face::Serif] {
        let kka = font::width(face, "ക്ക");
        assert_eq!(kka, shape::shape(face.is_bold(), "ക്ക").width, "{face:?}");
        assert!(kka < 2 * font::width_of(face, 'ക'), "{face:?}: a conjunct is narrower than two letters");
        let w: Vec<_> = font::widths(face, "ക്കാ ല").map(|(_, w)| w).collect();
        assert_eq!(w[1..4], [0, 0, 0], "{face:?}");
        assert_eq!(w.iter().sum::<u32>(), font::width(face, "ക്കാ ല"), "{face:?}");
    }
}

/// The page with `text` in black on white, 40 px.
fn page(text: &str, style: &str) -> Canvas<'static> {
    let html = format!("<style>body {{ margin: 0; background: #fff; color: #000; font: 40px sans-serif; {style} }}</style><p>{text}</p>");
    let mut doc = tree::parse(&html);
    let viewport = (600.0, 200.0);
    let mut rules = RuleSet::new(viewport);
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    for source in bare_css::cascade::sources(&doc, viewport) {
        if let Source::Inline(text) = source {
            rules.add(&mut doc, &text, Origin::Author);
        }
    }
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, viewport);
    let mut canvas = Canvas::new(600, 200);
    Painter::new().paint(&doc, &styles, &layout, &mut canvas);
    canvas
}

fn dark(c: &Canvas) -> Vec<(u32, u32)> {
    (0..200).flat_map(|y| (0..600).map(move |x| (x, y))).filter(|&(x, y)| c.pixel(x, y) & 0xff < 0x80).collect()
}

#[test]
fn paint_draws_the_conjunct_narrower_than_two_letters() {
    let right = |t| dark(&page(t, "")).iter().map(|p| p.0).max().unwrap();
    assert!((right("ക്ക") as f32) < right("കക") as f32 * 0.8, "{} {}", right("ക്ക"), right("കക"));
}

#[test]
fn bold_malayalam_has_more_ink() {
    let regular = dark(&page("മലയാളം", "")).len();
    let bold = dark(&page("മലയാളം", "font-weight: bold")).len();
    assert!(bold as f32 > regular as f32 * 1.15, "{regular} {bold}");
}
