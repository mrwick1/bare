//! The collect at the end of a resumed turn (`Run::resume`, `browser_loader.rs`): a turn that only ran a timer must not collect the heap
//! while it has not grown. Teams runs a timer every second, and each turn collected 100 MiB of live cells.

use crate::browser_loader::{Input, PageLimits};
use crate::browser_loader_tests::{big, load, make, quick, server};
use bare_net::http::Client;

/// Load `html`, then run `turns` resumed turns, each with a click on `#b`. Gives the collections that the turns made and the tasks that they ran.
fn turns(html: &str, turns: usize) -> (u32, usize) {
    let srv = server(vec![]);
    let mut b = make(html, &srv, 50_000_000, true);
    load(&mut b, &srv, PageLimits { ..quick() });
    let before = b.it.collections;
    let mut tasks = 0;
    for _ in 0..turns {
        tasks += b.resume_page(Client::new(), PageLimits { ..quick() }, &[Input::Click("#b")]).tasks;
    }
    (b.it.collections - before, tasks)
}

#[test]
fn a_turn_that_ran_a_task_on_a_heap_that_did_not_grow_does_not_collect() {
    big(|| {
        let (collections, tasks) = turns("<button id=b></button><script>var n = 0; document.getElementById('b').addEventListener('click', function () { n++ })</script>", 20);
        assert!(tasks >= 20, "each turn ran its click: {tasks}");
        assert!(collections <= 1, "{collections} collections in 20 turns");
    });
}

#[test]
fn a_turn_that_grew_the_heap_past_the_trigger_still_collects() {
    big(|| {
        // About 100 bytes for each object: 20 turns of 50,000 objects pass the 8 MiB trigger.
        let (collections, _) = turns("<button id=b></button><script>var junk; document.getElementById('b').addEventListener('click', function () { junk = []; for (var i = 0; i < 50000; i++) junk.push({ a: i }) })</script>", 20);
        assert!(collections >= 1, "{collections} collections");
    });
}
