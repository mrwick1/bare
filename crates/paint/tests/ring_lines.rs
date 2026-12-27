//! Round borders and rings, with the pixels of Chrome 159. It works out the outline of a line at its place on the page, and fills it in raster tiles.
use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_html::tree::parse;

/// Rows of pixels, as (x, y, colors): `rrggbb`, or two digits for a gray one.
fn check(html: &str, chrome: &[(u32, u32, &str)]) {
    let mut doc = parse(&format!("<!doctype html><style>body{{margin:0}}a,svg{{position:absolute;box-sizing:border-box}}</style>{html}"));
    let view = (640.0, 300.0);
    let mut rules = RuleSet::new(view);
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    for source in bare_css::cascade::sources(&doc, view) {
        if let Source::Inline(text) = source {
            rules.add(&mut doc, &text, Origin::Author);
        }
    }
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, view);
    let shot = bare_paint::capture(&doc, &styles, &layout, 640, 300);
    let hex = |v: u32| if v >> 8 == v & 0xffff { format!("{:02x}", v & 255) } else { format!("{v:06x}") };
    for &(x, y, want) in chrome {
        let got: Vec<String> = (0..want.split(' ').count() as u32).map(|i| hex(shot.pixel(x + i, y) & 0xff_ffff)).collect();
        assert_eq!(got.join(" "), want, "x {x}, y {y}");
    }
}

#[test]
fn the_place_on_the_page_changes_an_outline() {
    let html = "<a style='left:300px;top:20px;width:36px;height:37px;border:2px solid #1c1917;border-radius:8px'></a>";
    check(html, &[
        (300, 49, "312e2c 1c1917 e9 ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff e8 1c1917 312e2c"),
        (300, 50, "5c5958 1c1917 bebdbc ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff bcbbba 1c1917 5d5b5a"),
        (300, 52, "e2 211e1c 1c1917 c3c2c2 ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff b8b7b7 1c1917 23211f e3e3e2"),
        (300, 53, "ff 959392 1c1917 312e2c c2c1c1 ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff c0bfbf 2f2c2b 1c1917 989796 ff"),
    ]);
}

#[test]
fn a_circle_ends_a_bit_out_of_its_box() {
    let html = "<a style='left:188px;top:6px;width:16px;height:16px;border:2px solid #1c1917;border-radius:8px'></a><a style='left:6px;top:162px;width:32px;height:23px;border:2px solid #1c1917;border-radius:16px'></a>";
    check(html, &[
        (188, 15, "5c5958 1c1917 bebdbc ff ff ff ff ff ff ff ff ff ff bcbbba 1c1917 5d5b5a"),
        (188, 17, "e2e2e1 211e1c 1c1917 c3c2c2 ff ff ff ff ff ff ff ff b8b7b7 1c1917 24211f e3e3e2"),
        (188, 18, "ff 959392 1c1917 312e2c c2c1c1 ff ff ff ff ff ff c0bfbf 2f2c2b 1c1917 989796 ff"),
        (191, 21, "ff cccbcb 767573 53504f 2b2826 2c2a28 53504f 777574 cecdcd ff"),
        (12, 162, "ff b2b1b0 797776 4e4c4a 33302e 1c1917 1c1917 1c1917 1c1917 1c1917 1c1917 1c1917 1c1917 1c1917 1c1917 34312f 4e4c4a 7a7877 b2b1b0 ff"),
        (9, 164, "ff 807e7d 1c1917 1c1917 2f2c2b 72706f a09f9e cfcfce ff ff ff ff ff ff ff ff ff ff cfcecd a09f9e 716f6e 2e2b2a 1c1917 1c1917 848281 ff"),
        (6, 173, "1c1917 1c1917 ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff f5 1c1917 1c1917"),
        (10, 183, "ff 9b9a99 2c2a28 1c1917 1c1917 1c1917 1c1917 1c1917 1c1917 1c1917 1c1917 1c1917 1c1917 1c1917 1c1917 1c1917 1c1917 1c1917 1c1917 1c1917 1c1917 2e2b2a 9e9d9c ff"),
    ]);
}

#[test]
fn a_tile_does_not_know_the_edges_of_the_next_one() {
    let html = "<a style='left:237px;top:20px;width:67px;height:32px;border:2px solid #1c1917;border-radius:10px'></a><a style='left:239px;top:80px;width:32px;height:32px;border:3px solid #1c1917;border-radius:50%'></a>";
    check(html, &[
        (238, 23, "ff a09f9e 1c1917 221f1d 969594 fd ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff fd 959392 221f1d 1c1917 a2a1a0 ff"),
        (243, 108, "ff ef 53504f 1c1917 1c1917 1c1917 1c1917 3e3c3a 858483 c5c4c3 dedddd f5 f3 dddcdc c5c4c3 848281 3d3b39 1c1917 1c1917 1c1917 1c1917 545150 f0 ff"),
        (244, 109, "ff fc a3a2a1 2d2b29 1c1917 1c1917 1c1917 1c1917 1c1917 1c1917 1c1917 1c1917 1c1917 1c1917 1c1917 1c1917 1c1917 1c1917 2e2b2a a4a3a2 fd ff"),
        (246, 110, "ff f0 7d7c7b 252221 1c1917 1c1917 1c1917 1c1917 1c1917 1c1917 1c1917 1c1917 1c1917 1c1917 272422 817f7e f2 ff"),
        (248, 111, "ff f9 b9b8b8 696766 464442 343230 23201e 24211f 353331 474543 6b6968 b9b8b8 fa ff"),
    ]);
}

#[test]
fn a_line_of_one_pixel_between_pixels() {
    let html = "<a style='left:60px;top:20px;width:27px;height:22px;border:1px solid #1c1917;border-radius:8px;transform:translate(.5px,.5px)'></a>";
    check(html, &[
        (63, 21, "ff d1d1d0 5e5c5a 373433 625f5e 9b9998 8d8b8a 8d8b8a 8d8b8a 8d8b8a 8d8b8a 8d8b8a 8d8b8a 8d8b8a 8d8b8a 8d8b8a 9b9a98 625f5e 363332 5f5d5c d4d3d3 ff"),
        (60, 28, "9c9b9a 9b9a98 ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff 9c9a99 9c9a98 ff"),
        (63, 41, "ff d5d4d4 615e5d 343230 615f5d 9c9a99 8e8c8b 8e8c8b 8e8c8b 8e8c8b 8e8c8b 8e8c8b 8e8c8b 8e8c8b 8e8c8b 8e8c8b 9d9b99 605e5c 33312f 615e5d d7 ff"),
        (65, 42, "ff e6e5e5 b9b8b8 9c9a99 8d8b8a 8d8b8a 8d8b8a 8d8b8a 8d8b8a 8d8b8a 8d8b8a 8d8b8a 8d8b8a 8d8b8a 9b9998 bab9b9 e7e6e6 ff"),
    ]);
}

#[test]
fn a_shadow_that_is_a_ring() {
    let html = "<a style='left:20px;top:20px;width:29px;height:29px;border-radius:50%;box-shadow:0 0 0 1px #1c1917'></a><a style='left:237px;top:80px;width:40px;height:40px;border-radius:50%;box-shadow:0 0 0 1px #1c1917'></a>";
    check(html, &[
        (28, 19, "ff e9 9e9d9c 5a5856 403d3c 2d2b29 1c1917 2d2b29 403d3c 5a5856 9f9e9d e9 ff"),
        (26, 20, "ff c9c8c8 5d5b5a 3f3d3b 7e7d7c bbbab9 d7 eb ff eb d7 bab9b9 7d7c7b 3d3b39 5d5b5a c9c8c8 ff"),
        (28, 49, "ff c5c4c3 898786 565453 403d3c 2d2b29 1c1917 2d2b29 403d3c 585654 8c8a89 c8c8c7 ff"),
        (250, 79, "ff cac9c9 8e8d8c 6a6867 4a4746 363432 24211f 282523 44413f 5f5d5c 7b7978 a2a1a0 dcdbdb ff"),
        (247, 80, "ff c6c5c4 686665 2a2725 3c3937 838180 acabaa cecdcd e4e4e3 f7f6f6 f1 d3d2d2 b6b6b5 989796 686665 2c2927 34312f 6d6c6a c6c5c4 ff"),
        (247, 119, "ff c9c8c8 696766 2a2725 3c3937 838180 acabaa cecdcd ff ff f7 e9 dbdbda cbcaca 969594 4c4948 252221 666463 c9c8c8 ff"),
        (250, 120, "ff cac9c9 8e8d8c 6a6867 4a4746 1c1917 1c1917 1c1917 302d2b 3d3b39 4c4948 747271 bcbbba ff"),
    ]);
}
