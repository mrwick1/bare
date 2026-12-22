//! A device scale (HiDPI, `docs/internal/design-hidpi.md`): the display list stays in CSS pixels, and the painter draws it
//! at `scale` device pixels for each CSS pixel.

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_html::tree;
use bare_paint::Painter;
use bare_paint::canvas::Canvas;

/// Paint `body` laid out in a 100 by 100 CSS pixel viewport, at `scale`.
fn render(body: &str, scale: f32) -> Canvas<'static> {
    let html = format!("<style>body {{ margin: 0 }}</style>{body}");
    let mut doc = tree::parse(&html);
    let viewport = (100.0, 100.0);
    let mut rules = RuleSet::new(viewport);
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    for source in bare_css::cascade::sources(&doc, viewport) {
        if let Source::Inline(text) = source {
            rules.add(&mut doc, &text, Origin::Author);
        }
    }
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, viewport);
    let side = (100.0 * scale).round() as u32;
    let mut canvas = Canvas::new(side, side);
    let mut painter = Painter::new();
    painter.set_scale(scale);
    painter.paint(&doc, &styles, &layout, &mut canvas);
    canvas
}

const BOX: &str = "<div style='position: absolute; left: 10px; top: 10px; width: 50px; height: 50px; background: #f00'></div>";

fn red(c: &Canvas, x: u32, y: u32) -> bool {
    c.pixel(x, y) & 0xff_ffff == 0xff0000
}

/// The rows of the canvas that hold ink (not white).
fn ink_rows(c: &Canvas) -> usize {
    (0..c.height).filter(|&y| (0..c.width).any(|x| c.pixel(x, y) & 0xff_ffff != 0xff_ffff)).count()
}

#[test]
fn scale_one_paints_as_before() {
    let a = render(BOX, 1.0);
    assert!(red(&a, 10, 10) && red(&a, 59, 59) && !red(&a, 60, 60) && !red(&a, 9, 9));
}

#[test]
fn scale_two_doubles_each_box_edge() {
    let c = render(BOX, 2.0);
    assert!(red(&c, 20, 20) && red(&c, 119, 119));
    assert!(!red(&c, 19, 19) && !red(&c, 120, 120));
}

#[test]
fn scale_one_and_a_half_rounds_each_edge() {
    let c = render(BOX, 1.5);
    assert!(red(&c, 15, 15) && red(&c, 89, 89));
    assert!(!red(&c, 14, 14) && !red(&c, 90, 90));
}

#[test]
fn scale_two_draws_text_twice_as_tall() {
    let text = "<p style='margin: 0; font-size: 20px'>H</p>";
    let (one, two) = (ink_rows(&render(text, 1.0)), ink_rows(&render(text, 2.0)));
    assert!(one > 5, "the letter has ink at 1x: {one} rows");
    assert!((two as i32 - 2 * one as i32).abs() <= 1, "1x {one} rows, 2x {two} rows");
}

/// The red pixels of the canvas.
fn red_count(c: &Canvas) -> usize {
    (0..c.height).flat_map(|y| (0..c.width).map(move |x| (x, y))).filter(|&(x, y)| red(c, x, y)).count()
}

#[test]
fn scale_two_turns_a_box_at_device_size() {
    let turned = "<div style='position: absolute; left: 30px; top: 20px; width: 20px; height: 40px; background: #f00; transform: rotate(90deg)'></div>";
    let (one, two) = (red_count(&render(turned, 1.0)), red_count(&render(turned, 2.0)));
    assert_eq!(one, 800);
    assert_eq!(two, 3200);
    // Turned: 40 wide and 20 high, around the same middle (40, 40): x 20 to 60, y 30 to 50.
    let c = render(turned, 2.0);
    assert!(red(&c, 40, 60) && red(&c, 119, 99) && !red(&c, 39, 60) && !red(&c, 60, 59));
}
