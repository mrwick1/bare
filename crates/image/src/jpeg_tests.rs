//! `jpeg.rs` against libjpeg-turbo. The numbers are the FNV-1a hash of the RGB bytes that `djpeg` (libjpeg-turbo) gives for the file.

use crate::decode;

const FILES: [(&str, &[u8], u64); 9] = [
    ("both.jpg", include_bytes!("../../../tools/fixtures/img/jpeg/both.jpg"), 0x09d7_05fd_98cb_531b),
    ("copies.jpg", include_bytes!("../../../tools/fixtures/img/jpeg/copies.jpg"), 0x48aa_b5dc_c59e_ff04),
    ("gray.jpg", include_bytes!("../../../tools/fixtures/img/jpeg/gray.jpg"), 0x880b_778f_2ebd_d60b),
    ("mixed.jpg", include_bytes!("../../../tools/fixtures/img/jpeg/mixed.jpg"), 0xf4ab_b9f2_b963_e70a),
    ("progressive.jpg", include_bytes!("../../../tools/fixtures/img/jpeg/progressive.jpg"), 0x09d7_05fd_98cb_531b),
    ("rgb.jpg", include_bytes!("../../../tools/fixtures/img/jpeg/rgb.jpg"), 0x82fb_7d6d_9d99_010f),
    ("scans.jpg", include_bytes!("../../../tools/fixtures/img/jpeg/scans.jpg"), 0x09d7_05fd_98cb_531b),
    ("tall.jpg", include_bytes!("../../../tools/fixtures/img/jpeg/tall.jpg"), 0x8b37_c4b2_5f73_1947),
    ("wide.jpg", include_bytes!("../../../tools/fixtures/img/jpeg/wide.jpg"), 0xb327_bfeb_3327_1b28),
];

#[test]
fn the_pixels_are_those_of_libjpeg_turbo() {
    for (name, file, want) in FILES {
        let i = decode(file).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_eq!((i.width, i.height), (41, 27), "{name}");
        let bytes = i.pixels.iter().flat_map(|p| [16, 8, 0].map(|s| (p >> s) as u8));
        let hash = bytes.fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
        assert_eq!(hash, want, "{name}");
    }
}

#[test]
fn a_file_that_ends_early_keeps_the_rows_that_are_whole() {
    let file = FILES[0].1;
    let (all, cut) = (decode(file).unwrap(), decode(&file[..file.len() - 60]).unwrap());
    // The second row of MCUs is not whole. Two rows of the first one wait for it.
    assert_eq!(all.pixels[..41 * 14], cut.pixels[..41 * 14]);
    assert!(cut.pixels[41 * 14..].iter().all(|p| *p == 0));
}

#[test]
fn damaged_files_do_not_panic() {
    let mut seed = 1u32;
    for (_, file, _) in FILES {
        for round in 0..400 {
            let mut b = file.to_vec();
            for _ in 0..=round % 4 {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let at = (seed >> 8) as usize % b.len();
                b[at] = seed as u8 ^ (seed >> 24) as u8;
            }
            b.truncate(if round % 5 == 0 { (seed >> 4) as usize % b.len() } else { b.len() });
            // A damaged size can ask for a big picture: that only takes time.
            if crate::size(&b).is_ok_and(|(w, h)| w * h < 100_000) {
                let _ = decode(&b);
            }
        }
    }
}
