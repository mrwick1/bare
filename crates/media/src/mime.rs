//! The media types of Media Source Extensions: `video/mp4`, `audio/mp4`, `video/webm` and `audio/webm` with the codecs of `Codec`.

use crate::Codec;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Container {
    Mp4,
    Webm,
}

/// The container and the codecs of a type, or `None` when it is not one of ours. Other parameters (`width`, `framerate`) are ignored.
pub fn parse(t: &str) -> Option<(Container, Vec<Codec>)> {
    let t = t.to_ascii_lowercase();
    let mut parts = t.split(';');
    let (kind, sub) = parts.next()?.trim().split_once('/')?;
    let c = match sub {
        "mp4" => Container::Mp4,
        "webm" => Container::Webm,
        _ => return None,
    };
    let audio_only = match kind {
        "video" => false,
        "audio" => true,
        _ => return None,
    };
    let mut codecs = Vec::new();
    for p in parts {
        let Some(("codecs", v)) = p.trim().split_once('=') else { continue };
        for name in v.trim().trim_matches('"').split(',') {
            let name = name.trim();
            let codec = match name.split('.').next()? {
                "avc1" | "avc3" if c == Container::Mp4 => Codec::H264,
                "vp09" | "vp9" => Codec::Vp9,
                "av01" => Codec::Av1,
                "mp4a" if c == Container::Mp4 && name.starts_with("mp4a.40") => Codec::Aac,
                "opus" => Codec::Opus,
                _ => return None,
            };
            if audio_only && !matches!(codec, Codec::Aac | Codec::Opus) {
                return None;
            }
            codecs.push(codec);
        }
    }
    Some((c, codecs))
}

/// `MediaSource.isTypeSupported(t)`: a type of ours, and FFmpeg 9 is there.
pub fn supported(t: &str) -> bool {
    parse(t).is_some() && crate::ffmpeg().is_some()
}
