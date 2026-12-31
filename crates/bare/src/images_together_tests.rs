//! A page asks for many pictures at once. One HTTP/1.1 server gets at most four of them, so that its other files still come.
use crate::browser_session::SessionConfig;
use crate::images_lazy_tests::eval;
use crate::page::Page;
use crate::resources::test_server::{serve, Reply};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::Arc;
use std::time::{Duration, Instant};

const LIMIT: Duration = Duration::from_secs(10);

/// The requests for pictures that the servers hold.
#[derive(Default)]
struct Held {
    now: AtomicUsize,
    most: AtomicUsize,
    open: AtomicBool,
}

impl Held {
    /// Answer when the test opens it, or when `all` requests are held.
    fn picture(&self, all: usize) -> Reply {
        let n = self.now.fetch_add(1, SeqCst) + 1;
        self.most.fetch_max(n, SeqCst);
        if n >= all {
            self.open.store(true, SeqCst);
        }
        let end = Instant::now() + LIMIT;
        while !self.open.load(SeqCst) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(1));
        }
        self.now.fetch_sub(1, SeqCst);
        Reply::new(200, Some("image/svg+xml"), "<svg xmlns='http://www.w3.org/2000/svg' width='7' height='5'/>")
    }
}

fn big(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap();
}

/// Ticks until `done`.
fn until(p: &mut Page, what: &str, mut done: impl FnMut(&mut Page) -> bool) {
    let end = Instant::now() + LIMIT;
    while !done(p) {
        assert!(Instant::now() < end, "{what}");
        p.tick();
        p.images_pending();
        std::thread::sleep(Duration::from_millis(2));
    }
}

const LOADED: &str = "[...document.images].filter(i => i.naturalWidth == 7).length";

#[test]
fn pictures_of_many_servers_load_together() {
    big(|| {
        let held = Arc::new(Held::default());
        let servers: Vec<_> = (0..5).map(|_| (held.clone(), 20)).map(|(h, all)| serve(move |_| h.picture(all))).collect();
        let html: String = (0..20).map(|i| format!("<img src={}>", servers[i % 5].url(&format!("/{i}.svg")))).collect();
        let s = serve(move |path| if path == "/" { Reply::new(200, Some("text/html"), html.clone()) } else { Reply::new(404, None, "") });
        let mut p = Page::open_cfg(SessionConfig::new(&s.url("/")), (400, 300)).unwrap();
        until(&mut p, "the document did not come", |p| p.browser().is_some());
        until(&mut p, "the pictures did not load", |p| eval(p, LOADED) == "20");
        assert_eq!(held.most.load(SeqCst), 20);
    });
}

#[test]
fn many_pictures_of_one_server_do_not_hold_its_other_files() {
    big(|| {
        let held = Arc::new(Held::default());
        let h = held.clone();
        let html = format!("<script>var got = ''</script>{}", (0..20).map(|i| format!("<img src=/{i}.svg>")).collect::<String>());
        let s = serve(move |path| match path {
            "/" => Reply::new(200, Some("text/html"), html.clone()),
            "/data" => Reply::new(200, Some("text/plain"), "yes"),
            _ => h.picture(usize::MAX),
        });
        let mut p = Page::open_cfg(SessionConfig::new(&s.url("/")), (400, 300)).unwrap();
        until(&mut p, "the document did not come", |p| p.browser().is_some());
        until(&mut p, "the pictures were not asked for", |_| held.now.load(SeqCst) == 4);
        eval(&mut p, "fetch('/data').then(r => r.text()).then(t => got = t); 0");
        until(&mut p, "the data waits for the pictures", |p| eval(p, "got") == "yes");
        assert_eq!(held.most.load(SeqCst), 4);
        held.open.store(true, SeqCst);
        until(&mut p, "the pictures did not load", |p| eval(p, LOADED) == "20");
        assert!(held.most.load(SeqCst) <= 4);
    });
}
