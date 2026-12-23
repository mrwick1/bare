//! Opus round trip, DTX in silence and loss concealment. The tests pass without a check when `libopus` is missing.

use bare_rtc::opus::{Decoder, Encoder, available};

macro_rules! need_opus {
    () => {
        if !available() {
            eprintln!("skipped: no libopus.so.0");
            return;
        }
    };
}

fn rms(samples: &[i16]) -> f64 {
    (samples
        .iter()
        .map(|&s| f64::from(s) * f64::from(s))
        .sum::<f64>()
        / samples.len() as f64)
        .sqrt()
}

#[test]
fn a_sine_survives_the_round_trip() {
    need_opus!();
    let (mut enc, mut dec) = (Encoder::new().unwrap(), Decoder::new().unwrap());
    let (mut pcm, mut out, mut packet) = ([0i16; 960], [0i16; 960], [0u8; 1500]);
    let mut checked = 0;
    for frame in 0..50 {
        for (i, s) in pcm.iter_mut().enumerate() {
            let t = (frame * 960 + i) as f64 / 48_000.0;
            *s = (8000.0 * (std::f64::consts::TAU * 440.0 * t).sin()) as i16;
        }
        let n = enc.encode(&pcm, &mut packet).unwrap();
        assert_eq!(dec.decode(Some(&packet[..n]), &mut out).unwrap(), 960);
        // The encoder can take a steady tone for silence and give DTX frames after about a second. Those are not sent.
        if frame >= 5 && n > 2 {
            checked += 1;
            let (want, got) = (rms(&pcm), rms(&out));
            assert!(
                (got - want).abs() <= want * 0.5,
                "frame {frame}: RMS {got:.0}, input {want:.0}"
            );
        }
    }
    assert!(checked >= 40, "{checked} frames checked");
}

#[test]
fn silence_gives_dtx_frames() {
    need_opus!();
    let mut enc = Encoder::new().unwrap();
    let (pcm, mut packet) = ([0i16; 960], [0u8; 1500]);
    let lengths: Vec<usize> = (0..100)
        .map(|_| enc.encode(&pcm, &mut packet).unwrap())
        .collect();
    let dtx = lengths[20..].iter().filter(|&&n| n <= 2).count();
    println!("DTX frames after the first 20: {dtx} of 80");
    assert!(dtx > 40, "{lengths:?}");
}

#[test]
fn a_lost_packet_is_concealed() {
    need_opus!();
    let mut dec = Decoder::new().unwrap();
    let mut out = [0i16; 960];
    assert_eq!(dec.decode(None, &mut out).unwrap(), 960);
}
