//! See-through colors of a WebP against Chrome 159.
use super::decode;

#[test]
fn a_color_times_its_alpha_is_cut() {
    let px = decode(include_bytes!("../../../tools/fixtures/img/alpha.webp")).unwrap().pixels;
    // As the painter multiplies: rounded.
    let part = |c: u32, a: u32| (c * a + 127) / 255;
    for p in px.iter() {
        let a = p >> 24;
        assert_eq!([part(p >> 16 & 255, a), part(p >> 8 & 255, a), part(p & 255, a)], [102 * a / 255, 51 * a / 255, 153 * a / 255], "alpha {a}");
    }
    assert_eq!(px.len(), 16);
}
