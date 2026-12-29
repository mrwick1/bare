//! `<img loading="lazy">` (`images.rs`): a picture far from the window waits until it comes near, as in Chrome.

use crate::browser_fetch_tests::big;
use crate::images_lazy_tests::{eval, open, png_of, settle};
use crate::page::Page;

fn files() -> Vec<(String, Vec<u8>)> {
    [("a.png", 0), ("b.png", 90), ("c.png", 180)].map(|(n, c)| (n.to_string(), png_of(60, 40, [c, 200, 0]))).into()
}

/// The natural widths of the pictures of the page (0: not loaded), and `complete` of each.
fn state(p: &mut Page) -> String {
    eval(p, "[...document.images].map(i => i.naturalWidth + (i.complete ? '' : '?')).join()")
}

const ALL: &str = "<body style='margin:0'><script>var log = []</script><img src=a.png loading=lazy onload=log.push('a')><div id=gap style='height:3000px'></div>\
    <img id=b src=b.png loading=LAZY alt='a far picture' onload=log.push('b')><img id=c src=c.png onload=log.push('c')>";

#[test]
fn a_far_lazy_picture_waits_for_a_scroll() {
    big(|| {
        let mut p = open("loading-scroll", &files(), ALL);
        assert_eq!((state(&mut p).as_str(), p.images.done), ("60,0?,60", 2));
        assert!(!p.images_pending(), "a capture does not wait for it");
        // 1250 pixels below the window is near: the window is 300 tall, the picture is at 3040.
        eval(&mut p, "scrollTo(0, 1400); 0");
        settle(&mut p);
        assert_eq!(state(&mut p), "60,0?,60");
        eval(&mut p, "scrollTo(0, 1600); 0");
        settle(&mut p);
        assert_eq!((state(&mut p).as_str(), eval(&mut p, "log.sort().join()").as_str()), ("60,60,60", "a,b,c"));
    });
}

#[test]
fn a_tick_of_an_idle_page_loads_the_near_pictures() {
    big(|| {
        let mut p = open("loading-tick", &files(), ALL);
        eval(&mut p, "scrollTo(0, 2900); 0");
        for _ in 0..400 {
            p.tick();
            if state(&mut p) == "60,60,60" {
                return;
            }
            p.pause(std::time::Duration::from_millis(5));
        }
        panic!("{}", state(&mut p));
    });
}

#[test]
fn a_capture_after_a_late_scroll_waits_for_the_picture() {
    big(|| {
        let mut p = open("loading-late", &files(), ALL);
        // The time limit of the first pictures has passed.
        p.images.scanned_before(std::time::Duration::from_secs(60));
        eval(&mut p, "scrollTo(0, 2900); 0");
        p.touched();
        assert!(p.images_pending());
    });
}

#[test]
fn a_tall_capture_asks_for_the_pictures_that_it_shows() {
    big(|| {
        let mut p = open("loading-tall", &files(), ALL);
        assert!(!p.load_lazy(0.0, 2000.0));
        assert!(p.load_lazy(0.0, 8000.0));
        settle(&mut p);
        assert_eq!(state(&mut p), "60,60,60");
    });
}

#[test]
fn a_picture_that_stops_being_lazy_loads_now() {
    big(|| {
        for (i, js) in ["b.loading = 'eager'; 0", "b.setAttribute('loading', 'eager'); 0", "b.loading = 'eager'; b.src = 'a.png'; 0"].iter().enumerate() {
            let mut p = open(&format!("loading-eager{i}"), &files(), ALL);
            eval(&mut p, js);
            settle(&mut p);
            assert_eq!(state(&mut p), "60,60,60", "{js}");
            assert_eq!(eval(&mut p, "log.filter(x => x == 'b').length"), "1");
        }
    });
}

#[test]
fn a_lazy_picture_that_is_not_shown_waits_until_it_is() {
    big(|| {
        let html = "<body style='margin:0'><div id=box style='display:none'><img src=a.png loading=lazy></div><script>var d = new Image(); d.loading = 'lazy'; d.src = 'b.png';</script>";
        let mut p = open("loading-hidden", &files(), html);
        assert_eq!((state(&mut p).as_str(), eval(&mut p, "d.naturalWidth + ',' + d.complete").as_str()), ("0?", "0,false"));
        eval(&mut p, "box.style.display = 'block'; document.body.append(d); 0");
        p.touched();
        assert!(p.images_pending());
        settle(&mut p);
        assert_eq!(state(&mut p), "60,60");
    });
}

#[test]
fn a_change_of_the_layout_or_a_new_element_brings_a_picture_near() {
    big(|| {
        let mut p = open("loading-move", &files(), ALL);
        eval(&mut p, "gap.style.height = '10px'; 0");
        p.touched();
        assert!(p.images_pending());
        settle(&mut p);
        assert_eq!(state(&mut p), "60,60,60");
        eval(&mut p, "document.body.insertAdjacentHTML('beforeend', '<div style=height:5000px></div><img src=b.png?2 loading=lazy>'); 0");
        settle(&mut p);
        assert_eq!(state(&mut p), "60,60,60,0?");
        eval(&mut p, "document.body.insertAdjacentHTML('afterbegin', '<img src=b.png?3 loading=lazy>'); 0");
        settle(&mut p);
        assert_eq!(state(&mut p), "60,60,60,60,0?");
    });
}

#[test]
fn a_capture_right_after_a_new_lazy_picture_waits_for_it() {
    big(|| {
        let mut p = open("loading-new", &files(), ALL);
        eval(&mut p, "document.body.insertAdjacentHTML('afterbegin', '<img src=b.png?4 loading=lazy>'); 0");
        assert!(p.images_pending());
    });
}
