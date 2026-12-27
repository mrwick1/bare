//! The color of a box under a picture mask, against the pixels of Chrome.
use crate::canvas::{Canvas, IRect};
use crate::layer::{Layer, Scaled};

#[test]
fn a_mask_rounds_the_color_to_the_nearest_value() {
    let mut c = Canvas::new(4, 4);
    c.pixels.fill(0);
    let r = IRect { x0: 0, y0: 0, x1: 4, y1: 4 };
    let l = Layer { bitmap: (4, 4, vec![0x0d00_0000; 16].into()), tile: (4, 4), origin: (0, 0), repeat: (true, true), color: 0xff20_2020, part: None };
    c.draw_layer(r, r, (0, 0), &l, &mut Scaled::default());
    // 0x20 * 13 / 255 = 1.63.
    assert_eq!(c.pixels[5] & 0xff_ffff, 0x02_0202);
}
