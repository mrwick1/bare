//! `verify`: it says what `decode` says, for each file that is cut or damaged, without decoding a baseline JPEG in full.

use super::*;

/// Name, bytes, and whether `verify` must decode the file in full (false: the tables prove it).
const FILES: [(&str, &[u8], bool); 12] = [
    ("png", include_bytes!("../../../tools/fixtures/img/red.png"), true),
    ("alpha png", include_bytes!("../../../tools/fixtures/img/half.png"), true),
    ("photo png", include_bytes!("../../../tools/fixtures/img/photo.png"), true),
    ("baseline jpeg", include_bytes!("../../../tools/fixtures/img/blue.jpg"), false),
    ("gray jpeg", include_bytes!("../../../tools/fixtures/img/gray.jpg"), false),
    ("noisy jpeg", include_bytes!("../../../tools/fixtures/img/noisy.jpg"), false),
    ("progressive jpeg", include_bytes!("../../../tools/fixtures/img/progressive.jpg"), true),
    ("webp", include_bytes!("../../../tools/fixtures/img/green.webp"), true),
    ("lossless webp", include_bytes!("../../../tools/fixtures/img/photo.webp"), true),
    ("gif", include_bytes!("../../../tools/fixtures/img/yellow.gif"), true),
    ("photo gif", include_bytes!("../../../tools/fixtures/img/photo.gif"), true),
    ("offset gif", include_bytes!("../../../tools/fixtures/img/offset.gif"), true),
];

#[test]
fn only_a_baseline_jpeg_is_proved_from_its_tables() {
    for (name, file, full) in FILES {
        assert_eq!(tables_end(file).is_some(), !full, "{name}");
        assert_eq!(verify(file).unwrap().is_none(), !full, "{name}");
    }
    assert!(tables_end(b"not a picture").is_none());
}

#[test]
fn the_walk_over_the_markers_ends_and_finds_the_scan_of_a_baseline_jpeg() {
    for (name, file, full) in FILES.iter().filter(|f| f.0.ends_with("jpeg")) {
        let end = tables_end(file);
        assert_eq!(end.is_some(), !full, "{name}");
        if let Some(end) = end {
            // The scan header ends where the entropy data starts, and a file that is cut there is not proved.
            assert!(end < file.len() && tables_end(&file[..end]).is_none() && tables_end(&file[..end - 1]).is_none(), "{name}");
        }
        // A cut at each length ends the walk (it gives a place or none, never a hang).
        for n in 0..file.len() {
            let _ = tables_end(&file[..n]);
        }
    }
    // A baseline file with no end marker is not proved: it decodes in full.
    let file = FILES.iter().find(|f| f.0 == "baseline jpeg").unwrap().1;
    assert!(tables_end(&file[..file.len() - 1]).is_none() && tables_end(file).is_some());
    // A marker in the entropy data, a fill byte, or a restart interval is not proved.
    let mut marked = file.to_vec();
    let at = marked.len() - 4;
    marked[at] = 0xff;
    marked[at + 1] = 0x01;
    assert!(tables_end(&marked).is_none());
    marked[at + 1] = 0x00;
    assert!(tables_end(&marked).is_some());
    marked[at + 1] = 0xff;
    assert!(tables_end(&marked).is_none());
    // Segments with a length of 0 or 1 move the walk too.
    assert!(tables_end(&[0xff, 0xd8, 0xff, 0xe0, 0, 0, 0xff, 0xc0, 0, 1, 0xff, 0xda, 0, 0]).is_none());
    assert!(tables_end(&[0xff, 0xd8, 0xff, 0xff, 0xff, 0xff, 0xff, 0xc0]).is_none());
}

/// The answer of the old load: the size, and a decode that works. `None`: the decoder panicked (a GIF whose frame starts outside its
/// screen does, before and after this change: the picture then fails in its worker).
fn good(b: &[u8]) -> Option<bool> {
    std::panic::catch_unwind(|| size(b).is_ok() && decode(b).is_ok()).ok()
}

fn verified(b: &[u8]) -> Option<bool> {
    std::panic::catch_unwind(|| size(b).is_ok() && verify(b).is_ok()).ok()
}

#[test]
fn verify_gives_the_answer_of_decode_for_a_file_that_is_cut_or_damaged() {
    let mut cases = 0;
    for (name, file, full) in FILES {
        let mut each = |c: &[u8], how: String| {
            cases += 1;
            assert_eq!(verified(c), good(c), "{name} {how}");
        };
        // Cut at each length.
        for n in 0..file.len() {
            each(&file[..n], format!("cut at {n}"));
        }
        // Damaged: a file that is proved from its tables has each bit of each byte flipped, one at a time. A file that decodes in full gets
        // two bits of each byte: `verify` is `decode` there.
        let bits: &[u8] = if full { &[0, 5] } else { &[0, 1, 2, 3, 4, 5, 6, 7] };
        let mut c = file.to_vec();
        for at in 0..file.len() {
            for &bit in bits {
                c[at] ^= 1 << bit;
                each(&c, format!("bit {bit} of byte {at}"));
                c[at] ^= 1 << bit;
            }
        }
    }
    assert!(cases > 10_000);
}

#[test]
fn a_cut_png_webp_and_gif_need_the_scan() {
    // The header accepts the file, the decode does not: the load must decode to tell.
    for (name, file, _) in FILES.iter().filter(|f| matches!(f.0, "png" | "photo png" | "lossless webp" | "photo gif")) {
        let cut = &file[..file.len() - 12];
        assert!(size(cut).is_ok() && decode(cut).is_err() && verify(cut).is_err(), "{name}");
    }
}
