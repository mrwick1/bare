//! Malayalam text (U+0D00 to U+0D7F) is drawn with the built-in Noto Sans Malayalam faces, and layout gives each letter the advance of its face.

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_html::tree;
use bare_layout::font::{self, Face};
use bare_paint::Painter;
use bare_paint::canvas::Canvas;

/// The dark pixels of a page that shows `text` in black on white, in the given font family.
fn ink(text: &str, family: &str) -> usize {
    let html = format!("<style>body {{ margin: 0; background: #fff; color: #000; font: 40px {family} }}</style><p>{text}</p>");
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
    (0..200).flat_map(|y| (0..600).map(move |x| (x, y))).filter(|&(x, y)| canvas.pixel(x, y) & 0xff < 0x80).count()
}

#[test]
fn malayalam_letters_are_drawn() {
    for family in ["sans-serif", "monospace", "serif", "'Noto Sans Malayalam', system-ui"] {
        assert!(ink("മലയാളം", family) > 200, "{family}");
        let bold = format!("{family}; font-weight: bold");
        assert!(ink("ഭാഷ", &bold) > 200, "{bold}");
    }
}

#[test]
fn malayalam_letters_have_the_advance_of_the_font() {
    // From `hmtx` of data/fonts/NotoSansMalayalam-Regular-subset.ttf: മ 723, ല 859, the sign ാ 504, the virama ് 0.
    for face in [Face::Sans, Face::Mono, Face::Serif] {
        assert_eq!(font::width_of(face, 'മ'), 723, "{face:?}");
        assert_eq!(font::width_of(face, 'ല'), 859, "{face:?}");
        assert_eq!(font::width_of(face, '\u{d3e}'), 504, "{face:?}");
        assert_eq!(font::width_of(face, '\u{d4d}'), 0, "{face:?}");
    }
    // Bold text uses Noto Sans Malayalam Bold, which is wider.
    assert_eq!(font::width_of(Face::SansBold, 'മ'), 813);
}
