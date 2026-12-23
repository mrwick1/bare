//! YouTube ads. The player plays the ads that its player data lists (`adPlacements`, `playerAds`, `adSlots`). That data comes in the watch
//! page (`ytInitialPlayerResponse`) and in the replies of the player API. An ad is a video of the same servers as the content, so the host
//! list (`blocklist.rs`) cannot stop it. This module cuts those members from the reply, so the player schedules no ad. uBlock Origin does the
//! same in JavaScript (`json-prune`). `BARE_TRACKERS=allow` turns it off with the host list.

use bare_url::Url;

/// The members cut, as they appear in the JSON text.
const KEYS: [&[u8]; 4] = [b"\"adPlacements\"", b"\"playerAds\"", b"\"adSlots\"", b"\"adBreakHeartbeatParams\""];

/// Is `url` a YouTube page or API reply that holds player data?
pub fn wanted(url: &Url) -> bool {
    let host = url.host.as_str();
    let youtube = host == "youtube.com" || host.ends_with(".youtube.com");
    youtube && ["/watch", "/shorts/", "/embed/", "/youtubei/v1/player", "/youtubei/v1/next", "/youtubei/v1/reel/"].iter().any(|p| url.path.starts_with(p)) && crate::blocklist::on()
}

/// `body` with the ad members cut, or `None` when it has none.
pub fn prune(body: &[u8]) -> Option<Vec<u8>> {
    let mut out: Option<Vec<u8>> = None;
    // `body[..done]` is in `out`.
    let mut done = 0;
    let mut i = 0;
    while let Some(k) = body[i..].iter().position(|&c| c == b'"').map(|k| k + i) {
        i = k + 1;
        let Some(key) = KEYS.iter().find(|key| body[k..].starts_with(key)) else { continue };
        if k > 0 && body[k - 1] == b'\\' {
            continue;
        }
        let mut at = skip_ws(body, k + key.len());
        if body.get(at) != Some(&b':') {
            continue;
        }
        at = skip_ws(body, at + 1);
        let Some(end) = value_end(body, at) else { continue };
        // The member and one comma: the one after it, else the one before it.
        let after = skip_ws(body, end);
        let (from, to) = if body.get(after) == Some(&b',') {
            (k, skip_ws(body, after + 1))
        } else {
            let mut b = k;
            while b > done && body[b - 1].is_ascii_whitespace() {
                b -= 1;
            }
            if b > done && body[b - 1] == b',' { (b - 1, end) } else { (k, end) }
        };
        let o = out.get_or_insert_with(|| Vec::with_capacity(body.len()));
        o.extend_from_slice(&body[done..from]);
        done = to;
        i = to;
    }
    let mut o = out?;
    o.extend_from_slice(&body[done..]);
    Some(o)
}

fn skip_ws(b: &[u8], mut i: usize) -> usize {
    while b.get(i).is_some_and(u8::is_ascii_whitespace) {
        i += 1;
    }
    i
}

/// The end of the JSON value that starts at `i`, or `None` when it does not end in `b`.
fn value_end(b: &[u8], i: usize) -> Option<usize> {
    match *b.get(i)? {
        b'"' => string_end(b, i),
        b'{' | b'[' => {
            let mut depth = 0usize;
            let mut j = i;
            while j < b.len() {
                match b[j] {
                    b'"' => {
                        j = string_end(b, j)?;
                        continue;
                    }
                    b'{' | b'[' => depth += 1,
                    b'}' | b']' => {
                        depth -= 1;
                        if depth == 0 {
                            return Some(j + 1);
                        }
                    }
                    _ => {}
                }
                j += 1;
            }
            None
        }
        _ => {
            let n = b[i..].iter().position(|&c| matches!(c, b',' | b'}' | b']') || c.is_ascii_whitespace())?;
            (n > 0).then_some(i + n)
        }
    }
}

/// The end of the string that starts at `i` (after its closing quote).
fn string_end(b: &[u8], i: usize) -> Option<usize> {
    let mut j = i + 1;
    while j < b.len() {
        match b[j] {
            b'\\' => j += 2,
            b'"' => return Some(j + 1),
            _ => j += 1,
        }
    }
    None
}
