//! The idle collection of a page that always has work due (`Page::tick`): a fetch that gets no reply (a long poll, as Teams keeps one
//! open) makes each tick see network work. The collection runs between tasks, so work that is due does not block it.

use crate::page::{Page, Source};
use std::time::{Duration, Instant};

const IDLE: Duration = Duration::from_millis(400);
const WINDOW: Duration = Duration::from_millis(100);

fn big(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap();
}

#[test]
fn the_idle_collection_fires_while_work_is_always_due() {
    big(|| {
        // A server that takes the connection and never answers.
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let _held: Vec<_> = server.incoming().take(4).collect();
            std::thread::sleep(Duration::from_secs(30));
        });
        let mut b = crate::browser_fetch_tests::at(port);
        b.it.evac_min = Some(0);
        b.it.evac_idle = IDLE;
        b.it.evac_quiet = Duration::from_millis(250);
        b.it.evac_window = WINDOW;
        b.run_script("var list = [], junk = []; for (var i = 0; i < 20000; i++) { list.push({ n: i }); junk.push({ n: i }); } junk = null;").unwrap();
        b.run_script(&format!("globalThis.spins = 0; fetch('http://127.0.0.1:{port}/poll'); setInterval(() => {{ globalThis.spins++ }}, 25);")).unwrap();
        // The idle period starts after the setup: a slow setup on a busy machine must not use up the idle time.
        b.active = Instant::now();
        let mut p = Page::new(Source::Browser(Box::new(b.into())), (200, 150));
        let n = p.browser().unwrap().it.collections;
        assert!(p.browser().unwrap().pending_fetches() > 0, "the fetch is not pending");
        let start = Instant::now();
        while p.browser().unwrap().it.collections == n && start.elapsed() < IDLE + WINDOW + Duration::from_secs(2) {
            let (_, next) = p.tick();
            let wake = next.unwrap_or_else(|| Instant::now() + Duration::from_millis(5));
            std::thread::sleep(wake.saturating_duration_since(Instant::now()).min(Duration::from_millis(5)));
        }
        let took = start.elapsed();
        let b = p.browser().unwrap();
        assert_eq!(b.it.collections, n + 1, "no idle collection in {took:?}");
        assert!(took < IDLE + WINDOW + Duration::from_millis(900), "the idle collection took {took:?}");
        let ok = b.script_true("var bad = 0; for (var i = 0; i < list.length; i++) if (list[i].n !== i) bad++; bad === 0 && spins > 10").unwrap();
        assert!(ok, "the moved cells lost their values, or the timers stopped");
    });
}
