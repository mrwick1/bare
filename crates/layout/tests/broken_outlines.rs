//! A font file that ends early or has wrong bytes gives fewer glyphs, and never stops the program.
use bare_layout::outline::{Font, PathSink, built_in, draw};

#[derive(Default)]
struct Count(usize);

impl PathSink for Count {
    fn move_to(&mut self, _: f32, _: f32) {}
    fn line_to(&mut self, _: f32, _: f32) {
        self.0 += 1;
    }
    fn quad_to(&mut self, _: f32, _: f32, _: f32, _: f32) {
        self.0 += 1;
    }
    fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32) {
        self.0 += 1;
    }
    fn close(&mut self) {}
}

fn curves(font: &Font, id: u16) -> usize {
    let mut n = Count::default();
    draw(font, id, 32.0, &mut n);
    n.0
}

#[test]
fn a_broken_font_file_gives_fewer_outlines() {
    let whole: &'static [u8] = include_bytes!("../../../data/fonts/NotoSans-Regular-subset.ttf");
    let font = built_in(whole).unwrap();
    assert!((0..200).filter(|id| curves(&font, *id) > 0).count() > 150);
    assert_eq!(curves(&font, u16::MAX), 0);
    for len in (0..whole.len()).step_by(997) {
        if let Some(font) = built_in(&whole[..len]) {
            (0..200).for_each(|id| drop(curves(&font, id)));
        }
    }
    for at in (0..whole.len()).step_by(499) {
        let mut bytes = whole.to_vec();
        bytes[at..].iter_mut().take(4).for_each(|b| *b ^= 0xff);
        if let Some(font) = built_in(Vec::leak(bytes)) {
            (0..200).for_each(|id| drop(curves(&font, id)));
        }
    }
}
