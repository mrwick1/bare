//! Tests of the size cap of one module script under the default page limits. A Vite dev server serves a pre-bundled dependency as one
//! file: the icon package of a large app is 16.8 MB. The page must run it, as Chrome does.

use crate::eng_new::Peek;
use crate::browser::*;
use crate::browser_fetch::FetchLimits;
use crate::browser_loader::*;
use crate::resources::test_server::{Reply, serve};
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;
use bare_net::http::Client;

/// The size of the dependency in the report: over 16 MiB.
const SIZE: usize = 16_799_415;

#[test]
fn a_module_of_16_8_mb_loads_and_runs_under_the_default_limits() {
    std::thread::Builder::new().stack_size(64 << 20).spawn(|| {
        let srv = serve(|path| match path {
            "/big.js" => {
                let head = b"export const big = 'ok';\n";
                let mut text = vec![b' '; SIZE];
                text[..head.len()].copy_from_slice(head);
                Reply::js(text)
            }
            _ => Reply::new(404, Some("text/plain"), "no"),
        });
        let html = "<body><script>var log = 'none'</script><script type=module>import { big } from '/big.js'; log = big;</script>";
        let mut b = Browser::new(tree::parse(html), BrowserLimits::default(), EvalLimits::default(), HeapLimits::default()).expect("browser");
        b.use_virtual_clock();
        let r = b.run_page(PageConfig { url: srv.url("/page.html"), client: Client::new(), limits: PageLimits::default(), fetch: Some((Client::new(), FetchLimits::default())) });
        let v = b.run_script("log").unwrap();
        assert_eq!(b.it.display(v), "ok", "diagnostics: {:?}", r.diagnostics);
        assert_eq!(r.load_errors, 0);
    }).unwrap().join().unwrap();
}
