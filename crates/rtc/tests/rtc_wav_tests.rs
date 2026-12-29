use bare_rtc::wav::Wav;

const WAV: &[u8] = b"RIFF\x2c\0\0\0WAVEfmt \x10\0\0\0\x01\0\x02\0\xc0\x5d\0\0\0\x77\x01\0\x04\0\x10\0data\x08\0\0\0\x10\0\x20\0\x50\0\x60\0";

#[test]
fn stereo_becomes_mono_at_48_khz_and_repeats() {
    let wav = Wav::parse(WAV).unwrap();
    let mut position = 0;
    let mut first = [0; 3];
    let mut next = [0; 5];
    wav.fill(&mut position, &mut first);
    wav.fill(&mut position, &mut next);
    assert_eq!(first, [24, 56, 88]);
    assert_eq!(next, [56, 24, 56, 88, 56]);
}

#[test]
fn rejects_a_truncated_header_or_an_unsupported_encoding() {
    for end in 0..WAV.len() {
        assert!(Wav::parse(&WAV[..end]).is_err(), "accepted {end} bytes");
    }
    let mut wave = WAV.to_vec();
    wave[20] = 3;
    assert!(Wav::parse(&wave).unwrap_err().contains("16-bit PCM"));
}
