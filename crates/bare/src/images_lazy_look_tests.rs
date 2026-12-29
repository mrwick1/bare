//! `<img loading="lazy">` (`images.rs`): a script that moves a picture into the window, with no scroll and no new element, makes it load.

use crate::browser_doc_file_tests::{shared_root, url_of};
use crate::browser_fetch_tests::big;
use crate::browser_session::SessionConfig;
use crate::images_lazy_tests::{eval, open, png_of};
use crate::page::Page;
use std::time::{Duration, Instant};

/// Run the page as a session does, until the picture `i` loaded.
fn loads(p: &mut Page, limit: Duration) -> bool {
    let end = Instant::now() + limit;
    while Instant::now() < end {
        let (ran, next) = p.tick();
        if eval(p, "i.naturalWidth") == "60" {
            return true;
        }
        if !ran {
            p.nap(next, Duration::from_secs(1), Duration::from_secs(1));
        }
    }
    false
}

const FAR: &str = "<body style='margin:0'><div id=gap style='height:5000px'></div><img id=i src=a.png loading=lazy>";

#[test]
fn a_script_that_moves_a_lazy_picture_into_the_window_loads_it() {
    big(|| {
        let files = [("a.png".to_string(), png_of(60, 40, [0, 200, 0]))];
        for (n, js) in ["gap.remove()", "gap.style.height = '10px'", "document.head.append(Object.assign(document.createElement('style'), { textContent: '#gap { display: none }' }))"].iter().enumerate() {
            let mut p = open(&format!("lazy-look{n}"), &files, FAR);
            assert_eq!(eval(&mut p, "i.naturalWidth"), "0");
            eval(&mut p, &format!("setTimeout(() => {{ {js} }}, 20); 0"));
            assert!(loads(&mut p, Duration::from_secs(3)), "{js}");
        }
    });
}

#[test]
fn a_lazy_picture_in_the_window_does_not_wait_for_a_slow_load_event() {
    big(|| {
        // The server takes the connection and never answers, so the `load` event does not come.
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let dir = shared_root().join("lazy-look-load");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.png"), png_of(60, 40, [0, 200, 0])).unwrap();
        let html = format!("<img id=i src=a.png loading=lazy><script async src='http://{}/x.js'></script>", server.local_addr().unwrap());
        std::fs::write(dir.join("index.html"), html).unwrap();
        let mut p = Page::open_cfg(SessionConfig::new(&url_of(&dir.join("index.html"))), (400, 300)).unwrap();
        let _ = p.wait_load(Duration::from_millis(100));
        assert!(loads(&mut p, Duration::from_secs(3)));
        assert_eq!(eval(&mut p, "document.readyState"), "interactive");
    });
}

#[test]
fn a_page_that_changes_all_the_time_gets_few_looks() {
    big(|| {
        let files = [("a.png".to_string(), png_of(60, 40, [0, 200, 0]))];
        let mut p = open("lazy-look-busy", &files, FAR);
        eval(&mut p, "var k = 0; setInterval(() => { gap.style.height = 5000 + ++k + 'px' }, 5); 0");
        let made = p.epoch;
        assert!(!loads(&mut p, Duration::from_secs(1)));
        assert!(p.epoch - made <= 5, "{} frames in 1 s", p.epoch - made);
    });
}

#[test]
fn a_page_that_is_never_idle_loads_the_pictures_in_the_window() {
    big(|| {
        let files = [("a.png".to_string(), png_of(60, 40, [0, 200, 0]))];
        let mut p = open("lazy-look-never-idle", &files, FAR);
        eval(&mut p, "var c = new MessageChannel(); c.port1.onmessage = () => c.port2.postMessage(0); c.port2.postMessage(0); gap.remove(); 0");
        assert!(loads(&mut p, Duration::from_secs(3)));
    });
}
