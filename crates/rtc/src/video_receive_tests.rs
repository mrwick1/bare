//! Tests of the receiving side of a remote video: RTP packets of an H.264 frame become one picture under the key of the video.

use crate::{Pictures, Remote, receive_video};
use bytes::Bytes;
use rtc::rtp::packetizer::Payloader;

#[test]
fn rtp_packets_of_a_frame_become_a_picture() {
    let jpeg = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/fixtures/media/red.jpg")).unwrap();
    let mut enc = bare_media::H264Encoder::new(64, 48, 15, 300_000).unwrap();
    let au = enc.encode_jpeg(&jpeg, true).unwrap();
    // Small packets: the frame needs FU-A fragments.
    let parts = rtc::rtp::codec::h264::H264Payloader::default().payload(100, &Bytes::from(au)).unwrap();
    assert!(parts.len() > 2);
    let pictures = Pictures::default();
    let mut v = Remote { track: "t".into(), receiver: Default::default(), key: "1:2".into(), depack: Default::default(), au: Vec::new(), dec: None, shown: false, pli: None };
    let mut asked = Vec::new();
    let last = parts.len() - 1;
    for (k, payload) in parts.into_iter().enumerate() {
        let header = rtc::rtp::header::Header { version: 2, marker: k == last, payload_type: 102, sequence_number: k as u16, ssrc: 7, ..Default::default() };
        asked.push(receive_video(&mut v, &rtc::rtp::packet::Packet { header, payload }, &pictures));
    }
    assert_eq!(asked.last(), Some(&false), "the first frame asks for a key frame");
    let p = pictures.lock().unwrap();
    assert_eq!((p.len(), p[0].0.as_str(), p[0].1, p[0].2.width, p[0].2.height), (1, "1:2", 1, 64, 48));
    let px = &p[0].2.bgra[(24 * 64 + 32) * 4..][..3];
    assert!(px[2] > 200 && px[1] < 60 && px[0] < 60, "red, got BGR {px:?}");
}
