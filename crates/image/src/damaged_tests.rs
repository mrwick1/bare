//! What `size` says of a file that is cut or damaged, against Chrome 159: a picture as soon as its pixels can start, whatever comes after.
use super::{decode, size};

const PNG: &[u8] = include_bytes!("../../../tools/fixtures/img/photo.png");
const JPEG: &[u8] = include_bytes!("../../../tools/fixtures/img/blue.jpg");
const WEBP: &[u8] = include_bytes!("../../../tools/fixtures/img/photo.webp");
const GIF: &[u8] = include_bytes!("../../../tools/fixtures/img/photo.gif");

#[test]
fn a_file_that_is_cut_in_its_pixels_has_a_size() {
    for file in [PNG, JPEG, WEBP, GIF] {
        let want = size(file).unwrap();
        for cut in [file.len() - 1, file.len() - 12, file.len() * 3 / 4] {
            assert_eq!(size(&file[..cut]).unwrap(), want);
        }
    }
    // All pixels are there, and only the end is cut: Chrome draws it. A file that is cut in its pixels gives none.
    assert_eq!(decode(&PNG[..PNG.len() - 14]).unwrap().pixels, decode(PNG).unwrap().pixels);
    assert!(decode(&PNG[..PNG.len() * 3 / 4]).is_err());
}

#[test]
fn a_file_with_no_pixels_is_not_a_picture() {
    // The signature and `IHDR`; the head of a JPEG; the logical screen, with and with no end marker.
    assert!(size(&PNG[..33]).is_err());
    assert!(size(&JPEG[..40]).is_err());
    assert!(size(&GIF[..13]).is_err());
    assert!(size(b"GIF89a\x10\0\x10\0\0\0\0;").is_err());
    assert!(size(b"not a picture").is_err());
}

#[test]
fn a_gif_frame_outside_the_screen_gives_a_clear_picture() {
    // One pixel of a screen of 1 by 1, and its frame at (9, 9).
    let gif = b"GIF89a\x01\0\x01\0\x80\0\0\xff\0\0\0\0\xff,\x09\0\x09\0\x01\0\x01\0\0\x02\x02D\x01\0;";
    assert_eq!(size(gif).unwrap(), (1, 1));
    assert_eq!(decode(gif).unwrap().pixels[..], [0]);
}
