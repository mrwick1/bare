//! A worker that answers a navigation with its own `fetch` (the Teams worker does this on a cache miss). The `fetch` event is the first
//! event of a worker that starts for the navigation: the worker page must have its fetch origin by then. Time is the virtual clock.

use crate::browser_session::*;
use crate::js_limits::EvalLimits;
use crate::resources::test_server::{Reply, Server, serve};
use std::time::Duration;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap()
}

const LOG: &str = "function log(x){localStorage.setItem('log',(localStorage.getItem('log')||'')+x+',')}";
const WORKER: &str = "self.onactivate = function(e){ e.waitUntil(clients.claim()) }; self.onfetch = function(e){ if (e.request.mode === 'navigate') e.respondWith(fetch('/data')) };";

fn server() -> Server {
    let page = format!("<script>{LOG} if (!navigator.serviceWorker.controller) {{ navigator.serviceWorker.oncontrollerchange = function(){{ location = '/next' }}; navigator.serviceWorker.register('/sw.js') }}</script>");
    let data = format!("<script>{LOG} log('data via worker')</script>");
    serve(move |path| match path {
        "/" => Reply::new(200, Some("text/html"), page.clone()),
        "/data" => Reply::new(200, Some("text/html"), data.clone()),
        "/sw.js" => Reply::js(WORKER),
        _ => Reply::new(404, Some("text/plain"), "no"),
    })
}

#[test]
fn the_worker_fetches_the_answer_to_a_navigation() {
    big(|| {
        let srv = server();
        let mut c = SessionConfig::new(&srv.url("/"));
        c.virtual_clock = true;
        c.eval = EvalLimits { max_steps: 5_000_000, ..Default::default() };
        c.page.quiet = Duration::from_millis(100);
        let mut s = Session::new(c);
        let r = s.run();
        assert_eq!(s.storage().get_item(false, &srv.url(""), "log").as_deref(), Some("data via worker,"), "{r:?}");
    });
}
