//! Audio decode through the system FFmpeg: 0.2 s of a 440 Hz sine in stereo (`ffmpeg -f lavfi -i sine`), as AAC (ADTS) and Opus (Ogg).

use crate::{AudioDecoder, AudioOut, Codec, OUT_CHANNELS, OUT_RATE, ffmpeg};

const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/fixtures/media/");

/// The frames of an ADTS stream: the frame length is 13 bits at byte 3.
fn adts(b: &[u8]) -> Vec<Vec<u8>> {
    let (mut at, mut out) = (0, Vec::new());
    while at + 7 <= b.len() {
        let n = ((b[at + 3] as usize & 3) << 11) | ((b[at + 4] as usize) << 3) | (b[at + 5] as usize >> 5);
        out.push(b[at..at + n].to_vec());
        at += n;
    }
    out
}

/// The packets of an Ogg stream: each page has a 27-byte header and a segment table; a segment under 255 bytes ends a packet.
fn ogg(b: &[u8]) -> Vec<Vec<u8>> {
    let (mut at, mut out, mut cur) = (0, Vec::new(), Vec::new());
    while at + 27 <= b.len() {
        let segs = b[at + 26] as usize;
        let table = &b[at + 27..at + 27 + segs];
        let mut data = at + 27 + segs;
        for &len in table {
            cur.extend_from_slice(&b[data..data + len as usize]);
            data += len as usize;
            if len < 255 {
                out.push(std::mem::take(&mut cur));
            }
        }
        at = data;
    }
    out
}

fn sine(codec: Codec, extra: &[u8], packets: &[Vec<u8>]) {
    if ffmpeg().is_none() {
        eprintln!("no FFmpeg 9 on this machine: skipped");
        return;
    }
    let mut d = AudioDecoder::new(codec, extra).unwrap();
    let mut samples = Vec::new();
    for (i, p) in packets.iter().enumerate() {
        d.send(p, i as i64).unwrap();
        while let Some(a) = d.receive().unwrap() {
            samples.extend(a.samples);
        }
    }
    d.flush();
    while let Some(a) = d.receive().unwrap() {
        samples.extend(a.samples);
    }
    let frames = samples.len() / OUT_CHANNELS as usize;
    // 0.2 s at 48 kHz is 9,600 frames; the codecs add or drop a few hundred at the ends.
    assert!((8_000..12_000).contains(&frames), "{codec:?}: {frames} frames");
    let rms = (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt();
    assert!(rms > 0.05, "{codec:?}: silent ({rms})");
}

#[test]
fn aac_decodes_to_f32_stereo_at_48k() {
    sine(Codec::Aac, &[], &adts(&std::fs::read(format!("{DIR}sine-aac.aac")).unwrap()));
}

#[test]
fn opus_decodes_to_f32_stereo_at_48k() {
    let p = ogg(&std::fs::read(format!("{DIR}sine-opus.ogg")).unwrap());
    // The first packet is the Opus header (the codec configuration), the second the tags.
    sine(Codec::Opus, &p[0], &p[2..]);
}

#[test]
fn audio_out_takes_samples_when_a_server_runs() {
    let Ok(mut out) = AudioOut::open("bare test") else {
        eprintln!("no sound server: skipped");
        return;
    };
    // 20 ms of silence.
    out.write(&vec![0.0; (OUT_RATE / 50 * OUT_CHANNELS) as usize]).unwrap();
    assert!(out.latency().is_ok());
}
