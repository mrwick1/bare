//! An async script runs when it is in, also while the parser waits for another script, and it does not wait for a slower async script.

use crate::browser_session::SessionConfig;
use crate::eng_new::Peek;
use crate::page::Page;
use crate::resources::test_server::{Reply, serve};
use std::time::Duration;

const PAGE: &str = "<!DOCTYPE html><title>t</title><script>window.log = []</script><script defer src=/defer.js></script><script async src=/late.js></script><script async src=/soon.js></script>";

#[test]
fn async_scripts_run_in_the_order_of_arrival() {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let slow = |ms, name: &str| {
                std::thread::sleep(Duration::from_millis(ms));
                Reply::js(format!("log.push('{name}')"))
            };
            let server = serve(move |path| match path {
                "/defer.js" => slow(1500, "defer"),
                "/late.js" => slow(3000, "late"),
                "/soon.js" => slow(1, "soon"),
                _ => Reply::new(200, Some("text/html"), PAGE),
            });
            let mut p = Page::open_cfg(SessionConfig::new(&server.url("/")), (800, 600)).unwrap();
            p.wait_load(Duration::from_secs(20)).unwrap();
            let b = p.browser().unwrap();
            let v = b.run_script("String(log)").unwrap();
            assert_eq!(b.it.display(v), "soon,defer,late");
        })
        .unwrap()
        .join()
        .unwrap();
}
