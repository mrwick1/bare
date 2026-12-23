//! An `import()` that an agent `eval` starts on a loaded page. Before the fix nothing answered the request: no task of the page
//! was due, so the page loop never ran, and the promise stayed pending until the eval timed out.

mod common;

use bare_drive::run::{Options, Redactor, Session};
use bare_drive::steps::parse;
use std::collections::HashMap;
use std::time::Duration;

fn route(_: &str, path: &str, _: &str, _: Option<&str>) -> (u16, &'static str, Vec<u8>) {
    match path {
        "/m.js" => (200, "text/javascript", b"export const x = 41;".to_vec()),
        _ => (200, "text/html", b"<!doctype html><title>page</title><p>hi</p>".to_vec()),
    }
}

#[test]
fn eval_import_of_a_module_settles() {
    let origin = common::serve_route(route);
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let opt = Options { size: (800, 600), timeout: Duration::from_secs(5), out: None, window: false, progress: false };
            let mut red = Redactor::default();
            let mut s = Session::new(&opt);
            let vars = HashMap::from([("ORIGIN".to_string(), origin)]);
            for st in parse("open ${ORIGIN}/", &vars).unwrap() {
                assert!(s.step(&st, &opt, &mut red));
            }
            assert_eq!(s.eval("(await import('/m.js')).x + 1".into()).unwrap(), "42");
            assert_eq!(s.eval("import('data:text/javascript,export default 7').then(m => m.default)".into()).unwrap(), "7");
        })
        .unwrap()
        .join()
        .unwrap();
}
