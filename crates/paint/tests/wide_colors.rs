//! Colors outside sRGB, with the pixels of Chrome 159. An opaque one is cut to bytes, a see-through one keeps its floats.
use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_html::tree::parse;

/// Rows of pixels, as (x, y, colors): `rrggbb`, or two digits for a gray one.
fn check(html: &str, chrome: &[(u32, u32, &str)]) {
    let mut doc = parse(&format!("<!doctype html><style>body{{margin:0}}a,b,svg{{position:absolute;box-sizing:border-box}}</style>{html}"));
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
fn boxes_and_rings() {
    let html = "<a style='left:10px;top:10px;width:50px;height:50px;border-radius:20px;background:oklch(62.3% .214 259.815)'></a><a style='left:10px;top:80px;width:44px;height:44px;border:3px solid oklch(62.3% .214 259.815);border-radius:9px'></a><a style='left:80px;top:10px;width:50px;height:50px;border-radius:20px;background:lab(48.5 77 61)'></a><a style='left:80px;top:80px;width:44px;height:44px;border:3px solid lab(48.5 77 61);border-radius:9px'></a><a style='left:150px;top:10px;width:50px;height:50px;border-radius:20px;background:color(display-p3 0 1 0/.6)'></a><a style='left:150px;top:80px;width:44px;height:44px;border:3px solid color(display-p3 0 1 0/.6);border-radius:9px'></a><a style='left:220px;top:10px;width:50px;height:50px;border-radius:20px;background:oklch(0.7 .15 30/.45)'></a><a style='left:220px;top:80px;width:44px;height:44px;border:3px solid oklch(0.7 .15 30/.45);border-radius:9px'></a>";
    check(html, &[
        (23, 10, "ff edf4ff b7d4ff 8bb9ff 6ea7ff 5397ff 3887ff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 3887ff 5397ff 6ea8ff 8bb9ff b7d4ff f0f6ff ff"),
        (16, 13, "ff eaf2ff 88b7ff 3384ff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 3384ff 89b8ff eef5ff ff"),
        (20, 58, "ff e7f1ff 84b5ff 3283ff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 3485ff 89b8ff e7f1ff ff"),
        (23, 59, "ff cfe2ff 88b7ff 5b9cff 4d94ff 3f8bff 3283ff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 3283ff 3f8bff 4c93ff 5b9cff 8cbaff d2e4ff ff"),
        (14, 80, "ff d8e8ff 9dc4ff 6fa8ff 3e8bff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 3e8bff 70a9ff 9ec4ff dae9ff ff"),
        (12, 81, "ff fafcff 8cbaff 2d80ff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2d80ff 8fbbff fafcff ff"),
        (12, 122, "ff fafcff 8ebbff 2d80ff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2e81ff 8fbbff fafcff ff"),
        (14, 123, "ff d9e8ff 9dc4ff 6fa8ff 418cff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 428dff 6fa8ff 9dc4ff dbe9ff ff"),
        (93, 10, "ff fdeaeb f6a9ad f1737a ee5058 eb303a e80f1b e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e80f1b eb303a ee5159 f1737a f6a9ad fdeded ff"),
        (86, 13, "ff fce6e7 f17077 e70915 e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e70915 f17178 fdebec ff"),
        (90, 58, "ff fce3e4 f16b72 e70814 e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e80b17 f17178 fce3e4 ff"),
        (93, 59, "ff f9c6c8 f17077 ec3a44 ea2933 e91823 e70814 e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e70814 e91823 ea2832 ec3a44 f2757c f9c9cb ff"),
        (84, 80, "ff fad1d3 f3898e ee525a e91722 e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e91722 ee535b f48a8f fad3d5 ff"),
        (80, 83, "ff fef7f7 ea2631 e7000c e7000c e7000c ef5c64 f7abaf fce7e8 ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff fce7e8 f7abaf ef5c64 e7000c e7000c e7000c ea2832 ff"),
        (81, 120, "ff eb2c36 e7000c e7000c e7000c ef5c64 f7acb0 fce9ea ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff fce2e3 f7aaae ef5c64 e7000c e7000c e7000c eb2e38 ff"),
        (84, 123, "ff fad2d4 f3898e ee525a e91a25 e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e91b26 ee525a f3898e fad4d6 ff"),
        (150, 46, "ff 7dff7d 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 7dff7d ff"),
        (151, 49, "ff adffad 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 adffad ff"),
        (153, 52, "ff adffad 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 adffad ff"),
        (163, 59, "ff ddffdd a9ffa9 89ff89 7fff7f 74ff74 6bff6b 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 6bff6b 74ff74 7eff7e 89ff89 acffac dfffdf ff"),
        (149, 85, "ff dcffdc 67ff67 66ff66 66ff66 dcffdc ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff d7ffd7 66ff66 66ff66 67ff67 dcffdc ff"),
        (150, 119, "ff b7ffb7 66ff66 66ff66 74ff74 d6ffd6 ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff d5ffd5 73ff73 66ff66 66ff66 b9ffb9 ff"),
        (152, 122, "ff fcfffc adffad 67ff67 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 68ff68 aeffae fcfffc ff"),
        (154, 123, "ff e4ffe4 b8ffb8 97ff97 76ff76 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 76ff76 97ff97 b8ffb8 e5ffe5 ff"),
    ]);
}

#[test]
fn text() {
    let html = "<b style='left:10px;top:80px;font:30px Noto Sans;color:oklch(62.3% .214 259.815)'>Text</b><b style='left:80px;top:80px;font:30px Noto Sans;color:lab(48.5 77 61)'>Text</b><b style='left:150px;top:80px;font:30px Noto Sans;color:color(display-p3 0 1 0/.6)'>Text</b><b style='left:220px;top:80px;font:30px Noto Sans;color:oklch(0.7 .15 30/.45)'>Text</b>";
    check(html, &[
        (15, 98, "ff fbfdff 2b7fff 2b7fff 69a5ff ff ff ff ff ff ff ff ff ff edf4ff 3987ff 2b7fff 3e8aff cce0ff ff ff ff c7ddff 3987ff 2b7fff 3786ff eef5ff ff ff ff f5f9ff 458fff 2b7fff 3686ff e8f1ff ff ff ff dbe9ff 3082ff 2b7fff 5b9cff fefeff ff ff ff ff 609fff 2b7fff 3d8aff ff"),
        (15, 109, "ff fbfdff 2b7fff 2b7fff 69a5ff ff ff ff ff ff ff ff ff ff f8fbff 4e94ff 2b7fff 2b7fff 74abff cfe2ff eaf2ff ff fefeff d9e8ff aeceff 77adff a7caff ff ff ff d3e4ff 2f81ff 2b7fff 5d9dff ff ff ff ff fafcff 4b92ff 2b7fff 3686ff e5efff ff ff ff ff abccff 2b7fff 2b7fff 69a4ff f3f8ff ff fcfdff e3eeff ff"),
        (15, 110, "ff fbfdff 2b7fff 2b7fff 69a5ff ff ff ff ff ff ff ff ff ff ff e6f0ff 4991ff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff a1c6ff ff ff f7faff 468fff 2b7fff 3686ff e8f1ff ff ff ff ff ff d5e6ff 2d80ff 2b7fff 579aff fefeff ff ff ff f7faff 4991ff 2b7fff 2b7fff 3183ff 5498ff 3183ff 6da7ff ff"),
        (15, 111, "ff fbfdff 2b7fff 2b7fff 69a5ff ff ff ff ff ff ff ff ff ff ff ff ebf3ff 70a9ff 2f81ff 2b7fff 2b7fff 2b7fff 2b7fff 2b7fff 3f8bff 78adff e1edff ff ff 7cb0ff 2b7fff 2b7fff b0cfff ff ff ff ff ff ff ff 8fbbff 2b7fff 2b7fff 96c0ff ff ff ff ff dfecff 4991ff 2b7fff 2b7fff 2b7fff 2b7fff 7aafff ff"),
        (85, 102, "ff fefbfb e7000c e7000c ee4f57 ff ff ff ff ff ff ff ff f2777d e7000c e7000c f06068 f27e84 f27e84 f27e84 f27e84 f27e84 f27e84 f27e84 eb2b35 e7000c e7000c fce6e7 ff ff ff ff ff fce6e7 e8111d e7000c e7000c e7000c ea2631 fef7f7 ff ff ff ff ff ff ff ed434c e7000c e91722 ff"),
        (85, 104, "ff fefbfb e7000c e7000c ee4f57 ff ff ff ff ff ff ff ff f1747b e7000c e7000c f16a71 f27e84 f27e84 f27e84 f27e84 f27e84 f27e84 f27e84 f27e84 f27e84 f27e84 fdecec ff ff ff ff ff ff ee4d56 e7000c e7000c e7000c f27b81 ff ff ff ff ff ff ff ff ed434c e7000c e91722 ff"),
        (85, 109, "ff fefbfb e7000c e7000c ee4f57 ff ff ff ff ff ff ff ff ff fef8f8 eb2d37 e7000c e7000c ef5b63 f9c8ca fce7e8 ff fe fad4d6 f6a0a4 f05f67 f5999e ff ff ff faccce e70410 e7000c ed4049 ff ff ff ff fef9f9 ea2933 e7000c e80e1a fce1e2 ff ff ff ff f59da1 e7000c e7000c ee4e56 fdf2f2 ff fefcfc fcdfe0 ff"),
        (85, 110, "ff fefbfb e7000c e7000c ee4f57 ff ff ff ff ff ff ff ff ff ff fce3e4 ea2731 e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c e7000c f49297 ff ff fef7f7 ea222d e7000c e80e1a fce5e6 ff ff ff ff ff facfd1 e7020e e7000c ec3842 fe ff ff ff fef7f7 ea2631 e7000c e7000c e70814 eb343e e70814 ee535b ff"),
        (149, 90, "ff c4ffc4 adffad adffad adffad adffad adffad adffad adffad adffad adffad adffad adffad adffad adffad adffad adffad e2ffe2 ff"),
        (155, 102, "ff fcfffc 66ff66 66ff66 91ff91 ff ff ff ff ff ff ff ff a9ffa9 66ff66 66ff66 9cff9c adffad adffad adffad adffad adffad adffad adffad 7dff7d 66ff66 66ff66 efffef ff ff ff ff ff efffef 6fff6f 66ff66 66ff66 66ff66 7aff7a fafffa ff ff ff ff ff ff ff 8bff8b 66ff66 73ff73 ff"),
        (155, 104, "ff fcfffc 66ff66 66ff66 91ff91 ff ff ff ff ff ff ff ff a7ffa7 66ff66 66ff66 a1ffa1 adffad adffad adffad adffad adffad adffad adffad adffad adffad adffad f2fff2 ff ff ff ff ff ff 91ff91 66ff66 66ff66 66ff66 acffac ff ff ff ff ff ff ff ff 8bff8b 66ff66 73ff73 ff"),
        (155, 110, "ff fcfffc 66ff66 66ff66 91ff91 ff ff ff ff ff ff ff ff ff ff ecffec 7bff7b 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 66ff66 b9ffb9 ff ff fafffa 79ff79 66ff66 6eff6e eeffee ff ff ff ff ff e0ffe0 67ff67 66ff66 85ff85 fefffe ff ff ff fafffa 7aff7a 66ff66 66ff66 6aff6a 82ff82 6aff6a 94ff94 ff"),
    ]);
}

#[test]
fn shadows_and_lines() {
    let html = "<a style='left:20px;top:20px;width:40px;height:40px;box-shadow:0 3px 9px oklch(62.3% .214 259.815)'></a><a style='left:20px;top:100px;width:40px;height:40px;border:1px solid oklch(62.3% .214 259.815)'></a><a style='left:90px;top:20px;width:40px;height:40px;box-shadow:0 3px 9px lab(48.5 77 61)'></a><a style='left:90px;top:100px;width:40px;height:40px;border:1px solid lab(48.5 77 61)'></a><a style='left:160px;top:20px;width:40px;height:40px;box-shadow:0 3px 9px color(display-p3 0 1 0/.6)'></a><a style='left:160px;top:100px;width:40px;height:40px;border:1px solid color(display-p3 0 1 0/.6)'></a><a style='left:230px;top:20px;width:40px;height:40px;box-shadow:0 3px 9px oklch(0.7 .15 30/.45)'></a><a style='left:230px;top:100px;width:40px;height:40px;border:1px solid oklch(0.7 .15 30/.45)'></a>";
    check(html, &[
        (6, 60, "ff fefeff fefeff fefeff fcfdff fafcff f7faff f3f8ff edf4ff e6f0ff ddeaff d2e4ff c6ddff bbd6ff adceff a2c7ff 96c0ff 8cbaff 82b4ff 7bafff 75acff 71a9ff 6ea8ff 6ca6ff 6ba6ff 6aa5ff 6aa5ff 6aa5ff 6aa5ff 6aa5ff 6aa5ff 6aa5ff 6aa5ff 6aa5ff 6aa5ff 6aa5ff 6aa5ff 6aa5ff 6aa5ff 6aa5ff 6aa5ff 6aa5ff 6aa5ff 6ba6ff 6ca6ff 6ea8ff 71a9ff 75acff 7bafff 82b4ff 8cbaff 96c0ff a2c7ff adceff bbd6ff c6ddff d2e4ff ddeaff e6f0ff edf4ff f3f8ff f7faff fafcff fcfdff fefeff fefeff fefeff ff"),
        (6, 61, "ff fefeff fefeff fefeff fdfeff fafcff f8fbff f5f9ff eff5ff e8f1ff e0ecff d7e7ff cde1ff c2daff b6d3ff adcdff a2c7ff 99c1ff 90bcff 8ab8ff 85b5ff 81b3ff 7eb1ff 7cb0ff 7cb0ff 7bafff 7bafff 7bafff 7bafff 7bafff 7bafff 7bafff 7bafff 7bafff 7bafff 7bafff 7bafff 7bafff 7bafff 7bafff 7bafff 7bafff 7bafff 7cb0ff 7cb0ff 7eb1ff 81b3ff 85b5ff 8ab8ff 90bcff 99c1ff a2c7ff adcdff b6d3ff c2daff cde1ff d7e7ff e0ecff e8f1ff eff5ff f5f9ff f8fbff fafcff fdfeff fefeff fefeff fefeff ff"),
        (6, 62, "ff fefeff fefeff fefeff fdfeff fbfdff f9fbff f5f9ff f1f7ff ebf3ff e4efff dceaff d3e4ff cadfff c0d9ff b6d3ff adceff a6c9ff 9ec5ff 99c1ff 94beff 91bdff 8fbbff 8dbaff 8cbaff 8bb9ff 8bb9ff 8bb9ff 8bb9ff 8bb9ff 8bb9ff 8bb9ff 8bb9ff 8bb9ff 8bb9ff 8bb9ff 8bb9ff 8bb9ff 8bb9ff 8bb9ff 8bb9ff 8bb9ff 8bb9ff 8cbaff 8dbaff 8fbbff 91bdff 94beff 99c1ff 9ec5ff a6c9ff adceff b6d3ff c0d9ff cadfff d3e4ff dceaff e4efff ebf3ff f1f7ff f5f9ff f9fbff fbfdff fdfeff fefeff fefeff fefeff ff"),
        (8, 63, "ff fefeff fdfeff fbfdff fafcff f7faff f3f8ff eef5ff e8f1ff e2edff d9e8ff d2e4ff cadfff c2daff bbd6ff b4d2ff adceff a8cbff a5c9ff a3c7ff a0c6ff 9ec5ff 9ec4ff 9ec4ff 9ec4ff 9ec4ff 9ec4ff 9ec4ff 9ec4ff 9ec4ff 9ec4ff 9ec4ff 9ec4ff 9ec4ff 9ec4ff 9ec4ff 9ec4ff 9ec4ff 9ec4ff 9ec4ff 9ec4ff 9ec4ff 9ec5ff a0c6ff a3c7ff a5c9ff a8cbff adceff b4d2ff bbd6ff c2daff cadfff d2e4ff d9e8ff e2edff e8f1ff eef5ff f3f8ff f7faff fafcff fbfdff fdfeff fefeff ff"),
        (80, 16, "ff fe fe fefdfd fefdfd fefcfc fefafa fef9f9 fef7f7 fef6f6 fdf4f4 fdf3f3 fdf1f1 fdf0f0 fdeeee fdeded fdecec fdecec fdecec fdebec fdebec fdebec fdebec fdebec fdebec fdebec fdebec fdebec fdebec fdebec fdebec fdebec fdebec fdebec fdebec fdebec fdebec fdebec fdebec fdebec fdebec fdecec fdecec fdecec fdeded fdeeee fdf0f0 fdf1f1 fdf3f3 fdf4f4 fef6f6 fef7f7 fef9f9 fefafa fefcfc fefdfd fefdfd fe fe ff"),
        (76, 60, "ff fe fe fe fefcfc fef9f9 fef6f6 fdf1f1 fdeaeb fce1e2 fbd6d8 f9c9cb f8bbbe f7adb1 f59da1 f48f94 f38187 f2757c f06970 f06068 ef5961 ee545c ee5159 ee4e56 ee4d56 ee4c55 ee4c55 ee4c55 ee4c55 ee4c55 ee4c55 ee4c55 ee4c55 ee4c55 ee4c55 ee4c55 ee4c55 ee4c55 ee4c55 ee4c55 ee4c55 ee4c55 ee4c55 ee4d56 ee4e56 ee5159 ee545c ef5961 f06068 f06970 f2757c f38187 f48f94 f59da1 f7adb1 f8bbbe f9c9cb fbd6d8 fce1e2 fdeaeb fdf1f1 fef6f6 fef9f9 fefcfc fe fe fe ff"),
        (76, 61, "ff fe fe fe fefdfd fefafa fef7f7 fdf3f3 fdecec fce4e5 fbdadb facfd1 f9c3c6 f8b6b9 f6a8ac f59ca1 f48f94 f3848a f27a80 f17279 f16c73 f0676e f0646b f06269 f06169 f06068 f06068 f06068 f06068 f06068 f06068 f06068 f06068 f06068 f06068 f06068 f06068 f06068 f06068 f06068 f06068 f06068 f06068 f06169 f06269 f0646b f0676e f16c73 f17279 f27a80 f3848a f48f94 f59ca1 f6a8ac f8b6b9 f9c3c6 facfd1 fbdadb fce4e5 fdecec fdf3f3 fef7f7 fefafa fefdfd fe fe fe ff"),
        (80, 69, "ff fe fe fefdfd fefdfd fefcfc fefafa fef9f9 fef7f7 fef6f6 fdf4f4 fdf3f3 fdf1f1 fdf0f0 fdeeee fdeded fdecec fdecec fdecec fdebec fdebec fdebec fdebec fdebec fdebec fdebec fdebec fdebec fdebec fdebec fdebec fdebec fdebec fdebec fdebec fdebec fdebec fdebec fdebec fdebec fdebec fdecec fdecec fdecec fdeded fdeeee fdf0f0 fdf1f1 fdf3f3 fdf4f4 fef6f6 fef7f7 fef9f9 fefafa fefcfc fefdfd fefdfd fe fe ff"),
        (146, 53, "ff fefffe fefffe fefffe fdfffd fafffa f7fff7 f3fff3 edffed e6ffe6 dcffdc d1ffd1 c5ffc5 b9ffb9 ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff b9ffb9 c5ffc5 d1ffd1 dcffdc e6ffe6 edffed f3fff3 f7fff7 fafffa fdfffd fefffe fefffe fefffe ff"),
        (146, 60, "ff fefffe fefffe fefffe fdfffd fbfffb fafffa f7fff7 f2fff2 edffed e6ffe6 dfffdf d6ffd6 ceffce c4ffc4 bcffbc b3ffb3 acffac a5ffa5 a0ffa0 9bff9b 98ff98 97ff97 95ff95 94ff94 94ff94 94ff94 94ff94 94ff94 94ff94 94ff94 94ff94 94ff94 94ff94 94ff94 94ff94 94ff94 94ff94 94ff94 94ff94 94ff94 94ff94 94ff94 94ff94 95ff95 97ff97 98ff98 9bff9b a0ffa0 a5ffa5 acffac b3ffb3 bcffbc c4ffc4 ceffce d6ffd6 dfffdf e6ffe6 edffed f2fff2 f7fff7 fafffa fbfffb fdfffd fefffe fefffe fefffe ff"),
        (148, 63, "ff fefffe fefffe fdfffd fbfffb fafffa f7fff7 f3fff3 efffef eaffea e4ffe4 dfffdf d9ffd9 d3ffd3 ceffce c9ffc9 c4ffc4 c1ffc1 beffbe bcffbc bbffbb b9ffb9 b9ffb9 b9ffb9 b9ffb9 b9ffb9 b9ffb9 b9ffb9 b9ffb9 b9ffb9 b9ffb9 b9ffb9 b9ffb9 b9ffb9 b9ffb9 b9ffb9 b9ffb9 b9ffb9 b9ffb9 b9ffb9 b9ffb9 b9ffb9 b9ffb9 bbffbb bcffbc beffbe c1ffc1 c4ffc4 c9ffc9 ceffce d3ffd3 d9ffd9 dfffdf e4ffe4 eaffea efffef f3fff3 f7fff7 fafffa fbfffb fdfffd fefffe fefffe ff"),
        (148, 64, "ff fefffe fefffe fdfffd fcfffc fafffa f8fff8 f5fff5 f2fff2 eeffee e9ffe9 e4ffe4 dfffdf dbffdb d6ffd6 d2ffd2 ceffce cbffcb c9ffc9 c8ffc8 c7ffc7 c5ffc5 c5ffc5 c5ffc5 c5ffc5 c5ffc5 c5ffc5 c5ffc5 c5ffc5 c5ffc5 c5ffc5 c5ffc5 c5ffc5 c5ffc5 c5ffc5 c5ffc5 c5ffc5 c5ffc5 c5ffc5 c5ffc5 c5ffc5 c5ffc5 c5ffc5 c7ffc7 c8ffc8 c9ffc9 cbffcb ceffce d2ffd2 d6ffd6 dbffdb dfffdf e4ffe4 e9ffe9 eeffee f2fff2 f5fff5 f8fff8 fafffa fcfffc fdfffd fefffe fefffe ff"),
    ]);
}

#[test]
fn the_alpha_of_a_modern_rgb_in_a_gradient() {
    let html = "<a style='left:10px;top:10px;width:60px;height:60px;background:linear-gradient(45deg,rgb(18 52 86/.3),#fff)'></a><a style='left:90px;top:10px;width:60px;height:60px;background:linear-gradient(45deg,rgba(18,52,86,.3),#fff)'></a>";
    check(html, &[
        (10, 60, "bec7d0 bfc8d1 bfc8d1 c0c9d2 c0c9d2 c1cad3 c1cad3 c2cbd4 c2cbd4 c4ccd5 c3ccd4 c5cdd5 c5cdd5 c6ced6 c6ced6 c7cfd7 c7cfd7 c8d0d8 c8d0d8 c9d1d9 c9d1d9 cbd2da cad2d9 ccd3db ccd3da cdd4dc cdd4db ced5dc ced5dc cfd6dd cfd6dd d0d7de d1d7de d2d8df d1d8de d3d9e0 d3d9df d4dae1 d4dae0 d5dbe1 d5dbe1 d7dce2 d6dce2 d8dde3 d8dde3 d9dee4 d9dee3 dadfe5 dadfe5 dbe1e6 dbe0e5 dce1e6 dce1e6 dee3e7 dde2e7 dfe3e8 dfe3e8 e0e5e9 e0e4e9 e1e5ea"),
        (10, 66, "bac4ce bbc5cf bbc5cf bcc6d0 bcc6cf bec7d0 bdc7d0 bfc8d1 bfc8d1 c0c9d2 c0c9d2 c1cad3 c1cad3 c2cbd4 c2cbd4 c4ccd5 c3ccd4 c5cdd5 c5cdd5 c6ced6 c6ced6 c7cfd7 c7cfd7 c8d0d8 c8d0d8 c9d1d9 c9d1d9 cbd2da cad2d9 ccd3db ccd3da cdd4db cdd4db ced5dc ced5dc cfd6dd cfd6dd d1d7de d0d7de d2d8df d2d8de d3d9e0 d3d9df d4dae1 d4dae0 d5dbe1 d5dbe1 d7dce2 d6dce2 d8dde3 d8dde3 d9dee4 d9dee4 dadfe5 dadfe4 dbe0e6 dbe0e5 dce1e6 dce1e6 dee3e7"),
        (10, 67, "bac4ce bac4ce bbc5cf bbc5cf bcc6cf bdc6d0 bdc7d0 bec7d0 bec8d1 bfc8d1 c0c9d2 c0c9d2 c1cad3 c1cad3 c2cbd4 c2cbd4 c3ccd4 c4ccd5 c5cdd5 c5cdd6 c6ced6 c6ced6 c7cfd7 c7cfd7 c8d0d8 c8d0d8 c9d1d9 cad1d9 cad2da cbd2da ccd3da ccd3db cdd4db cdd4db ced5dc ced5dc cfd6dd cfd6dd d0d7de d1d7de d1d8df d2d8df d3d9df d3d9e0 d4dae0 d4dae0 d5dbe1 d5dbe1 d6dce2 d7dce2 d7dde3 d8dde3 d9dee4 d9dee4 dadfe5 dadfe5 dbe0e5 dbe0e5 dce1e6 dde1e6"),
        (10, 68, "b9c3cd bac4ce bac4ce bbc5cf bbc5cf bdc6d0 bcc6cf bec7d0 bec7d0 bfc8d1 bfc8d1 c0c9d2 c0c9d2 c1cad3 c1cad3 c2cbd4 c2cbd4 c4ccd5 c3ccd4 c5cdd5 c5cdd5 c6ced6 c6ced6 c7cfd7 c7cfd7 c8d0d8 c8d0d8 c9d1d9 c9d1d9 cbd2da cad2d9 ccd3db ccd3da cdd4dc cdd4db ced5dc ced5dc cfd6dd cfd6dd d0d7de d1d7de d2d8df d1d8de d3d9e0 d3d9df d4dae1 d4dae0 d5dbe1 d5dbe1 d7dce2 d6dce2 d8dde3 d8dde3 d9dee4 d9dee3 dadfe5 dadfe5 dbe1e6 dbe0e5 dce1e6"),
    ]);
}
