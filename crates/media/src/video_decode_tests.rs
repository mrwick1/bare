//! Video decode through the system FFmpeg: the fixtures are 64x48 frames of solid red (`ffmpeg -f lavfi -i color=c=red`).

use crate::{Codec, VideoDecoder, ffmpeg};

const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/fixtures/media/");

/// The frames of an IVF file: a 32-byte header, then a 12-byte header (size, pts) per frame.
fn ivf(name: &str) -> Vec<Vec<u8>> {
    let b = std::fs::read(format!("{DIR}{name}")).unwrap();
    let (mut at, mut out) = (32, Vec::new());
    while at + 12 <= b.len() {
        let n = u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as usize;
        out.push(b[at + 12..at + 12 + n].to_vec());
        at += 12 + n;
    }
    out
}

fn red_frame(codec: Codec, packets: &[Vec<u8>], size: (u32, u32)) {
    if ffmpeg().is_none() {
        eprintln!("no FFmpeg 9 on this machine: skipped");
        return;
    }
    let mut d = VideoDecoder::new(codec, &[]).unwrap();
    let mut frames = Vec::new();
    for (i, p) in packets.iter().enumerate() {
        d.send(p, i as i64).unwrap();
        while let Some(f) = d.receive(size).unwrap() {
            frames.push(f);
        }
    }
    d.flush();
    while let Some(f) = d.receive(size).unwrap() {
        frames.push(f);
    }
    assert_eq!(frames.len(), packets.len(), "{codec:?}");
    let f = &frames[0];
    assert_eq!((f.width, f.height, f.bgra.len()), (size.0, size.1, (size.0 * size.1 * 4) as usize));
    assert_eq!(f.pts, 0);
    let mid = ((size.1 / 2 * size.0 + size.0 / 2) * 4) as usize;
    let px = &f.bgra[mid..mid + 4];
    assert!(px[0] < 20 && px[1] < 20 && px[2] > 230 && px[3] == 255, "{codec:?}: not red: {px:?}");
}

#[test]
fn vp9_decodes_to_bgra() {
    red_frame(Codec::Vp9, &ivf("red-vp9.ivf"), (64, 48));
}

#[test]
fn av1_decodes_to_bgra() {
    red_frame(Codec::Av1, &ivf("red-av1.ivf"), (64, 48));
}

#[test]
fn h264_decodes_and_scales() {
    red_frame(Codec::H264, &[std::fs::read(format!("{DIR}red-h264.264")).unwrap()], (32, 24));
}
