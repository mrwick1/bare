//! `supported`: the answer of `MediaSource.isTypeSupported`.

use crate::{ffmpeg, mime};

#[test]
fn mse_types() {
    for (t, want) in [
        ("video/mp4", true),
        ("video/webm", true),
        ("audio/mp4; codecs=\"mp4a.40.2\"", true),
        ("audio/webm; codecs=\"opus\"", true),
        ("video/mp4; codecs=\"avc1.4d401f\"", true),
        ("video/mp4; codecs=\"av01.0.05M.08\"", true),
        ("video/webm; codecs=\"vp09.00.51.08.01.01.01.01.00\"; width=3840; framerate=60", true),
        ("video/webm; codecs=\"vp9\"", true),
        ("VIDEO/MP4; CODECS=\"AVC1.4D401F, MP4A.40.2\"", true),
        ("video/webm; codecs=\"avc1.4d401f\"", false),
        ("audio/mp4; codecs=\"avc1.4d401f\"", false),
        ("video/mp4; codecs=\"hev1.1.6.L93.B0\"", false),
        ("video/webm; codecs=\"vp8\"", false),
        ("audio/mpeg", false),
        ("video/x-flv", false),
        ("", false),
    ] {
        assert_eq!(mime::parse(t).is_some(), want, "{t}");
    }
    assert_eq!(mime::supported("video/mp4"), ffmpeg().is_some());
    assert_eq!(mime::parse("video/webm; codecs=\"vp9, opus\"").unwrap(), (mime::Container::Webm, vec![crate::Codec::Vp9, crate::Codec::Opus]));
}
