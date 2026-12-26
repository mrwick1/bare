//! An event for a service worker version that is gone. Gmail registers a worker whose script throws in Bare: its start event stayed in the
//! hub, and the idle page started a worker for it in each turn.

use crate::sw_hub::{FetchReply, FetchReq, Hub, Script, Start, ToClient};

const PAGE: &str = "https://a.test/";

/// A hub with one client and one worker script that came in. Gives the client and the version that must start.
fn parsed(hub: &mut Hub) -> (u64, u64) {
    let client = hub.add_client("u".into(), PAGE, true, false);
    let Start::Fetch { id, .. } = hub.register(client, "https://a.test/sw.js", PAGE, 0, false) else { panic!("no fetch") };
    hub.fetched(id, Some(Script { status: 200, mime: Some("text/javascript".into()), allowed: None, text: "throw 1".into() }));
    let start = hub.to_start(client, 0.0);
    assert_eq!(start.len(), 1);
    (client, start[0])
}

#[test]
fn a_worker_whose_script_threw_does_not_start_again() {
    let mut hub = Hub::default();
    let (client, ver) = parsed(&mut hub);
    // The script throws before the worker takes its start event.
    hub.evaluated(ver, false);
    assert!(hub.to_start(client, 1.0).is_empty());
    hub.take_inbox(client);
    assert!(!hub.busy_for(client));
}

#[test]
fn a_fetch_for_a_version_that_is_gone_goes_to_the_network() {
    let mut hub = Hub::default();
    let (client, ver) = parsed(&mut hub);
    hub.evaluated(ver, false);
    hub.take_inbox(client);
    let s = String::new;
    let id = hub.fetch(ver, client, FetchReq { id: 0, url: PAGE.into(), method: "GET".into(), headers: s(), body: None, mode: s(), credentials: s(), redirect: s() });
    assert!(hub.to_start(client, 1.0).is_empty());
    assert!(matches!(hub.take_inbox(client)[..], [ToClient::Fetched { id: got, reply: FetchReply::Fallback }] if got == id));
}
