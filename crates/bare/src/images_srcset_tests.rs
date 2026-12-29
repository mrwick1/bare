//! `srcset`, `sizes` and `<source media>` (`images.rs`, `bare_css::source_size`): the file that an `<img>` loads, and its size on the page. The window is
//! 400 by 300 and the screen has one pixel for each CSS pixel. The same pages gave the same answers in Chrome.

use crate::browser_fetch_tests::big;
use crate::images_lazy_tests::{eval, open, png_of, settle};
use crate::page::Page;

fn files() -> Vec<(String, Vec<u8>)> {
    [100u32, 200, 400, 800].map(|w| (format!("{w}.png"), png_of(w, w / 2, [w as u8, 90, 0]))).into()
}

/// The file that the first `<img>` shows, its natural size and the size of its box.
fn shown(p: &mut Page) -> String {
    eval(p, "var i = document.images[0], r = i.getBoundingClientRect(); [i.currentSrc.split('/').pop(), i.naturalWidth, i.naturalHeight, r.width, r.height, i.complete].join()")
}

const SET: &str = "100.png 100w, 200.png 200w, 400.png 400w, 800.png 800w";

#[test]
fn the_file_and_the_box_of_a_picture() {
    big(|| {
        for (i, (html, want)) in [
            (format!("<img srcset='{SET}' src=800.png sizes=200px>"), "200.png,200,100,200,100,true"),
            (format!("<img srcset='{SET}' src=800.png>"), "400.png,400,200,400,200,true"),
            (format!("<img srcset='{SET}' src=800.png sizes='(min-width: 300px) 50px, 400px'>"), "100.png,50,25,50,25,true"),
            (format!("<img srcset='{SET}' sizes=150px style='width:80px;height:auto'>"), "200.png,150,75,80,40,true"),
            ("<img src=200.png srcset='400.png 2x'>".into(), "200.png,200,100,200,100,true"),
            ("<img srcset='400.png 2x'>".into(), "400.png,200,100,200,100,true"),
            ("<img src=800.png srcset=100.png>".into(), "100.png,100,50,100,50,true"),
            ("<picture><source media='(max-width: 300px)' srcset=100.png><source media='(min-width: 301px)' srcset=200.png><img src=800.png></picture>".into(), "200.png,200,100,200,100,true"),
            ("<picture><source type=image/avif srcset=100.png><source srcset=''><img src=400.png></picture>".into(), "400.png,400,200,400,200,true"),
            ("<img srcset='200.png 200w' sizes=0>".into(), "200.png,0,0,0,0,true"),
            ("<img src=200.png srcset='  '>".into(), "200.png,200,100,200,100,true"),
        ]
        .into_iter()
        .enumerate()
        {
            let mut p = open(&format!("srcset-{i}"), &files(), &format!("<body style='margin:0'>{html}"));
            assert_eq!(shown(&mut p), want, "{html}");
        }
    });
}

#[test]
fn one_file_at_two_densities() {
    big(|| {
        let mut p = open("srcset-twice", &files(), "<body style='margin:0'><img srcset=400.png><img srcset='400.png 2x'><img srcset='400.png 4x'>");
        assert_eq!(eval(&mut p, "[...document.images].map(i => i.naturalWidth).join()"), "400,200,100");
        assert_eq!(p.images.done, 1, "one download");
        eval(&mut p, "document.images[0].srcset = '400.png 2x'; 0");
        settle(&mut p);
        assert_eq!(eval(&mut p, "[...document.images].map(i => i.naturalWidth + ':' + i.getBoundingClientRect().width).join()"), "200:200,200:200,100:100");
    });
}

#[test]
fn a_script_that_sets_srcset_loads_the_file() {
    big(|| {
        let mut p = open("srcset-set", &files(), "<body style='margin:0'><img id=a><img id=b src=100.png>");
        eval(&mut p, &format!("a.setAttribute('sizes', '200px'); a.setAttribute('srcset', '{SET}'); b.srcset = '200.png'; 0"));
        settle(&mut p);
        assert_eq!(shown(&mut p), "200.png,200,100,200,100,true");
        assert_eq!(eval(&mut p, "b.naturalWidth"), "200");
        eval(&mut p, "a.sizes = '400px'; 0");
        settle(&mut p);
        assert_eq!(shown(&mut p), "400.png,400,200,400,200,true");
    });
}

#[test]
fn the_picture_of_a_dense_file_is_drawn_in_its_box() {
    big(|| {
        let mut p = open("srcset-paint", &files(), "<body style='margin:0'><img srcset='400.png 2x' style='display:block'>");
        let shot = p.capture();
        let at = |x: usize, y: usize| shot.pixels[y * 400 + x] & 0x00ff_ffff;
        // 400 as a byte is 144.
        assert_eq!((at(5, 5), at(195, 95), at(205, 5), at(5, 105)), (0x905a00, 0x905a00, 0xffffff, 0xffffff));
    });
}
