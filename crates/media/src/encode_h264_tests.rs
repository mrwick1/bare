//! Camera frames to H.264: the fixture is one 64x48 JPEG of solid red (`ffmpeg -f lavfi -i color=c=red -f mjpeg`).

use crate::{Codec, H264Encoder, VideoDecoder, ffmpeg};

const JPEG: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/fixtures/media/red.jpg");

/// The NAL unit types of an Annex B stream.
fn nal_types(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for i in 0..b.len().saturating_sub(3) {
        if b[i..i + 3] == [0, 0, 1] {
            out.push(b[i + 3] & 0x1f);
        }
    }
    out
}

#[test]
fn a_jpeg_becomes_a_key_frame_that_decodes() {
    if ffmpeg().is_none() {
        return;
    }
    let jpeg = std::fs::read(JPEG).unwrap();
    let mut e = H264Encoder::new(64, 48, 15, 300_000).expect("an encoder");
    let first = e.encode_jpeg(&jpeg, false).unwrap();
    let t = nal_types(&first);
    assert!(t.contains(&7) && t.contains(&8) && t.contains(&5), "SPS, PPS and IDR in {t:?}");
    let next = e.encode_jpeg(&jpeg, false).unwrap();
    assert!(!nal_types(&next).contains(&5), "a P frame: {:?}", nal_types(&next));
    let key = e.encode_jpeg(&jpeg, true).unwrap();
    assert!(nal_types(&key).contains(&5), "a forced key frame: {:?}", nal_types(&key));
    let mut d = VideoDecoder::new(Codec::H264, &[]).unwrap();
    d.send(&first, 0).unwrap();
    d.flush();
    let f = d.receive((64, 48)).unwrap().expect("a frame");
    let px = &f.bgra[(24 * 64 + 32) * 4..][..4];
    assert!(px[2] > 200 && px[1] < 60 && px[0] < 60, "red: {px:?}");
}
