use crate::diag::{History, body};
use bare_net::capture::{Capture, Part, Side};
use bare_net::trace::Rec;

fn held(id: u64, content_type: &str, bytes: &[u8], total: u64) -> (History, Capture) {
    let mut h = History::default();
    h.feed([], [Rec { id, url: "https://x.test/api/items".into(), status: 200, bytes: total, ..Rec::default() }]);
    let c = Capture::default();
    c.arm(None, None, 1);
    c.put(id, "GET", 200, Side::Response, Part { bytes: bytes.to_vec(), total, ended: true, content_type: content_type.into() });
    (h, c)
}

#[test]
fn a_network_line_ends_with_its_request_number() {
    let mut h = History::default();
    h.feed([], [Rec { id: 7, url: "https://x.test/a".into(), status: 200, ..Rec::default() }]);
    let lines = h.network(false, None, false, false, 10);
    assert!(lines[0].ends_with(" #7"), "{lines:?}");
}

#[test]
fn a_json_body_shows_as_text_after_its_head_line() {
    let (h, c) = held(3, "application/json; charset=utf-8", br#"{"items":[]}"#, 12);
    let out = body(&h, &c, 3, false, 1000, 0).unwrap();
    assert_eq!(out, "#3 GET https://x.test/api/items 200 application/json; charset=utf-8 12B complete\n{\"items\":[]}");
}

#[test]
fn a_text_body_is_cut_at_max_bytes_and_goes_on_from_the_offset() {
    let (h, c) = held(1, "text/plain", b"0123456789", 10);
    let first = body(&h, &c, 1, false, 4, 0).unwrap();
    assert!(first.ends_with("0123\n... 6 more bytes: call again with offset=4"), "{first}");
    let rest = body(&h, &c, 1, false, 100, 4).unwrap();
    assert!(rest.ends_with("\n456789") && !rest.contains("more bytes"), "{rest}");
}

#[test]
fn a_binary_body_gives_its_size_and_hash_and_no_bytes() {
    let (h, c) = held(2, "image/png", &[0x89, b'P', b'N', b'G', 0, 1, 2], 7);
    let out = body(&h, &c, 2, false, 1000, 0).unwrap();
    let hash = format!("{:016x}", bare_net::replay::fnv(&[0x89, b'P', b'N', b'G', 0, 1, 2]));
    assert!(out.ends_with(&format!("\nbinary 7 bytes fnv1a64={hash}")), "{out}");
    assert!(!out.contains("PNG"));
}

#[test]
fn a_body_that_capture_kept_in_part_says_so_and_a_missing_one_names_the_cause() {
    let (h, c) = held(4, "text/plain", b"abc", 100);
    let out = body(&h, &c, 4, false, 1000, 0).unwrap();
    assert!(out.contains("100B cut (capture kept the first 3 B"), "{out}");
    assert!(body(&h, &c, 4, true, 1000, 0).unwrap_err().contains("no request body"));
    assert!(body(&h, &c, 9, false, 1000, 0).is_err());
}
