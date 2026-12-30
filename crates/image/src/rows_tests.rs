//! `rows`, which the PNG and the lossy WebP files take, against the whole decode of the crates. `BARE_WEBP_DIR` names a folder with more files.
use super::*;

const FILES: [(&str, &[u8]); 5] = [
    ("odd", include_bytes!("../../../tools/fixtures/img/webp/odd.webp")),
    ("simple", include_bytes!("../../../tools/fixtures/img/webp/simple.webp")),
    ("sharp", include_bytes!("../../../tools/fixtures/img/webp/sharp.webp")),
    ("parts", include_bytes!("../../../tools/fixtures/img/webp/parts.webp")),
    ("small", include_bytes!("../../../tools/fixtures/img/webp/small.webp")),
];

/// The pixels as `image-webp` makes them.
fn whole(b: &[u8]) -> Option<Vec<u32>> {
    let mut d = image_webp::WebPDecoder::new(Cursor::new(b)).ok()?;
    let mut out = vec![0; d.output_buffer_size()?];
    d.read_image(&mut out).ok()?;
    Some(out.chunks_exact(3).map(|p| argb(255, p[0], p[1], p[2])).collect())
}

fn by_rows(b: &[u8]) -> Option<Vec<u32>> {
    let mut all = Vec::new();
    assert!(rows(b, |r| all.extend_from_slice(r)).ok()?, "no rows");
    Some(all)
}

#[test]
fn a_webp_has_the_pixels_of_the_crate() {
    for (name, b) in FILES {
        assert!(by_rows(b).is_some_and(|p| Some(p) == whole(b)), "{name}");
    }
    let Some(dir) = std::env::var_os("BARE_WEBP_DIR") else { return };
    let mut n = 0;
    for f in std::fs::read_dir(dir).unwrap().map(|f| f.unwrap().path()).filter(|f| f.extension().is_some_and(|e| e == "webp")) {
        let b = std::fs::read(&f).unwrap();
        let (a, c) = (by_rows(&b).unwrap(), whole(&b).unwrap());
        let bad = a.iter().zip(&c).filter(|(a, c)| a != c).count();
        assert_eq!((a.len(), bad), (c.len(), 0), "{f:?} {:?}", size(&b));
        n += 1;
    }
    println!("{n} files");
}

/// A damaged file is damaged for both, and what both can read is the same picture, but for a sum over 16 bits in a file that no encoder makes.
#[test]
fn a_damaged_webp_ends_as_with_the_crate() {
    let (mut good, mut bad, mut other) = (0, 0, 0);
    for (name, b) in FILES {
        for i in (0..b.len()).step_by(b.len() / 150 + 1) {
            let mut hurt = b.to_vec();
            hurt[i] ^= 1 << (i % 8);
            for f in [&hurt[..], &b[..i]] {
                let (a, c) = (decode(f).ok().map(|p| p.pixels.to_vec()), whole(f));
                assert_eq!(a.is_some(), c.is_some(), "{name} at {i}");
                match a {
                    None => bad += 1,
                    _ if a == c => good += 1,
                    _ => other += 1,
                }
            }
        }
    }
    assert!(good > 250 && bad > 400 && other < 20, "{good} the same, {bad} bad, {other} not the same");
}

/// A header that names a small picture must not let a large frame in, as the limits read the header only.
#[test]
fn a_frame_of_another_size_is_damaged() {
    let file = |w: u32, h: u32| {
        let frame = &FILES[0].1[12..];
        let mut b = [b"RIFF", &(22 + frame.len() as u32).to_le_bytes()[..], b"WEBPVP8X", &10u32.to_le_bytes(), &[0; 4]].concat();
        b.extend_from_slice(&(w - 1).to_le_bytes()[..3]);
        b.extend_from_slice(&(h - 1).to_le_bytes()[..3]);
        b.extend_from_slice(frame);
        b
    };
    let (w, h) = size(FILES[0].1).unwrap();
    assert!(by_rows(&file(w, h)).is_some_and(|p| Some(p) == whole(FILES[0].1)));
    let small = file(1, 1);
    assert_eq!(size(&small).ok(), Some((1, 1)));
    assert!(matches!(rows(&small, |_| panic!("a row")), Err(Error::Corrupt)));
}
