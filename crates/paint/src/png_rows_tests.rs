//! `png::encode` keeps the bytes of a row that is the same as the row above. The picture must not change.

use crate::canvas::Canvas;
use std::io::Cursor;

/// The pixels of the PNG that `encode` makes, as `0xffRRGGBB`.
fn decoded(c: &Canvas) -> Vec<u32> {
    let mut bytes = Vec::new();
    crate::png::encode(c, &mut bytes).unwrap();
    let mut r = png::Decoder::new(Cursor::new(bytes)).read_info().unwrap();
    let mut buf = vec![0; r.output_buffer_size().unwrap()];
    let info = r.next_frame(&mut buf).unwrap();
    assert_eq!((info.width, info.height), (c.width, c.height));
    buf.chunks_exact(3).map(|p| u32::from_be_bytes([255, p[0], p[1], p[2]])).collect()
}

#[test]
fn a_picture_with_equal_rows_keeps_each_row() {
    for (w, h) in [(1, 1), (1, 9), (7, 40), (64, 33), (301, 20)] {
        let mut c = Canvas::new(w, h);
        let mut seed = 7u32;
        // The kind of each row: 0 the row above, 1 one other pixel (first or last), 2 new pixels, 3 white.
        for y in 0..h as usize {
            let (w, row) = (w as usize, y * w as usize);
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let kind = seed >> 28 & 3;
            if y > 0 && kind < 2 {
                c.pixels.copy_within(row - w..row, row);
            }
            if kind == 1 {
                c.pixels[if seed >> 20 & 1 == 0 { row } else { row + w - 1 }] ^= 0x01_02_03;
            }
            if kind == 2 {
                for x in 0..w {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    c.pixels[row + x] = 0xff00_0000 | seed >> 8;
                }
            }
        }
        assert_eq!(decoded(&c)[..], c.pixels[..], "{w}x{h}");
    }
}
