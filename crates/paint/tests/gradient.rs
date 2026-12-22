//! CSS gradients in `background-image` (`docs/internal/design-css-gradients.md`, issue #1210).

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_html::tree;
use bare_paint::Painter;
use bare_paint::canvas::Canvas;

const W: u32 = 100;
const H: u32 = 60;
const RED: u32 = 0xff_ff0000;
const BLUE: u32 = 0xff_0000ff;
const WHITE: u32 = 0xff_ffffff;

fn render_at(html: &str, scale: f32) -> Canvas<'static> {
    let mut doc = tree::parse(html);
    let viewport = (W as f32, H as f32);
    let mut rules = RuleSet::new(viewport);
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    for source in bare_css::cascade::sources(&doc, viewport) {
        if let Source::Inline(text) = source {
            rules.add(&mut doc, &text, Origin::Author);
        }
    }
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, viewport);
    let mut canvas = Canvas::new((W as f32 * scale) as u32, (H as f32 * scale) as u32);
    let mut painter = Painter::new();
    painter.set_scale(scale);
    painter.paint(&doc, &styles, &layout, &mut canvas);
    canvas
}

/// One box at (10, 10), 80 by 40.
fn one(style: &str) -> Canvas<'static> {
    render_at(&format!("<style>body {{ margin: 0 }} #b {{ position: absolute; left: 10px; top: 10px; width: 80px; height: 40px; {style} }}</style><div id=b></div>"), 1.0)
}

fn rgb(c: &Canvas, x: u32, y: u32) -> [u32; 3] {
    let p = c.pixel(x, y);
    [p >> 16 & 255, p >> 8 & 255, p & 255]
}

#[track_caller]
fn near(c: &Canvas, x: u32, y: u32, want: [u32; 3]) {
    let got = rgb(c, x, y);
    assert!(got.iter().zip(want).all(|(&a, b)| a.abs_diff(b) <= 4), "({x}, {y}): {got:?}, not {want:?}");
}

#[test]
fn repeating_stripes_with_hard_stops() {
    let c = one("background: repeating-linear-gradient(90deg, red 0 10px, blue 10px 20px)");
    for x in 0..80 {
        let want = if x % 20 < 10 { RED } else { BLUE };
        assert_eq!([c.pixel(10 + x, 10), c.pixel(10 + x, 49)], [want, want], "x {x}");
    }
    assert_eq!([c.pixel(9, 20), c.pixel(90, 20), c.pixel(20, 9), c.pixel(20, 50)], [WHITE; 4]);
}

#[test]
fn the_default_goes_from_top_to_bottom() {
    let c = one("background-image: linear-gradient(red, blue)");
    near(&c, 10, 10, [252, 0, 3]);
    near(&c, 89, 10, [252, 0, 3]);
    near(&c, 50, 29, [130, 0, 125]);
    near(&c, 50, 49, [3, 0, 252]);
}

#[test]
fn an_angle_and_a_corner() {
    // `to right` is 90deg.
    let c = one("background-image: linear-gradient(to right, red, blue)");
    assert_eq!(c.pixel(30, 10), c.pixel(30, 49));
    near(&c, 10, 30, [253, 0, 2]);
    near(&c, 89, 30, [2, 0, 253]);
    // `to top right`: the other two corners have the same color, half way.
    let c = one("background-image: linear-gradient(to top right, red, blue)");
    near(&c, 10, 49, [253, 0, 2]);
    near(&c, 89, 10, [2, 0, 253]);
    near(&c, 10, 10, [128, 0, 128]);
    near(&c, 89, 49, [128, 0, 128]);
}

#[test]
fn transparent_mixes_premultiplied_and_hints_move_the_middle() {
    let c = one("background: linear-gradient(to right, red, transparent)");
    // Half red over white. Straight mixing would give a darker color.
    near(&c, 50, 30, [255, 128, 128]);
    let c = one("background: linear-gradient(to right, red, 25%, blue)");
    near(&c, 30, 30, [126, 0, 129]);
}

#[test]
fn currentcolor_size_position_and_repeat() {
    let c = one("color: blue; background: linear-gradient(currentcolor, currentcolor) 4px 6px / 10px 8px no-repeat");
    assert_eq!([c.pixel(14, 16), c.pixel(23, 23), c.pixel(13, 16), c.pixel(24, 16), c.pixel(14, 24)], [BLUE, BLUE, WHITE, WHITE, WHITE]);
    let c = one("background: linear-gradient(to right, red 50%, blue 50%); background-size: 20px");
    assert_eq!([c.pixel(10, 10), c.pixel(20, 49), c.pixel(30, 10), c.pixel(89, 10)], [RED, BLUE, RED, BLUE]);
}

#[test]
fn round_corners_cut_the_gradient() {
    let c = one("border-radius: 20px; background: linear-gradient(red, red)");
    assert_eq!([c.pixel(10, 10), c.pixel(89, 49), c.pixel(50, 10), c.pixel(11, 30)], [WHITE, WHITE, RED, RED]);
}

#[test]
fn the_body_gradient_covers_the_canvas() {
    let c = render_at("<style>body { margin: 0; height: 10px; background: linear-gradient(red 5px, blue 5px) }</style>", 1.0);
    // The tile is the box of the root element (10 px high), and it repeats over the window.
    assert_eq!([c.pixel(99, 0), c.pixel(0, 7), c.pixel(99, 10), c.pixel(0, 57)], [RED, BLUE, RED, BLUE]);
}

#[test]
fn a_button_with_a_gradient_is_not_native() {
    let c = render_at("<style>body { margin: 0 } button { position: absolute; left: 0; top: 0; width: 60px; height: 30px; background-image: linear-gradient(red, red) }</style><button></button>", 1.0);
    assert_eq!(c.pixel(30, 15), RED);
}

#[test]
fn a_device_scale_and_a_turned_box() {
    let c = render_at("<style>body { margin: 0 } div { width: 40px; height: 10px; background: repeating-linear-gradient(90deg, red 0 10px, blue 10px 20px) }</style><div></div>", 2.0);
    assert_eq!([c.pixel(0, 0), c.pixel(19, 19), c.pixel(20, 0), c.pixel(39, 0), c.pixel(40, 0)], [RED, RED, BLUE, BLUE, RED]);
    let c = one("transform: rotate(180deg); background: linear-gradient(to right, red 50%, blue 50%)");
    assert_eq!([c.pixel(12, 30), c.pixel(87, 30)], [BLUE, RED]);
}
