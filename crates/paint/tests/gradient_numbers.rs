//! The colors of gradients, with the pixels of Chrome 159: the place, the color and the pattern in the steps of Skia.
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
fn lines_at_an_angle() {
    let html = "<a style='left:0px;top:0px;width:1280px;height:300px;background:linear-gradient(33deg,#123,#456 30%,#afe)'></a><a style='left:0px;top:150px;width:1280px;height:300px;background:linear-gradient(103deg,rgba(188,193,205,.3),#fff)'></a>";
    check(html, &[
        (80, 53, "3e4f60 3e4f60 3e4f60 3e4f60 3e4f60 3e4f60 3f5061 3f5061 3f5061 3f5061 3f5061 3f5061 3f5061 3f5061 3f5061 3f5061 3f5061 3f5061 405162 405162 405162 405162 405162 405162 405162 405162 415263 415263 415263 415263 415263 415263 415263 415263 415263 415263 415263 415263 425364 425364"),
        (160, 111, "3d4e5f 3d4e5f 3d4e5f 3d4e5f 3e4f60 3d4e5f 3e4f60 3e4f60 3e4f60 3e4f60 3e4f60 3e4f60 3e4f60 3e4f60 3e4f60 3e4f60 3f5061 3f5061 3f5061 3f5061 3f5061 3f5061 3f5061 3f5061 3f5061 3f5061 405162 3f5061 405162 405162 405162 405162 405162 405162 405162 405162 415263 405162 415263 415263"),
        (480, 182, "a3afb7 a5b1b9 a4b0b8 a5b1b9 a4b0b8 a5b1b9 a4b0b8 a6b2ba a5b1b9 a6b2ba a5b1b9 a6b2ba a5b1b9 a6b3ba a5b2ba a7b3bb a6b2ba a7b3bb a6b2ba a7b3bb a6b3ba a8b4bb a7b3bb a8b4bb a7b3bb a8b4bc a7b4bb a8b5bc a8b4bb a8b5bc a8b4bb a9b5bd a8b4bc a9b5bd a8b5bc a9b6bd a8b5bc aab6bd a9b5bc aab6be"),
    ]);
}

#[test]
fn circles_and_ellipses() {
    let html = "<a style='left:0px;top:0px;width:1280px;height:300px;background:radial-gradient(circle at 30% 20%,#fa0,#0af 70%,#fff)'></a><a style='left:0px;top:150px;width:1280px;height:60px;background:radial-gradient(#fff,#fde 50%,#248)'></a>";
    check(html, &[
        (0, 145, "65aa9a 65aa9a 66aa9a 66aa99 66aa99 66aa98 67aa98 67aa98 68aa97 68aa97 69aa97 69aa96 69aa96 69aa95 6aaa95 6aaa95 6baa94 6baa94 6caa94 6caa93 6caa93 6daa92 6daa92 6daa91 6eaa91 6eaa90 6faa91 6faa90 6faa90 70aa8f 70aa8f 71aa8e 71aa8e 71aa8d 72aa8e 72aa8d 73aa8d 73aa8c 73aa8c 74aa8b"),
        (0, 287, "50aaaf 50aaaf 51aaaf 51aaae 51aaae 51aaad 52aaad 52aaad 53aaac 53aaac 53aaac 54aaab 54aaab 54aaab 55aaab 55aaaa 55aaaa 55aaa9 56aaa9 56aaa9 57aaa8 57aaa8 57aaa8 58aaa7 58aaa7 58aaa7 59aaa7 59aaa6 59aaa6 59aaa5 5aaaa5 5aaaa5 5baaa4 5baaa4 5baaa4 5baaa3 5caaa3 5caaa3 5daaa3 5daaa2"),
        (160, 157, "9191bb 9191bb 9291bc 9291bc 9292bc 9292bc 9392bc 9392bc 9393bc 9493bc 9493bd 9493bd 9593bd 9593bd 9694be 9694bd 9694be 9694be 9795be 9795be 9895be 9895be 9896bf 9896bf 9996bf 9996bf 9a97bf 9a97bf 9a97bf 9a97bf 9b98c0 9b98c0 9c98c0 9c98c0 9c99c1 9d99c1 9d99c1 9d99c1 9e9ac1 9e9ac1"),
        (560, 163, "ffe4f2 ffe4f1 ffe4f2 ffe4f1 ffe4f2 ffe4f1 ffe4f2 ffe4f1 ffe4f2 ffe4f1 ffe4f2 ffe4f1 ffe4f2 ffe4f1 ffe4f2 ffe4f1 ffe4f2 ffe4f2 ffe4f2 ffe4f1 ffe4f2 ffe4f1 ffe4f2 ffe4f1 ffe4f2 ffe4f2 ffe4f2 ffe4f1 ffe4f2 ffe4f2 ffe4f2 ffe4f1 ffe4f2 ffe4f2 ffe4f2 ffe4f2 ffe4f2 ffe4f2 ffe4f2 ffe4f2"),
    ]);
}

#[test]
fn turns() {
    let html = "<a style='left:0px;top:0px;width:1265px;height:1035px;background:conic-gradient(from 90deg at -10% 100%,#bcc1cd 0deg,#bcc1cd 90deg,#fff 360deg)'></a>";
    check(html, &[
        (160, 19, "edeef1 eceef1 edeef1 eceef1 edeef1 edeef1 edeef1 edeef1 edeef1 edeef1 edeef1 edeef1 edeef2 edeef1 edeef2 edeef1 edeef2 edeef1 edeef2 edeef1 edeef2 edeef1 edeef2 edeef1 edeef2 edeef1 edeef2 edeef1 edeef2 edeef1 edeef2 edeef1 edeef2 edeef1 edeef2 edeef1 edeff2 edeef2 edeff2 edeef1"),
        (160, 135, "edeff2 edeef2 edeff2 edeef1 edeff2 edeef2 edeff2 edeef2 edeff2 edeef2 edeff2 edeef2 edeff2 edeef2 edeff2 edeef2 edeff2 edeff2 edeff2 edeff2 edeff2 edeff2 edeff2 edeff2 eeeff2 edeff2 eeeff2 edeff2 eeeff2 edeff2 eeeff2 edeff2 eeeff2 edeff2 eeeff2 edeff2 eeeff2 edeff2 eeeff2 edeff2"),
        (240, 178, "eeeff2 eff0f3 eeeff2 eff0f3 eeeff2 eff0f3 eeeff2 eff0f3 eeeff2 eff0f3 eeeff2 eff0f3 eeeff2 eff0f3 eeeff2 eff0f3 eeeff2 eff0f3 eef0f2 eff0f3 eef0f2 eff0f3 eef0f2 eff0f3 eef0f2 eff0f3 eef0f3 eff0f3 eef0f3 eff0f3 eef0f3 eff0f3 eef0f3 eff0f3 eff0f3 eff1f3 eff0f3 eff1f3 eff0f3 eff1f3"),
        (480, 222, "f1f2f5 f2f3f6 f1f2f5 f2f3f6 f1f2f5 f2f3f6 f2f2f5 f2f3f6 f1f2f5 f2f3f6 f2f3f5 f2f3f6 f2f2f5 f2f3f6 f2f3f5 f2f3f6 f2f3f5 f2f3f6 f2f3f5 f2f3f6 f2f3f5 f2f3f6 f2f3f5 f2f3f6 f2f3f5 f2f3f6 f2f3f5 f2f3f6 f2f3f5 f3f3f6 f2f3f5 f2f3f6 f2f3f5 f3f4f6 f2f3f5 f3f3f6 f2f3f5 f3f4f6 f2f3f5 f3f4f6"),
        (560, 90, "f1f2f5 f2f3f5 f1f2f5 f2f3f5 f1f2f5 f2f3f5 f1f2f5 f2f3f5 f1f2f5 f2f3f6 f1f2f5 f2f3f5 f1f2f5 f2f3f5 f1f2f5 f2f3f5 f1f2f5 f2f3f6 f1f2f5 f2f3f6 f1f2f5 f2f3f6 f1f2f5 f2f3f5 f2f3f5 f2f3f6 f1f2f5 f2f3f6 f2f2f5 f2f3f6 f1f2f5 f2f3f6 f2f3f5 f2f3f6 f2f3f5 f2f3f6 f2f3f5 f2f3f6 f2f3f5 f2f3f6"),
    ]);
}
