//! `peek`: a read of the console or the network that does not move the `since_last` position.

use crate::diag::{History, Log};
use bare_net::trace::Rec;

fn log(text: &str) -> Log {
    Log { level: "error", text: text.into() }
}

#[test]
fn a_read_without_since_last_moves_the_position_unless_it_peeks() {
    let mut h = History::default();
    h.feed([log("a")], [Rec { id: 1, url: "https://x.test/a".into(), status: 500, ..Rec::default() }]);
    assert_eq!(h.console("all", false, true, 10).len(), 1);
    assert_eq!(h.network(false, None, false, true, 10).len(), 1);
    // The peeks left the position at the start: a default call still sees both entries, and moves the position.
    assert_eq!(h.console("all", true, false, 10).len(), 1);
    assert_eq!(h.network(false, None, true, false, 10).len(), 1);
    // A read with `since_last` false and no peek moved it before: now nothing is new.
    h.feed([log("b")], []);
    assert_eq!(h.console("all", false, false, 10).len(), 2);
    assert_eq!(h.console("all", true, false, 10).len(), 0);
}
