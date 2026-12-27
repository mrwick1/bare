//! Tests of `Dom::used_for` (`browser_used.rs`): a read of `getComputedStyle(el).width` and the like uses the layout that `offsetWidth` shares.
//! A hot read (the shared layout may answer) must give what a cold read gives (the shared layout is dropped first, so a layout runs). The cold
//! read is what the code did before it shared the layout. A second set of tests counts the layouts.

use crate::browser::*;
use crate::eng_new::Peek;
use crate::eng_new::NewFault as Error;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;
use bare_vex::value::Value;

fn at(page: &str) -> Browser {
    Browser::new(tree::parse(page), BrowserLimits::default(), EvalLimits { max_steps: 200_000_000, ..Default::default() }, HeapLimits::default()).expect("browser")
}

fn js(b: &mut Browser, src: &str) -> String {
    let r: Result<Value, Error> = b.run_script(src);
    match r {
        Ok(v) => b.it.display(v),
        Err(Error::Throw(v)) if crate::eng_new::is_object(v) => format!("throw:{}:{}", b.it.get_str(v, "name"), b.it.get_str(v, "message")),
        Err(Error::Limit(l)) => format!("limit:{l:?}"),
        Err(Error::Unsupported(u)) => format!("unsupported:{u}"),
        Err(e) => format!("other:{e:?}"),
    }
}

const PROPS: [&str; 18] = [
    "width", "height", "margin-top", "margin-right", "margin-bottom", "margin-left", "padding-top", "padding-right", "padding-bottom", "padding-left", "top", "right", "bottom", "left",
    "grid-template-columns", "grid-template-rows", "display", "color",
];

/// The values of all the properties of each element in `ids` (an id that is not in the document reads as `-`), one `js` call for each element so a
/// refusal of one read does not hide the others.
fn reads(b: &mut Browser, ids: &[String]) -> String {
    let props = PROPS.map(|p| format!("'{p}'")).join(",");
    let mut out = String::new();
    for id in ids {
        let src = format!(
            "(function () {{ var e = document.getElementById('{id}'); if (!e) return '-'; var s = getComputedStyle(e); return [{props}].map(function (p) {{ return s.getPropertyValue(p) }}).join('|') }})()"
        );
        out.push_str(&format!("{id}={}\n", js(b, &src)));
    }
    out
}

/// The shared layout is dropped: the next read runs a layout of its own.
fn cold(b: &mut Browser) {
    b.dom.geometry.shared.borrow_mut().take();
}

fn layouts(b: &Browser) -> u64 {
    b.geometry_stats().layouts
}

const BODY: &str = "
<div id=blk class=c0 style='width:120px;padding:3px 4px;margin:2px auto'>block</div>
<div id=pct style='width:50%;margin-left:10%;padding-left:5%;height:20px'>percent</div>
<div id=calc style='width:calc(100% - 30px);margin-top:calc(2% + 1px)'>calc</div>
<span id=inl>inline text</span>
<span id=ib style='display:inline-block;width:40px;height:10px;margin:0 auto;padding:1px'>ib</span>
<div id=flex style='display:flex;width:300px'><div id=fi style='flex:1;margin-left:auto'>x</div><div id=fi2 style='width:20px;margin:auto'></div></div>
<div id=grid style='display:grid;grid-template-columns:50px 1fr;grid-template-rows:20px;width:200px'><div id=gi>g</div><div id=gi2 style='padding:2px'>h</div></div>
<table><tr><td id=td style='padding:2px'>cell</td></tr></table>
<div id=rel style='position:relative;left:5%;top:3px;width:30px;height:30px'></div>
<div id=abs style='position:absolute;left:10px;right:auto;top:auto;bottom:5px;width:40px;height:20px;margin:auto'></div>
<div id=abs2 style='position:absolute;left:0;right:0;width:50px;margin:0 auto;height:5px'></div>
<div id=fix style='position:fixed;top:1%;right:auto;left:auto;width:25%;height:10px'></div>
<div id=none style='display:none'><div id=inner style='width:10px'></div></div>
<div id=tr style='transform:rotate(10deg);width:60px;height:60px'></div>
<div id=sc style='overflow:scroll;width:100px;height:60px'><div id=scin style='height:200px;width:50%'></div></div>
<details id=det><summary>s</summary><div id=dd style='width:10px'>d</div></details>
<div style='height:5000px'></div><div id=below style='width:70px;height:10px;margin:auto'></div>
<iframe id=ifr style='width:200px;height:100px'></iframe>
";

fn page(css: &str, body: &str) -> Browser {
    at(&format!("<!doctype html><html style='font-family: monospace'><head><style>.c0{{color:red}} .c1{{width:200px;padding:9px}} .c2{{display:none}} .c3{{height:30px;margin:7px}} {css}</style></head><body>{body}</body></html>"))
}

fn ids() -> Vec<String> {
    "blk pct calc inl ib flex fi fi2 grid gi gi2 td rel abs abs2 fix none inner tr sc scin det dd below".split(' ').map(String::from).collect()
}

/// A hot read gives the cold read, also the second time (a read of what the first one laid out).
fn same(b: &mut Browser, ids: &[String], what: &str) {
    let hot = reads(b, ids);
    let again = reads(b, ids);
    cold(b);
    let fresh = reads(b, ids);
    assert_eq!(hot, fresh, "{what}: first read");
    assert_eq!(again, fresh, "{what}: second read");
}

#[test]
fn the_values_of_each_kind_of_box_are_the_values_of_a_fresh_layout() {
    let mut b = page("", BODY);
    let ids = ids();
    same(&mut b, &ids, "page");
    let r = reads(&mut b, &ids);
    // The reads are real values, not a refusal for the whole row.
    assert!(r.contains("blk=120px|"), "{r}");
    assert!(r.contains("none=") && r.contains("below="), "{r}");
    assert!(!r.contains("unsupported:") || r.matches("unsupported:").count() < 4, "{r}");
}

#[test]
fn known_values() {
    let mut b = page("", "<div id=a style='width:100px;padding:5px;margin:0 auto'></div><div id=g style='display:grid;grid-template-columns:30px 1fr;width:100px'><i></i></div>");
    assert_eq!(js(&mut b, "var s = getComputedStyle(document.getElementById('a')); [s.width, s.paddingLeft, s.marginLeft, s.height].join()"), "100px,5px,577px,0px");
    assert_eq!(js(&mut b, "getComputedStyle(document.getElementById('g')).gridTemplateColumns"), "30px 70px");
    assert_eq!(js(&mut b, "document.getElementById('a').offsetWidth + 'x' + getComputedStyle(document.getElementById('a')).width"), "110x100px");
}

#[test]
fn a_frame_reads_its_own_page() {
    let mut b = page("", "<iframe id=f src='about:blank' style='width:200px;height:100px'></iframe>");
    js(&mut b, "var d = document.getElementById('f').contentDocument; d.write(\"<div id=x style='width:50%;margin:auto;height:10px'></div>\"); var x = d.getElementById('x');");
    let src = "var s = d.defaultView.getComputedStyle(x); [s.width, s.height, s.marginLeft, x.offsetWidth].join()";
    let first = js(&mut b, src);
    assert_eq!(first, js(&mut b, src));
    // A frame document has no layout here: it reads as it did before the layout was shared.
    assert_eq!(first, ",,,0");
}

#[test]
fn a_detached_element_and_a_removed_one_read_as_empty() {
    let mut b = page("", "<div id=a style='width:10px'></div>");
    assert_eq!(js(&mut b, "var e = document.createElement('div'); getComputedStyle(e).width"), "");
    assert_eq!(js(&mut b, "var a = document.getElementById('a'); getComputedStyle(a).width"), "10px");
    assert_eq!(js(&mut b, "a.remove(); getComputedStyle(a).width"), "");
}

#[test]
fn a_grid_probe_is_not_kept_for_a_later_read_of_other_elements() {
    let mut b = page("", BODY);
    let g = js(&mut b, "getComputedStyle(document.getElementById('grid')).gridTemplateColumns");
    assert!(g.starts_with("50px"), "{g}");
    // The probe layout holds what the other reads must not use: the next read is the same as a fresh one.
    same(&mut b, &ids(), "after a grid read");
    assert_eq!(js(&mut b, "getComputedStyle(document.getElementById('grid')).gridTemplateColumns"), g);
}

#[test]
fn a_read_after_each_kind_of_change_gives_the_new_value() {
    let mut b = page("", BODY);
    let ids = ids();
    same(&mut b, &ids, "start");
    let steps = [
        "document.getElementById('blk').className = 'c1'",
        "document.getElementById('blk').style.width = '77px'",
        "document.getElementById('pct').firstChild.data = 'a much longer text so that the box wraps onto more lines than before in this page'",
        "var n = document.createElement('div'); n.id = 'new'; n.style.cssText = 'width:33px;margin:auto'; document.body.insertBefore(n, document.getElementById('calc'))",
        "document.getElementById('calc').remove()",
        "document.getElementById('det').open = true",
        "document.getElementById('sc').style.overflow = 'hidden'",
        "document.getElementById('ib').className = 'c3'",
        "document.getElementById('fix').style.width = '40%'",
        "document.getElementById('grid').style.gridTemplateColumns = '10px 10px 10px'",
    ];
    for s in steps {
        // The read before the change puts a layout in the shared place.
        let _ = reads(&mut b, &ids);
        js(&mut b, s);
        let mut all = ids.clone();
        all.push("new".into());
        same(&mut b, &all, s);
    }
    assert_eq!(js(&mut b, "getComputedStyle(document.getElementById('blk')).width"), "77px");
    assert_eq!(js(&mut b, "getComputedStyle(document.getElementById('new')).width"), "33px");
    assert_eq!(js(&mut b, "getComputedStyle(document.getElementById('grid')).gridTemplateColumns"), "10px 10px 10px");
}

#[test]
fn a_new_window_size_gives_new_values() {
    let mut b = page("", BODY);
    let ids = ids();
    same(&mut b, &ids, "1280");
    let w = js(&mut b, "getComputedStyle(document.getElementById('pct')).width");
    for (x, y) in [(800.0, 600.0), (320.0, 200.0), (1280.0, 720.0)] {
        b.set_viewport(x, y).unwrap();
        same(&mut b, &ids, &format!("{x}x{y}"));
    }
    b.set_viewport(800.0, 600.0).unwrap();
    assert_ne!(js(&mut b, "getComputedStyle(document.getElementById('pct')).width"), w);
}

#[test]
fn hover_and_an_image_that_arrives_give_new_values() {
    let css = "#h:hover { width: 80px; padding-left: 9px }";
    let mut b = page(css, "<div id=h style='width:10px;height:10px'></div><img id=im style='width:auto'>");
    let ids: Vec<String> = ["h", "im"].map(String::from).to_vec();
    same(&mut b, &ids, "start");
    let _ = reads(&mut b, &ids);
    let h = by_id(&b.dom.doc.borrow(), "h");
    b.dom.doc.borrow_mut().set_hover(Some(h));
    same(&mut b, &ids, "hover");
    let im = by_id(&b.dom.doc.borrow(), "im");
    let _ = reads(&mut b, &ids);
    b.dom.doc.borrow_mut().set_image(im, Some((30, 20, vec![0u32; 600].into())));
    same(&mut b, &ids, "image");
    assert_eq!(js(&mut b, "getComputedStyle(document.getElementById('im')).width"), "30px");
    b.dom.doc.borrow_mut().set_image(im, None);
    same(&mut b, &ids, "no image");
}

fn by_id(doc: &bare_html::dom::Document, id: &str) -> bare_html::dom::NodeId {
    let mut stack = vec![doc.root()];
    while let Some(n) = stack.pop() {
        if doc.attr(n, bare_html::dom::Atom::ID) == Some(id) {
            return n;
        }
        stack.extend(doc.children(n));
    }
    panic!("no #{id}")
}

struct Rng(u64);

impl Rng {
    fn next(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
}

#[test]
fn random_changes_between_reads_match_a_fresh_layout() {
    for seed in [1u64, 7, 99, 12345, 777777] {
        let mut b = page("", BODY);
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut ids = ids();
        let mut made = 0;
        for step in 0..40 {
            let _ = reads(&mut b, &ids[..rng.next(6) as usize + 1]);
            let id = ids[rng.next(ids.len() as u64) as usize].clone();
            let what = match rng.next(11) {
                0 => format!("var e = document.getElementById('{id}'); if (e) e.className = 'c{}'", rng.next(4)),
                1 => format!("var e = document.getElementById('{id}'); if (e) e.style.width = '{}px'", 10 + rng.next(200)),
                2 => format!("var e = document.getElementById('{id}'); if (e) e.style.padding = '{}%'", rng.next(5)),
                3 => format!("var e = document.getElementById('{id}'); if (e) e.style.margin = '{}px auto'", rng.next(9)),
                4 => format!("var e = document.getElementById('{id}'); if (e && e.firstChild && e.firstChild.nodeType == 3) e.firstChild.data = 'x'.repeat({})", 1 + rng.next(400)),
                5 => {
                    made += 1;
                    ids.push(format!("n{made}"));
                    format!("var n = document.createElement('div'); n.id = 'n{made}'; n.style.cssText = 'width:{}px;margin:auto;padding:2px'; n.textContent = 'new'; document.body.appendChild(n)", 5 + rng.next(300))
                }
                6 => format!("var e = document.getElementById('{id}'); if (e && e.id != 'det') e.remove()"),
                7 => {
                    let (w, h) = (300.0 + rng.next(1500) as f32, 200.0 + rng.next(900) as f32);
                    b.set_viewport(w, h).unwrap();
                    format!("0 /* {w}x{h} */")
                }
                8 => format!("var e = document.getElementById('{id}'); if (e) e.style.display = ['block','none','flex','inline-block','grid'][{}]", rng.next(5)),
                9 => format!("var e = document.getElementById('{id}'); if (e) e.style.position = ['static','relative','absolute','fixed'][{}]", rng.next(4)),
                _ => format!("var e = document.getElementById('{id}'); if (e) e.style.overflow = ['visible','hidden','scroll','auto'][{}]; if (e) e.style.height = '{}px'", rng.next(4), rng.next(300)),
            };
            js(&mut b, &what);
            // A mixed `offsetWidth` read does not change what the next read gives.
            if rng.next(3) == 0 {
                js(&mut b, "document.body.offsetWidth");
            }
            same(&mut b, &ids, &format!("seed {seed} step {step}: {what}"));
        }
    }
}

// ---------------------------------------------------------------------------------------------- counts

const LIST: &str = "var els = ['blk','pct','calc','ib','flex','fi','td','rel','abs','tr','sc','below'].map(function (i) { return document.getElementById(i) })";

/// The first read lays the page out (twice when a page bar appears, as this page has one: `layout_areas`). The next ones add no layout.
#[test]
fn a_hundred_reads_with_no_change_run_one_layout() {
    let mut b = page("", BODY);
    js(&mut b, LIST);
    let read = |b: &mut Browser, i: usize| js(b, &format!("getComputedStyle(els[{}]).width + getComputedStyle(els[{0}]).paddingLeft + getComputedStyle(els[{0}]).marginLeft", i % 12));
    let before = layouts(&b);
    read(&mut b, 0);
    let first = layouts(&b) - before;
    assert!((1..=2).contains(&first), "{first}");
    for i in 1..100 {
        read(&mut b, i);
    }
    assert_eq!(layouts(&b) - before, first);
}

#[test]
fn reads_mixed_with_offset_width_run_one_layout() {
    let mut b = page("", BODY);
    js(&mut b, LIST);
    let before = layouts(&b);
    js(&mut b, "els[0].offsetWidth");
    let first = layouts(&b) - before;
    assert!((1..=2).contains(&first), "{first}");
    for i in 0..100 {
        js(&mut b, &format!("els[{}].offsetWidth + els[{0}].offsetHeight + getComputedStyle(els[{0}]).height + getComputedStyle(els[{0}]).width", i % 12));
    }
    assert_eq!(layouts(&b) - before, first);
}

#[test]
fn a_read_after_a_change_runs_one_more_layout_and_gives_the_new_value() {
    let mut b = page("", "<div id=a style='width:10px'></div>");
    js(&mut b, "var a = document.getElementById('a')");
    assert_eq!(js(&mut b, "getComputedStyle(a).width"), "10px");
    let before = layouts(&b);
    assert_eq!(js(&mut b, "a.style.width = '25px'; getComputedStyle(a).width"), "25px");
    assert_eq!(js(&mut b, "getComputedStyle(a).width + getComputedStyle(a).width"), "25px25px");
    assert_eq!(layouts(&b) - before, 1);
}
