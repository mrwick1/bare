//! An SVG file as a picture fits in its room, which can have a part of a pixel. The result then stretches to the whole pixels (Chrome 159).
use bare_paint::svg::bitmap_at;

const SQUARE: &str = "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 10 10'><rect width='10' height='10' fill='#000'/></svg>";

fn rows(size: (u32, u32), room: (f32, f32)) -> Vec<u32> {
    bitmap_at(SQUARE, size, room).chunks(size.0 as usize).map(|r| r[5] >> 24).collect()
}

#[test]
fn the_picture_fills_the_pixels_that_its_room_rounds_to() {
    assert_eq!(rows((10, 11), (10.4, 10.4)), [255; 11]);
}

#[test]
fn a_room_of_another_shape_keeps_its_empty_part() {
    // Half a pixel is left above and below.
    let r = rows((10, 11), (10.0, 11.0));
    assert_eq!((r[0], r[5], r[10]), (128, 255, 128));
}
