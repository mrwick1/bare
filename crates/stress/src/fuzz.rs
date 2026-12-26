//! The fuzzer. It makes random input from a few good seeds, and runs it through a parser.
//! It looks for panics, for hangs (more than 5 seconds for one input), for memory blowups, and for
//! trees or URLs that break a rule that must always hold.
//!
//! The random numbers come from a seed, so a run can be repeated: the same seed gives the same inputs.

/// The function that runs one fuzz input.
type Work = fn(&[u8]) -> Result<(), String>;

use bare_css::cascade::{self, Origin, RuleSet, UA_CSS};
use bare_html::dom::{Document, NodeId};
use bare_html::tree;
use bare_url::Url;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// The input of the run that is going now. The watchdog and the allocator save it when something goes wrong.
static CURRENT: Mutex<(String, Vec<u8>)> = Mutex::new((String::new(), Vec::new()));
/// When the current input started, in milliseconds since the program started. 0 means none runs.
static STARTED: AtomicU64 = AtomicU64::new(0);
static SAVING: AtomicBool = AtomicBool::new(false);

/// Write the current input to a file. Called when the process is about to stop.
pub fn save_current_input() {
    if SAVING.swap(true, Relaxed) {
        return;
    }
    // The program is over its memory limit, and the file write needs memory too. Reset the count.
    crate::LIVE.store(0, Relaxed);
    if let Ok(cur) = CURRENT.try_lock()
        && !cur.1.is_empty() {
            let path = format!("crash-{}-last.txt", cur.0);
            std::fs::write(&path, &cur.1).ok();
            eprintln!("input saved to {path}");
        }
}

/// A small, fast random number generator (xorshift64*). JS: `Math.random()`, but with a seed.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545F4914F6CDD1D)
    }
    /// A number from 0 to `n - 1`.
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

const HTML_SEEDS: &[&str] = &[
    "<!doctype html><html><head><title>t</title><style>p{color:red}</style></head><body><p class=a id=b>x<b>y<i>z</b>w</i></p></body></html>",
    "<table><tr><td>a<td>b<tr><th>c</table><b>x<table><td><i>y</table>",
    "<ul><li>a<li>b<ul><li>c</ul></ul><p>one<p>two<div>three</div>",
    "<a href=x>1<a href=y>2</a></a><nobr>a<nobr>b<b><p>c</b>d</p>",
    "<select><option>a<option>b</select><textarea><b>x</textarea><script>if(a<b){}</script>",
    "&amp;&lt;&#65;&#x41;&notin;&nbsp&copy;&#0;&#x110000;<!-- c --><!x><?y>",
    "<svg><circle/></svg><math><mi>x</mi></math><template><td>x</template><frameset></frameset>",
    "<form><input name=a><button>b</button></form><h1>a<h2>b</h1>c<br></br></p>",
    "<div style='color:red;width:calc(1px + 2em)'><span class='a b c'>x</span></div>",
];

const HTML_WORDS: &[&str] = &[
    "<b>", "</b>", "<i>", "</i>", "<p>", "</p>", "<a href=x>", "</a>", "<table>", "</table>", "<tr>", "<td>", "<th>", "<div>", "</div>", "<span>", "<li>", "<ul>", "<nobr>", "<font>", "<em>", "<strong>", "<h1>", "<h6>", "<select>",
    "<textarea>", "<script>", "</script>", "<style>", "<title>", "<body>", "<html>", "<head>", "<caption>", "<col>", "<tbody>", "<form>", "<button>", "<svg>", "<math>", "<template>", "<!--", "-->", "<!", "<?", "&", "&amp;", "&#", "&#x", ";",
    "=", "\"", "'", "<", ">", "/", " ", "\n", "\0", "\u{fffd}", "\u{10ffff}", "<br>", "<img src=x>", "<p/>", "</", "<!doctype html>", "<![CDATA[", "]]>", "style=\"", "class=",
];

const CSS_SEEDS: &[&str] = &[
    "p { color: red; margin: 1px 2em 3% auto } .a > b + c ~ d { width: calc(100% - 2*3px) !important }",
    "@media (min-width: 100px) and (max-width: 2000px) { p { color: blue } } @supports (color: red) { a { color: red } }",
    "@layer a, b.c; @layer a { p { color: red } } @layer { q { color: blue } } @import url(x.css) layer(z) supports(color: red) screen;",
    ":root { --a: 1px; --b: var(--a) var(--c, 2px) } p { width: var(--b); margin: var(--x, var(--y, 3px)) }",
    "li:nth-child(2n+1):not(.a, #b):is(a, b > c):where(d e)::before { color: #fff } a[href^='x' i] { top: 0 }",
    "p { font: italic bold 12px/1.5 serif; border: 1px solid rgb(1 2 3 / 50%); background: hsl(120deg 50% 50%) } a { color: currentcolor }",
    "@font-face { font-family: x; src: url(y) } @keyframes k { from { top: 0 } to { top: 1px } } @page { margin: 1in } @container (min-width: 1px) { p { color: red } }",
    "p { width: calc(calc(1px + 2px) * 3) ; height: calc(1em + 50% - 2vw); margin: -.5e1px +3px } /* c */ a { content: \"\\41 \" }",
];

const CSS_WORDS: &[&str] = &[
    "{", "}", "(", ")", "[", "]", ";", ":", ",", ">", "+", "~", "*", ".", "#", "@", "!", "\"", "'", "\\", "/*", "*/", "<!--", "-->", "url(", "calc(", "var(", "--a", "var(--a)", ":is(", ":not(", ":where(", ":nth-child(", "2n+1", "@media",
    "@supports", "@layer", "@import", "@container", "screen", "and", "not", "or", "!important", "px", "em", "%", "vw", "1e999", "-1", "0", " ", "\n", "p", "a", "color", "width", "red", "inherit", "initial", "unset", "\0", "\u{10ffff}",
];

const LAYOUT_SEEDS: &[&str] = &[
    "<style>i{display:inline-block;width:auto;padding:2px}b{font-size:30px;line-height:2}</style><div style='width:80px'>aa <i>bb cc<i>dd</i></i> <b>ee</b> ff<br>gg</div>",
    "<style>p{margin:-5px 10% auto;white-space:pre-wrap;text-align:center}</style><p>a  b\n\tc<span style='background:red;padding:3px'>d e f</span></p><pre>x\ny</pre>",
    "<style>li{display:list-item}ol{padding:0}</style><ol start=-3><li>a<li value=9><div>b</div><li><i style='display:inline-block'>c</i></ol>",
    "<span style='border:2px solid'>a<div style='margin:7px;height:50%'>b</div>c</span><div style='width:calc(100% - 9999px);min-width:5px;max-width:2px'>x</div>",
    "<div style='box-sizing:border-box;width:10px;padding:20px;border:9px solid'>wordwordword</div><div style='white-space:nowrap;text-transform:uppercase'>stra\u{df}e a b c</div>",
    "<style>.l{float:left;width:30px;height:20px}.r{float:right;margin:-3px}</style><div style='width:100px;margin-top:9px'><div class=l></div>aa <b class=r>bb</b> cc<p style='clear:both'>d</p><div style='display:flow-root'>e<i class=l>f</i></div></div>",
    "<div style='overflow:auto;max-height:20px;width:60px'><div style='overflow-x:scroll'>aa bb<br>cc</div><span style='display:inline-block;overflow:hidden'>dd</span><p style='white-space:nowrap'>eeeeeeeeeeeeeeeeeeee</p></div>",
    "<div style='position:relative;width:80px'>a <span style='position:relative;top:2px'>b <i style='position:absolute;right:0;bottom:-5px'>c</i></span><div style='position:absolute;left:5px;right:5px;top:0;bottom:0;margin:auto;height:9px'><b style='position:fixed;bottom:0'>d</b></div><p style='position:sticky;top:0'>e</p></div>",
    "<style>div{display:grid;grid-template:none;grid-template-columns:repeat(auto-fit,minmax(20px,1fr)) [e] fit-content(30px);grid-template-areas:'a a' 'b c';gap:3px 5%}i{grid-area:b}b{grid-column:span 2/-1;grid-row:2}p{order:-1;justify-self:center;align-self:end}</style><div style='width:90px;height:70px;position:relative'>x<i>a</i><b>bb cc</b><p>d</p><u style='position:absolute'>f</u><div style='display:inline-grid;grid-auto-flow:column dense;grid-auto-rows:minmax(min-content,9px)'><s>g</s><s style='height:50%'>h</s></div></div>",
    "<div style='display:grid;grid-template-columns:30px 30px;align-items:last baseline'><p style='font-size:10px;grid-row:1 / span 2;align-self:first baseline'>aa bb</p><i style='margin-top:auto;align-self:baseline'>c</i><b style='font-size:30px;overflow:auto;height:20px;align-self:baseline'>d</b>ee<span style='display:inline-grid;align-items:baseline;justify-items:last baseline'><u>f</u><s style='height:9px'></s></span></div>",
    "<table border=1 cellspacing=3 width=50%><caption>cap</caption><colgroup><col width=20><col></colgroup><thead><tr><th colspan=2>h</thead><tr><td rowspan=2>a b<td style='vertical-align:bottom;width:30%'>c<tr><td colspan=3>dd<td height=40>e<tfoot><tr><td>f</table><table style='border-collapse:collapse;table-layout:fixed;width:90px'><tr><td style='border:3px solid'>x<td style='border:hidden'>y</table>",
    "<div style='display:flex;flex-wrap:wrap;gap:3px;height:40px;align-content:space-between'><p style='flex:1 0 0;min-width:0'>aa bb</p>cc<i style='order:-1;margin:auto;align-self:baseline'>dd</i><div style='display:inline-flex;flex-direction:column-reverse'><b style='flex:2;height:50%'>e</b></div><u style='position:absolute'>f</u></div>",
];

const LAYOUT_WORDS: &[&str] = &[
    "<div>", "</div>", "<span>", "</span>", "<br>", "<table>", "</table>", "<tr>", "<td>", "<td colspan=3>", "<td rowspan=2>", "<th>", "<caption>", "<col>", "<colgroup>", "<tbody>", "<thead>", "<tfoot>", "<p>", "<li>", "<pre>", "<i style='display:inline-block'>", "</i>", "<b style='font-size:0'>", "</b>", " ", "  ", "\n", "\t", "word", "\u{4e2d}",
    "e\u{301}", "display:", "inline-block", "block", "none", "width:", "0", "-1px", "1e30px", "100%", "auto", "margin:", "padding:", "line-height:", "font-size:", "white-space:", "pre", "nowrap", ";", "'", "\"", "<style>", "</style>",
    "float:", "left", "right", "clear:", "both", "flow-root", "height:", "-50px", "overflow:", "auto", "scroll", "hidden", "clip", "max-height:", "nowrap", "table", "inline-table", "table-cell", "table-row", "table-caption", "border-collapse:", "collapse", "border-spacing:", "table-layout:", "fixed", "vertical-align:", "middle", "caption-side:", "bottom", "colspan=999999", "position:", "relative", "absolute", "fixed", "sticky", "top:", "left:", "right:", "bottom:", "10%",
    "flex", "inline-flex", "flex:", "flex-direction:", "column", "row-reverse", "flex-wrap:", "wrap", "wrap-reverse", "flex-basis:", "flex-grow:", "flex-shrink:", "order:", "justify-content:", "align-items:", "align-self:",
    "align-content:", "space-between", "space-evenly", "center", "stretch", "baseline", "last baseline", "first baseline", "flex-end", "gap:", "min-width:", "min-height:",
    "grid", "inline-grid", "grid-template-columns:", "grid-template-rows:", "grid-template-areas:", "grid-auto-flow:", "grid-auto-rows:", "grid-auto-columns:", "grid-area:", "grid-column:", "grid-row:", "repeat(", "auto-fill", "auto-fit", "minmax(", "fit-content(", "1fr", "min-content", "max-content", "span", "dense", "column", "[a]", "gap:", "order:", "justify-content:", "align-content:", "space-between", "center", "place-items:", "justify-self:", "align-self:", "stretch", "end", ")", ",", "/", "-1", "2", "'a b' 'c .'",
];

const URL_SEEDS: &[&str] = &[
    "http://example.com/a/b?c=d#e",
    "http://user:pw@example.com:8080/%41/../x",
    "http://[::1]:80/",
    "HTTP://EXAMPLE.com./",
    "http://\u{fc}ber.example/",
    "http://xn--bcher-kva.example/",
    "//host/path",
    "../a/./b",
    "?q",
    "#f",
    "http://1.2.3.4/",
    "http://0x7f.1/",
    "http://a b/",
    "/a\\b",
    "https://example.com:443/a/b?c=d#e",
    "HTTPS://[::1]:8443/x",
];

const URL_WORDS: &[&str] = &[
    "http://", "https://", "//", "/", "..", ".", "%", "%2e", "%00", "%zz", "?", "#", "@", ":", "[", "]", "::", "\\", " ", "\t", "\n", "xn--", "\u{fc}", "\u{200b}", "\u{3002}", "\u{ff0e}", "0", "65536", "99999999999", ".", "-", "_", "\0",
];

/// A TrueType, a WOFF and a WOFF 2 file: the test font of the font loader (Noto Sans, OFL), cut to a few letters.
const FONT_SEEDS: &[&[u8]] = &[
    include_bytes!("../../bare/testdata/fonts/noto-sans-ab.ttf"),
    include_bytes!("../../bare/testdata/fonts/noto-sans-ab.woff"),
    include_bytes!("../../bare/testdata/fonts/noto-sans-ab.woff2"),
    // Full subsets with layout and variation tables: most mutations of these still pass the check, so `FaceTables` and the shaper run.
    include_bytes!("../../layout/tests/fonts/Lato-Regular-subset.ttf"),
    include_bytes!("../../layout/tests/fonts/Roboto-Regular-subset.ttf"),
    include_bytes!("../../layout/tests/fonts/FiraCode-var-subset.ttf"),
];

const FONT_WORDS: &[&str] = &[
    "wOFF", "wOF2", "OTTO", "true", "ttcf", "\0\u{1}\0\0", "cmap", "glyf", "loca", "head", "hhea", "hmtx", "maxp", "name", "post", "CFF ", "CFF2", "GPOS", "GSUB", "fvar", "gvar", "HVAR", "\0\0\0\0", "\u{ffff}", "\u{7f}\u{ff}", "\0\u{1}", "\u{80}\0\0\0",
];

/// Make one input: pick a seed, and break it in a few ways.
fn mutate(rng: &mut Rng, seeds: &[&[u8]], words: &[&str]) -> Vec<u8> {
    let mut data = seeds[rng.below(seeds.len())].to_vec();
    for _ in 0..1 + rng.below(8) {
        let at = rng.below(data.len() + 1);
        match rng.below(8) {
            0 if !data.is_empty() => {
                let i = at.min(data.len() - 1);
                data[i] ^= 1 << rng.below(8);
            }
            1 if !data.is_empty() => {
                let i = at.min(data.len() - 1);
                data[i] = rng.next() as u8;
            }
            2 | 3 => {
                let w = words[rng.below(words.len())].as_bytes();
                data.splice(at..at, w.iter().copied());
            }
            4 => {
                // Delete a range.
                let end = (at + rng.below(20)).min(data.len());
                data.drain(at..end);
            }
            5 => {
                // Repeat one word many times: deep nesting and long runs.
                let w = words[rng.below(words.len())].as_bytes().repeat(1 + rng.below(600));
                data.splice(at..at, w);
            }
            6 => {
                // Copy a piece to another place.
                let end = (at + rng.below(60)).min(data.len());
                let piece = data[at..end].to_vec();
                let to = rng.below(data.len() + 1);
                data.splice(to..to, piece);
            }
            7 => {
                // Mix in another seed.
                let other = seeds[rng.below(seeds.len())];
                data.splice(at..at, other.iter().copied());
            }
            _ => data.truncate(at),
        }
        if data.len() > 200_000 {
            data.truncate(200_000);
        }
    }
    data
}

pub fn run(args: &[String]) {
    let target = args.first().map(String::as_str).unwrap_or("");
    let iterations: usize = args.get(1).and_then(|a| a.parse().ok()).unwrap_or(10_000);
    let seed: u64 = args.get(2).and_then(|a| a.parse().ok()).unwrap_or(1);
    let text = |s: &'static [&'static str]| s.iter().map(|s| s.as_bytes()).collect::<Vec<&[u8]>>();
    let (seeds, words, work): (Vec<&[u8]>, &[&str], Work) = match target {
        "html" => (text(HTML_SEEDS), HTML_WORDS, fuzz_html),
        "css" => (text(CSS_SEEDS), CSS_WORDS, fuzz_css),
        "url" => (text(URL_SEEDS), URL_WORDS, fuzz_url),
        "layout" => (text(LAYOUT_SEEDS), LAYOUT_WORDS, fuzz_layout),
        "font" => (FONT_SEEDS.to_vec(), FONT_WORDS, fuzz_font),
        _ => return eprintln!("targets: html css url layout font"),
    };

    // The watchdog: a thread that stops the program when one input takes more than 5 seconds.
    let begin = Instant::now();
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_millis(100));
            let started = STARTED.load(Relaxed);
            if started != 0 && begin.elapsed().as_millis() as u64 - started > 5000 {
                eprintln!("HANG: one input ran for more than 5 seconds");
                save_current_input();
                std::process::exit(4);
            }
        }
    });
    std::panic::set_hook(Box::new(|info| eprintln!("PANIC: {info}\n{}", std::backtrace::Backtrace::force_capture())));

    let mut rng = Rng(seed.wrapping_mul(0x9E3779B97F4A7C15) | 1);
    let (mut failures, mut slowest) = (0, Duration::ZERO);
    for i in 0..iterations {
        let input = mutate(&mut rng, &seeds, words);
        {
            let mut cur = CURRENT.lock().unwrap();
            cur.0 = target.to_string();
            cur.1.clone_from(&input);
        }
        let t = Instant::now();
        STARTED.store((begin.elapsed().as_millis() as u64).max(1), Relaxed);
        let result = catch_unwind(AssertUnwindSafe(|| work(&input)));
        STARTED.store(0, Relaxed);
        slowest = slowest.max(t.elapsed());
        let problem = match result {
            Err(_) => Some("panic".to_string()),
            Ok(Err(why)) => Some(why),
            Ok(Ok(())) => None,
        };
        if let Some(why) = problem {
            failures += 1;
            let path = format!("crash-{target}-{seed}-{i}.txt");
            std::fs::write(&path, &input).ok();
            eprintln!("FAIL {why}: input saved to {path} ({} bytes)", input.len());
            if failures >= 10 {
                break;
            }
        }
    }
    println!("{target}: {iterations} inputs, seed {seed}, {failures} failures, slowest {:.0} ms", slowest.as_secs_f64() * 1000.0);
    if failures > 0 {
        std::process::exit(1);
    }
}

/// Parse a page, and check that the tree is sound: every link agrees with its twin.
fn fuzz_html(input: &[u8]) -> Result<(), String> {
    let text = bare_html::encoding::decode(input, None);
    let doc = tree::parse(&text);
    check_tree(&doc)?;
    // The same page in random pieces, bytes and text: it must give the same tree.
    let mut rng = Rng(input.len() as u64 ^ 0x9e37_79b9 | 1);
    let mut decoder = bare_html::encoding::Decoder::new(None);
    let mut parser = tree::Parser::new();
    let mut from = 0;
    while from < input.len() {
        let size = if rng.below(2) == 0 { 8 } else { 3000 };
        let to = (from + 1 + rng.below(size)).min(input.len());
        parser.feed(&decoder.feed(&input[from..to]));
        from = to;
    }
    parser.feed(&decoder.finish());
    if parser.finish().dump() != doc.dump() {
        return Err("a page in pieces gives another tree than the whole page".into());
    }
    Ok(())
}

fn check_tree(doc: &Document) -> Result<(), String> {
    let mut seen = 0;
    let mut stack = vec![doc.root()];
    while let Some(node) = stack.pop() {
        seen += 1;
        if seen > doc.len() {
            return Err("tree has a loop: more nodes reached than exist".into());
        }
        let mut prev: Option<NodeId> = None;
        for child in doc.children(node) {
            if doc.parent(child) != Some(node) {
                return Err("a child does not point to its parent".into());
            }
            if doc.prev_sibling(child) != prev {
                return Err("prev_sibling does not match the order".into());
            }
            if let Some(p) = prev
                && doc.next_sibling(p) != Some(child) {
                    return Err("next_sibling does not match the order".into());
                }
            prev = Some(child);
            stack.push(child);
        }
        if doc.last_child(node) != prev {
            return Err("last_child is not the last child".into());
        }
    }
    Ok(())
}

/// A style sheet, as a sheet and as a `style` attribute, on a small page.
fn fuzz_css(input: &[u8]) -> Result<(), String> {
    let sheet = String::from_utf8_lossy(input);
    let inline = sheet.replace(['\'', '&', '<'], " ");
    let page = format!("<div id=b class='a c'><ul><li>1<li class=a>2<li>3</ul><p style='{inline}'>x<b>y</b><a href=x>z</a></div>");
    let mut doc = tree::parse(&page);
    let mut rules = RuleSet::new((1280.0, 800.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    rules.add(&mut doc, &sheet, Origin::Author);
    let styles = rules.compute(&doc);
    std::hint::black_box(styles.dump(&doc));
    std::hint::black_box(cascade::imports(&mut doc, &sheet, (1280.0, 800.0)));
    Ok(())
}

/// Lay out a page with its `<style>` sheets. The fragments must make a tree (each one inside its parent), and every
/// place and size must be a number (no NaN).
fn fuzz_layout(input: &[u8]) -> Result<(), String> {
    let page = String::from_utf8_lossy(input);
    let mut doc = tree::parse(&page);
    let mut rules = RuleSet::new((800.0, 600.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    for source in cascade::sources(&doc, (800.0, 600.0)) {
        if let cascade::Source::Inline(text) = source {
            rules.add(&mut doc, &text, Origin::Author);
        }
    }
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (800.0, 600.0));
    let mut open: Vec<u32> = Vec::new();
    for (i, f) in layout.fragments.iter().enumerate() {
        while open.last().is_some_and(|&e| e as usize <= i) {
            open.pop();
        }
        if f.end as usize <= i || f.end as usize > layout.fragments.len() || open.last().is_some_and(|&e| f.end > e) {
            return Err(format!("fragment {i} ends at {}, outside its parent", f.end));
        }
        let r = f.rect;
        if [r.x, r.y, r.w, r.h].iter().any(|v| v.is_nan()) {
            return Err(format!("fragment {i} has NaN: {r:?}"));
        }
        if f.end as usize > i + 1 {
            open.push(f.end);
        }
    }
    if layout.height.is_nan() {
        return Err("page height is NaN".into());
    }
    std::hint::black_box(bare_layout::dump(&doc, &layout));
    Ok(())
}

/// Parse a URL. A good URL must stay the same when we write it down and parse it again.
fn fuzz_url(input: &[u8]) -> Result<(), String> {
    let text = String::from_utf8_lossy(input);
    let mut mid = text.len() / 2;
    while !text.is_char_boundary(mid) {
        mid -= 1;
    }
    let (first, second) = text.split_at(mid);
    for (base, link) in [(&*text, second), (first, &*text)] {
        let Ok(url) = Url::parse(base) else { continue };
        if !url.path.starts_with('/') {
            return Err(format!("path does not start with a slash: {:?}", url.path));
        }
        if url.host.is_empty() {
            return Err("empty host".into());
        }
        // Writing the URL down and reading it again gives the same URL. This covers both schemes and IPv6 hosts.
        let again = Url::parse(&url.to_string());
        if again.as_ref() != Ok(&url) {
            return Err(format!("not stable: {url:?} then {again:?}"));
        }
        if let Ok(joined) = url.join(link)
            && (!joined.path.starts_with('/') || joined.host.is_empty()) {
                return Err(format!("bad join: {joined:?}"));
            }
    }
    Ok(())
}

/// Decode and check a font file, then read the glyphs of the face that comes out. A file may fail, and may not panic or hang.
/// A face that passes the check gives no more than the limit of bytes, and its first glyphs can be read.
fn fuzz_font(input: &[u8]) -> Result<(), String> {
    let Some(font) = bare::fonts::decode(input) else { return Ok(()) };
    if font.len() > bare::fonts::MAX_FILE {
        return Err(format!("a font of {} bytes is over the limit", font.len()));
    }
    let face = ttf_parser::Face::parse(&font, 0).map_err(|e| format!("a checked font does not parse: {e}"))?;
    struct Sink(u32);
    impl ttf_parser::OutlineBuilder for Sink {
        fn move_to(&mut self, _: f32, _: f32) { self.0 += 1 }
        fn line_to(&mut self, _: f32, _: f32) { self.0 += 1 }
        fn quad_to(&mut self, _: f32, _: f32, _: f32, _: f32) { self.0 += 1 }
        fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32) { self.0 += 1 }
        fn close(&mut self) {}
    }
    let mut sink = Sink(0);
    for g in 0..face.number_of_glyphs().min(256) {
        let g = ttf_parser::GlyphId(g);
        std::hint::black_box((face.glyph_hor_advance(g), face.outline_glyph(g, &mut sink)));
    }
    for c in ['a', 'A', ' ', '\u{e9}', '\u{4e2d}', '\u{10ffff}'] {
        std::hint::black_box(face.glyph_index(c));
    }
    // The shaper tables of layout and paint (`FaceTables`): the default instance and one at a weight, a word on the table path or the
    // shaper, and its glyph list. A font that fails here fails the face: no panic and no hang.
    for coords in [&[][..], &[(*b"wght", 700.0), (*b"wdth", 75.0), (*b"opsz", 16.0)][..]] {
        let Ok(tables) = bare_layout::face_tables::FaceTables::new(font.clone(), coords) else { continue };
        let mut glyphs = Vec::new();
        for word in ["Hamburgefonstiv", "AVATAR fi fl", "caf\u{e9} \u{4e2d}\u{10ffff}", ""] {
            std::hint::black_box((tables.word_width(word), tables.unit_width(word, 0..word.len()), tables.has('a')));
            glyphs.clear();
            let _ = tables.glyphs(word, &mut glyphs);
        }
    }
    Ok(())
}
