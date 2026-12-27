//! A JPEG at a part of its size, against libjpeg-turbo. The numbers are the FNV-1a hash of the RGB bytes that `djpeg -scale` gives at 1/2, 1/4 and 1/8.

use crate::decode_halved;

const FILES: [(&str, &[u8], [u64; 3]); 6] = [
    ("whole-both.jpg", include_bytes!("../../../tools/fixtures/img/jpeg/whole-both.jpg"), [0xafd636bbc828064c, 0x54c934a3f092557f, 0x7ec1d0319b7ab1d1]),
    ("whole-wide.jpg", include_bytes!("../../../tools/fixtures/img/jpeg/whole-wide.jpg"), [0x7feabee541189852, 0xda4c2e0e7696d260, 0xd27bada33cf0a911]),
    ("whole-tall.jpg", include_bytes!("../../../tools/fixtures/img/jpeg/whole-tall.jpg"), [0x50c8031a638dea32, 0x516cc1a047359890, 0x19f19ed23f4e3bf2]),
    ("whole-none.jpg", include_bytes!("../../../tools/fixtures/img/jpeg/whole-none.jpg"), [0xe90d62f93078a535, 0x56ef6777110ed71c, 0x78dd7836da4e3df5]),
    ("whole-copies.jpg", include_bytes!("../../../tools/fixtures/img/jpeg/whole-copies.jpg"), [0xee2b8a6026aa51f4, 0xf72e412d5467c317, 0xd488e32fa56f3a39]),
    ("whole-progressive.jpg", include_bytes!("../../../tools/fixtures/img/jpeg/whole-progressive.jpg"), [0xafd636bbc828064c, 0x54c934a3f092557f, 0x7ec1d0319b7ab1d1]),
];

#[test]
fn the_pixels_are_those_of_libjpeg_turbo() {
    for (name, file, want) in FILES {
        for (times, want) in (1..).zip(want) {
            let px = decode_halved(file, times).unwrap_or_else(|| panic!("{name}"));
            assert_eq!(px.len(), (64 >> times) * (32 >> times), "{name}");
            let bytes = px.iter().flat_map(|p| [16, 8, 0].map(|s| (p >> s) as u8));
            let hash = bytes.fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
            assert_eq!(hash, want, "{name} {times}");
        }
    }
}

#[test]
fn a_size_that_is_not_whole_blocks_is_not_made_smaller() {
    assert!(decode_halved(include_bytes!("../../../tools/fixtures/img/jpeg/both.jpg"), 1).is_none());
    assert!([0, 4].iter().all(|&n| decode_halved(FILES[0].1, n).is_none()));
    assert!(decode_halved(b"not a picture", 1).is_none());
}

#[test]
fn damaged_files_do_not_panic() {
    let mut seed = 1u32;
    for (_, file, _) in FILES {
        for round in 0..300 {
            let mut b = file.to_vec();
            for _ in 0..=round % 4 {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let at = (seed >> 8) as usize % b.len();
                b[at] = seed as u8 ^ (seed >> 24) as u8;
            }
            if crate::size(&b).is_ok_and(|(w, h)| w * h < 100_000) {
                let _ = decode_halved(&b, 1 + round % 3);
            }
        }
    }
}
