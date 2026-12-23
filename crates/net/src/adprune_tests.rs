//! YouTube ads: the ad members are cut from the player data of a watch page and of the player API, so the player schedules no ad.

use crate::adprune::{prune, wanted};
use bare_url::Url;

#[test]
fn ad_members_are_cut_from_json() {
    let b = br#"{"a":1,"adPlacements":[{"x":{"y":"]}\"{"}},2],"playerAds":[{}],"b":{"adSlots":[]},"adBreakHeartbeatParams":"Q1x9","c":[3]}"#;
    assert_eq!(String::from_utf8(prune(b).unwrap()).unwrap(), r#"{"a":1,"b":{},"c":[3]}"#);
}

#[test]
fn a_member_at_the_end_takes_the_comma_before_it() {
    assert_eq!(prune(br#"{"a":1, "playerAds" : [ {"z":null} ] }"#).unwrap(), br#"{"a":1 }"#);
    assert_eq!(prune(br#"{"adSlots":true}"#).unwrap(), b"{}");
}

#[test]
fn the_player_data_in_a_watch_page_is_cut() {
    let page = br#"<script>var ytInitialPlayerResponse = {"streamingData":{},"adPlacements":[{"kind":"START"}],"videoDetails":{}};</script>"#;
    assert_eq!(prune(page).unwrap(), br#"<script>var ytInitialPlayerResponse = {"streamingData":{},"videoDetails":{}};</script>"#);
}

#[test]
fn a_body_with_no_ad_member_is_left_alone() {
    assert!(prune(br#"{"adPlacementsCount":2,"text":"adPlacements"}"#).is_none());
    // A value that does not end is left as it came.
    assert!(prune(br#"{"adPlacements":[{"#).is_none());
}

#[test]
fn only_youtube_player_data_is_read() {
    let u = |s: &str| Url::parse(s).unwrap();
    assert!(wanted(&u("https://www.youtube.com/watch?v=x")));
    assert!(wanted(&u("https://www.youtube.com/youtubei/v1/player?prettyPrint=false")));
    assert!(wanted(&u("https://m.youtube.com/youtubei/v1/next")));
    assert!(wanted(&u("https://www.youtube.com/shorts/abc")));
    assert!(!wanted(&u("https://www.youtube.com/s/player/a/base.js")));
    assert!(!wanted(&u("https://rr3---sn-x.googlevideo.com/videoplayback")));
    assert!(!wanted(&u("https://notyoutube.com/watch")));
}
