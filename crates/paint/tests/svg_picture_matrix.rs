//! Chrome 159 multiplies the matrices of an SVG picture in 64 bits, and cuts the result to 32 bits once. The coverage is that of a headless screenshot.
use bare_paint::svg::bitmap_at;

#[test]
fn the_matrices_of_a_picture_are_cut_once() {
    let logo = "<svg xmlns='http://www.w3.org/2000/svg' width='247.808' height='185.85' viewBox='0 0 232.32 174.235'><path d='M323.318 347.56v18.282l15.785-5.745v-18.283z' transform='translate(-260.714 -252.848)'/></svg>";
    let px = bitmap_at(logo, (220, 165), (220.0, 164.984375));
    let row = |y: usize, x: usize| px[y * 220 + x..][..5].iter().map(|p| p >> 24).collect::<Vec<_>>();
    assert_eq!(row(89, 58), [0, 70, 179, 251, 255]);
    assert_eq!(row(90, 72), [255, 255, 59, 0, 0]);
}
