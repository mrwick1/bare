//! One copy of a `background-image` that fills its box: the colors are the ones of Chrome 159, byte by byte.

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_html::tree;
use bare_paint::Painter;
use bare_paint::canvas::Canvas;

/// The picture is 16 by 12, with the gray `(x * 37 + y * 101) % 256`.
fn render(boxes: &str) -> Canvas<'static> {
    let mut doc = tree::parse(&format!("<style>body {{ margin: 0 }} div {{ position: absolute; left: 0; background: url(one.png) }}</style>{boxes}"));
    let gray = |i: u32| ((i % 16) * 37 + (i / 16) * 101) % 256;
    let px: Vec<u32> = (0..16 * 12).map(|i| 0xff00_0000 | gray(i) * 0x01_0101).collect();
    let viewport = (100.0, 100.0);
    let mut rules = RuleSet::new(viewport);
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    for source in bare_css::cascade::sources(&doc, viewport) {
        if let Source::Inline(text) = source {
            rules.add(&mut doc, &text, Origin::Author);
        }
    }
    for id in 0..64 {
        doc.set_css_image(id, (16, 12, px.clone().into()));
    }
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, viewport);
    let mut canvas = Canvas::new(100, 100);
    Painter::new().paint(&doc, &styles, &layout, &mut canvas);
    canvas
}

fn row(c: &Canvas, y: u32, w: u32) -> String {
    (0..w).map(|x| format!("{:02x}", c.pixel(x, y) & 255)).collect()
}

#[test]
fn cover_takes_the_exact_part_of_the_picture() {
    let c = render("<div style='top: 0.34px; width: 40px; height: 10.59px; background-size: cover; background-position: 50% 50%'></div>");
    for (y, want) in [
        (0, "676a7a8896a6ab7c5450606e7e8c7e5d485866748492a2b09a6b4c5c6a78888f6e52526270808e92"),
        (5, "b5ae7f57536371818f9dadb49377778795a5b39d6e4f5f6d7b8b99a9b7a9887383919fafb4855d50"),
        (10, "888b9ba98f5935455361717f8f9d937969798795a5a973453f4f5d6d7b8999a18771738391a1afb3"),
    ] {
        assert_eq!(row(&c, y, 40), want, "row {y}");
    }
}

#[test]
fn a_smaller_picture_gives_its_part_too() {
    let c = render("<div style='top: 60.25px; width: 10px; height: 7px; background-size: cover; background-position: 0 0'></div>");
    for (y, want) in [(60, "225e9a944c4a86a2b038"), (63, "bc4480aae6306ca0d269"), (66, "b64a76a0dc36728ec86a")] {
        assert_eq!(row(&c, y, 10), want, "row {y}");
    }
}

#[test]
fn a_picture_at_its_own_size_on_a_part_of_a_pixel_is_mixed() {
    let c = render("<div style='top: 80px; width: 12.5px; height: 9.5px; background-position: -2px -1.5px'></div>");
    for (y, want) in [(80, "6b8db05e688aaf8585aa7c5f84"), (85, "8aadd04a486a8f91a5ca773f64"), (88, "cdf040456a8da6c4e7763f6186")] {
        assert_eq!(row(&c, y, 13), want, "row {y}");
    }
}

#[test]
fn a_copy_with_no_repeat_keeps_its_place() {
    let c = render("<div style='top: 20.7px; width: 40px; height: 30.4px; background-size: 20.5px; background-position: 3px 60%; background-repeat: no-repeat'></div>");
    for (y, want) in [(30, "ffffff0017324e6a88a4bfdb4715314d6884a0beda65112bffff"), (40, "ffffff3b52626a85a3bfb12532506468849fbbcb3f314c66ffff")] {
        assert_eq!(row(&c, y, 26), want, "row {y}");
    }
}
