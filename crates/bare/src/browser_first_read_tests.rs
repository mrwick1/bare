//! The first read of the styles or sizes of a page that only drew frames until now starts from the styles of the window frame.

use crate::browser_kept_read_tests::rows;
use crate::browser_layout_damage_tests::*;
use crate::page::Page;

fn computes(p: &mut Page) -> u64 {
    p.browser().unwrap().computed_stats().computes
}

#[test]
fn the_first_read_after_frames_makes_no_cascade_of_the_page() {
    let mut p = rows(200, ".on { color: red; height: 40px }");
    p.frame_now();
    let first = computes(&mut p);
    for e in ["r3.className = 'on'", "r4.firstChild.nodeValue = 'new'"] {
        js(&mut p, &format!("(function () {{ {e} }})()"));
        p.touched();
        p.frame_now();
    }
    js(&mut p, "r5.className = 'on'");
    assert_eq!(js(&mut p, "[r3.offsetHeight, r5.offsetHeight, r9.offsetTop > 80, getComputedStyle(r5).color].join()"), "40,40,true,rgb(255, 0, 0)");
    assert_eq!(computes(&mut p), first);
    // The frame and the reads keep their own styles from here on.
    js(&mut p, "r6.className = 'on', r3.className = ''");
    p.touched();
    p.frame_now();
    assert_eq!(js(&mut p, "[r3.offsetHeight === r9.offsetHeight, r6.offsetHeight, getComputedStyle(r3).color].join()"), "true,40,rgb(0, 0, 0)");
    assert_eq!(computes(&mut p), first);
}

/// Random edits with frames between, then the first read: it must give what a page with a new cascade gives.
#[test]
fn a_first_read_after_random_edits_and_frames_is_right() {
    let mut saved = 0;
    for seed in 0..60 {
        let css = if seed % 4 == 0 { format!("{HAS}{FIRST_LINE}") } else { String::new() };
        let (mut kept, mut twin) = (lib_page(&css), lib_page(&css));
        let mut next = rng(seed + 1);
        kept.frame_now();
        twin.frame_now();
        for _ in 0..1 + seed % 5 {
            let (op, i, k) = (next(KINDS), next(1000), next(1000));
            for p in [&mut kept, &mut twin] {
                edit(p, op, i, k);
                p.touched();
                p.frame_now();
            }
        }
        let (op, i, k) = (next(KINDS), next(1000), next(1000));
        edit(&mut kept, op, i, k);
        edit(&mut twin, op, i, k);
        fresh(&mut twin);
        let (a, b) = (computes(&mut kept), computes(&mut twin));
        same(&mut kept, &mut twin, &format!("seed {seed}"));
        saved += u64::from(computes(&mut kept) - a < computes(&mut twin) - b);
    }
    assert!(saved > 20, "{saved} of 60 first reads made fewer cascades");
}
