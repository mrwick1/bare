//! bare: a browser written from scratch, to learn how browsers work.
//!
//! Usage: `cargo run -- http://example.com`
//!
//! It prints the DOM tree of the page. Add `--source` to print the source of the page instead,
//! `--styles` to print the computed style of each element, or `--layout` to print the place and size of each box.
//! `--resources` downloads the external scripts and style sheets of the page and lists them (see `resources.rs`).
//! `--run` loads the page and runs its classic scripts, its timers and `fetch` calls (see `browser_loader.rs`), then prints a short
//! sanitized status. It prints no source, headers, bodies or query strings.
//! `--paint=out.png page.html` paints a local file into a PNG of the window size, with no network (see `paint_file`).
//! `--window page.html` opens a window (Wayland, or Cocoa on a Mac) that shows the painted page (see `show_window`). `--window http://...` opens an
//! interactive one: scripts run, and the pointer and the keyboard work (see `page.rs`).
//! The page has the whole window. The top edge, a box and a strip of the pages come over it when asked for (`shell.rs`); `--no-chrome`: no edge and
//! no strip.
//! `--window` with no URL opens the tabs of the last window of the profile; with a URL, the URL opens after them in a new tab.
//! `--width=900` sets the width of the window (1280 if not given).
//! `--profile NAME` (or a path): the interactive window keeps its cookies and `localStorage` in that profile (`profile.rs`). The
//! default is the profile `default`; when another process holds it, the window runs in memory and says so on stderr.
//!
//! Comments compare Rust with JavaScript, because you know JS.

use bare_css::cascade::{self, Origin, RuleSet, Source};
use bare_html::{encoding, tree};
// The HTML crate: `encoding` turns bytes into text, and `tree` turns text into a DOM tree.
use bare_net::http;
// JS: like `import`. `bare_net` is another crate (package) in this project.
// It is listed in this crate's `Cargo.toml`, like a dependency in `package.json`.
use bare_url::Url;
use std::io::{Read, Write};

use bare::resources;
// Now we can write `Url` instead of `bare_url::Url`.

fn main() {
    let monitor = bare_observe::process::Process::from_env(false).unwrap_or_else(|e| { eprintln!("{e}"); std::process::exit(2) });
    let code = run_main();
    monitor.shutdown();
    std::process::exit(code);
}

fn run_main() -> i32 {
    // The program starts here.
    bare_net::parallel::limit_malloc_arenas(std::env::args().any(|a| a == "--window"));
    bare_os::fs::raise_open_files();
    bare::sysfonts::start();

    let args: Vec<String> = std::env::args().skip(1).collect();
    // All the words after the program name. JS: `process.argv.slice(2)`.
    let source = args.iter().any(|a| a == "--source");
    // Did the user type `--source`?
    let styles = args.iter().any(|a| a == "--styles");
    let layout = args.iter().any(|a| a == "--layout");
    let resources = args.iter().any(|a| a == "--resources");
    let run = args.iter().any(|a| a == "--run");
    let width = args
        .iter()
        .find_map(|a| a.strip_prefix("--width="))
        .and_then(|w| w.parse::<f32>().ok())
        .filter(|w| *w > 0.0);
    // `find_map`: the first flag that starts with `--width=`, without that start. JS: `args.find(...)?.slice(8)`.
    let viewport = (width.unwrap_or(VIEWPORT.0), VIEWPORT.1);
    let paint = args.iter().find_map(|a| a.strip_prefix("--paint="));
    let window = args.iter().any(|a| a == "--window");
    let profile_at = args.iter().position(|a| a == "--profile").map(|i| i + 1);
    let profile = profile_at.and_then(|i| args.get(i)).map(String::as_str).or_else(|| args.iter().find_map(|a| a.strip_prefix("--profile=")));
    let arg = match args.iter().enumerate().find(|&(i, a)| !a.starts_with("--") && Some(i) != profile_at).map(|(_, a)| a) {
        // Get the first word that is not a flag: the URL.
        // It may be missing. Rust makes us handle that case.
        // `match` is like `switch`, but it must handle every case.
        Some(a) => a,
        // The URL is there. Call it `a` and keep it.
        // `--window` with no URL: the tabs of the last window come back.
        None if window && paint.is_none() => return show_interactive(None, viewport, profile),
        None => {
            // The URL is missing.
            eprintln!("usage: bare <http://url>");
            // Print a help message. JS: `console.error(...)`.
            return 2;
            // Stop the program. A number other than 0 means "something went wrong".
        }
    };
    // `let` is like `const`: `arg` cannot change.

    if let Some(out) = paint {
        return paint_file(arg, out, viewport);
    }
    if window {
        return show_window(arg, viewport, profile);
    }
    if run {
        // The session loads the first document itself (one verified path for every document).
        if Url::parse(arg).is_err() {
            eprintln!("error: --run needs a valid URL");
            return 2;
        }
        return run_page(arg.to_string(), viewport);
    }
    let url = Url::parse(arg);
    let result = url
        .as_ref()
        // Split the URL into its parts. The `&` means "read it, but do not take it".
        // The answer is a `Result`: either a good value (`Ok`) or an error (`Err`).
        .map_err(|e| e.clone().into())
        // `|e| e.into()` is an arrow function: `e => e.into()`.
        // It changes the error into the kind of error that `http::get` uses.
        .and_then(|u| http::Client::new().get_stream(u));
    // If the URL was good, send the request and read the headers. The body is still on the connection.

    let mut streamed = match result {
        Ok(streamed) => streamed,
        Err(e) => {
            eprintln!("error: {e}");
            // It failed: print the error.
            return 1;
            // Stop with an error number.
        }
    };
    if streamed.response.status != 200 {
        eprintln!("status: {}", streamed.response.status);
        // A 404 page still has a body, so we print it. We also tell you the status.
    }
    let mut decoder = encoding::Decoder::new(streamed.response.header("content-type"));
    // Find the encoding of the page, and turn the bytes into text, piece by piece.
    let mut parser = tree::Parser::new();
    let mut out = std::io::stdout().lock();
    let mut piece = vec![0u8; 64 * 1024];
    // We read the body in pieces of 64 KB. Each piece goes on at once: to the screen (`--source`)
    // or to the parser. The whole page is never in memory as bytes, and never as text.
    // JS: like `for await (const chunk of response.body)`.
    loop {
        let n = match streamed.body.read(&mut piece) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => {
                eprintln!("error: {e}");
                return 1;
            }
        };
        let text = decoder.feed(&piece[..n]);
        if source {
            out.write_all(text.as_bytes()).ok();
        } else {
            parser.feed(&text);
        }
    }
    let text = decoder.finish();
    if source {
        out.write_all(text.as_bytes()).ok();
        out.write_all(b"\n").ok();
        // `--source`: print the page as it is. JS: `console.log(text)`.
    } else {
        parser.feed(&text);
        let mut doc = parser.finish();
        // Build the DOM tree.
        drop(out);
        if resources {
            let Ok(page) = url.as_ref() else {
                eprintln!("error: --resources needs a valid URL");
                return 2;
            };
            let (text, ok) = resources::report(&doc, page);
            print!("{text}");
            if !ok {
                return 1;
            }
        } else if styles {
            let computed = computed_styles(&mut doc, url.as_ref().ok(), viewport);
            print!("{}", computed.dump(&doc));
            // `--styles`: the style of each element.
        } else if layout {
            let computed = computed_styles(&mut doc, url.as_ref().ok(), viewport);
            let result = bare_layout::layout(&doc, &computed, viewport);
            print!("{}", bare_layout::dump(&doc, &result));
            // `--layout`: each box, with its place and size.
        } else {
            print!("{}", doc.dump());
            // Print the tree, one line for each node.
        }
    }
    0
}

/// The window is 1280 by 800 until module 5 has a window. `@media`, `vw`, `vh` and layout use it.
const VIEWPORT: (f32, f32) = (1280.0, 800.0);

/// `@import` goes this deep. A sheet that imports itself stops here.
const MAX_IMPORT_DEPTH: usize = 8;

/// Fetch a style sheet. One that fails gives `None`: the page still shows, like in a browser.
fn fetch_sheet(client: &mut http::Client, base: Option<&Url>, href: &str) -> Option<(Url, String)> {
    let fetched = base
        .ok_or_else(|| "no address for the page".to_string())
        .and_then(|p| p.join(href))
        .and_then(|u| client.get(&u).map(|r| (u, r)).map_err(|e| e.to_string()));
    match fetched {
        Ok((u, r)) if r.status == 200 => {
            Some((u, encoding::decode(&r.body, r.header("content-type"))))
        }
        Ok((_, r)) => {
            eprintln!("style sheet {href}: status {}", r.status);
            None
        }
        Err(e) => {
            eprintln!("style sheet {href}: {e}");
            None
        }
    }
}

/// Add a style sheet. The sheets that it imports go first, because an `@import` comes before the rules of the sheet.
fn add_sheet(
    rules: &mut RuleSet,
    doc: &mut bare_html::dom::Document,
    client: &mut http::Client,
    base: Option<&Url>,
    text: &str,
    layer: Option<&str>,
    depth: usize,
) {
    if depth < MAX_IMPORT_DEPTH {
        let imports = cascade::imports(doc, text, rules.viewport());
        for import in imports {
            if let Some((url, text)) = fetch_sheet(client, base, &import.href) {
                // A sheet that is imported in a layer, and imports another one in a layer, is in `outer.inner`.
                // (A layer with no name inside a layer is not kept apart: it is in the outer one.)
                let inner = match (layer, import.layer.as_deref()) {
                    (Some(outer), Some(name)) if !name.is_empty() => Some(format!("{outer}.{name}")),
                    (outer, None | Some("")) if outer.is_some() => outer.map(str::to_string),
                    (_, name) => name.map(str::to_string),
                };
                add_sheet(rules, doc, client, Some(&url), &text, inner.as_deref(), depth + 1);
            }
        }
    }
    rules.add_in_layer(doc, text, Origin::Author, layer);
}

/// Read the style sheets of the page (the `<style>` elements and the `<link rel=stylesheet>` that we can fetch),
/// and find the style of every element.
fn computed_styles(doc: &mut bare_html::dom::Document, page: Option<&Url>, viewport: (f32, f32)) -> cascade::Styles {
    let mut rules = RuleSet::new(viewport);
    rules.add(doc, cascade::UA_CSS, Origin::UserAgent);
    let mut client = http::Client::new();
    for source in cascade::sources(doc, viewport) {
        match source {
            Source::Inline(text) => add_sheet(&mut rules, doc, &mut client, page, &text, None, 0),
            Source::Link(href) => {
                if let Some((url, text)) = fetch_sheet(&mut client, page, &href) {
                    add_sheet(&mut rules, doc, &mut client, Some(&url), &text, None, 0);
                }
            }
        }
    }
    let styles = rules.compute(doc);
    bare_css::generated::sync(doc, &styles);
    styles
}

/// Load a page for `--paint` and `--window`: a local file, read with no network (its `<link>` style sheets are not
/// fetched, the `<style>` elements work), or an `http(s)` URL (its style sheets are fetched). It returns the parsed
/// document with its style, ready for layout.
fn load_page(arg: &str, viewport: (f32, f32)) -> Result<(bare_html::dom::Document, cascade::Styles), String> {
    let (text, url) = if arg.starts_with("http://") || arg.starts_with("https://") {
        let url = Url::parse(arg).map_err(|e| format!("{arg}: {e}"))?;
        let r = http::Client::new().get(&url).map_err(|e| format!("{arg}: {e}"))?;
        if r.status != 200 {
            eprintln!("status: {}", r.status);
        }
        (encoding::decode(&r.body, r.header("content-type")), Some(url))
    } else {
        (encoding::decode(&std::fs::read(arg).map_err(|e| format!("{arg}: {e}"))?, None), None)
    };
    let mut doc = bare_html::tree::parse(&text);
    let styles = computed_styles(&mut doc, url.as_ref(), viewport);
    Ok((doc, styles))
}

/// `--paint=OUT.png FILE.html`: lay out a page and write the picture of the window as a PNG.
fn paint_file(path: &str, out: &str, viewport: (f32, f32)) -> i32 {
    let (doc, computed) = match load_page(path, viewport) {
        Ok(page) => page,
        Err(e) => {
            eprintln!("error: {e}");
            return 1;
        }
    };
    let result = bare_layout::layout(&doc, &computed, viewport);
    let canvas = bare_paint::capture(&doc, &computed, &result, viewport.0 as u32, viewport.1 as u32);
    match bare_paint::png::write_file(&canvas, std::path::Path::new(out)) {
        Ok(()) => {
            println!("{out}: {}x{}, hash {:016x}", canvas.width, canvas.height, canvas.hash());
            0
        }
        Err(e) => {
            eprintln!("error: {out}: {e}");
            1
        }
    }
}

/// The page in the window. A new size computes the style again (`@media`, `vw`, `vh`), lays the page out at that size and
/// draws into the buffer of the window. A frame paints the layout of the last size.
struct Page {
    doc: bare_html::dom::Document,
    styles: cascade::Styles,
    /// The window size that `styles` was computed for.
    styled: (f32, f32),
    layout: Option<bare_layout::fragment::Layout>,
    painter: bare_paint::Painter,
    /// The window buffer in device pixels, and the device pixels for each CSS pixel.
    size: (u32, u32),
    scale: f32,
    /// For `BARE_WINDOW_STATS`: when the program started, and the time that the first frame was made.
    started: std::time::Instant,
    first_frame: Option<std::time::Duration>,
}

impl bare_window::App for Page {
    fn scale(&mut self, scale: f32) {
        self.scale = scale;
        self.painter.set_scale(scale);
    }

    fn resize(&mut self, width: u32, height: u32) {
        let vp = ((width as f32 / self.scale).round(), (height as f32 / self.scale).round());
        if vp != self.styled {
            self.styles = computed_styles(&mut self.doc, None, vp);
            self.styled = vp;
        }
        self.layout = Some(bare_layout::layout(&self.doc, &self.styles, vp));
        self.size = (width, height);
    }

    fn frame(&mut self, _: &mut bare_window::Control, out: &mut [u32]) -> bool {
        let layout = self.layout.as_ref().expect("the window calls `resize` before `frame`");
        self.painter.paint(&self.doc, &self.styles, layout, &mut bare_paint::canvas::Canvas::over(self.size.0, self.size.1, out));
        self.first_frame.get_or_insert_with(|| self.started.elapsed());
        true
    }
}

/// `--window PAGE`: open a window that shows the page, and run until it closes. With `BARE_WINDOW_STATS` set, print
/// the frame, buffer and wake-up counts and the time of the first frame to stderr when the window closes.
fn show_window(arg: &str, viewport: (f32, f32), profile: Option<&str>) -> i32 {
    if arg.starts_with("http://") || arg.starts_with("https://") {
        return show_interactive(Some(arg), viewport, profile);
    }
    let started = std::time::Instant::now();
    let (doc, styles) = match load_page(arg, viewport) {
        Ok(page) => page,
        Err(e) => {
            eprintln!("error: {e}");
            return 1;
        }
    };
    let config = bare_window::Config { title: format!("bare: {arg}"), app_id: "bare".into(), size: (viewport.0 as u32, viewport.1 as u32) };
    let mut page = Page { doc, styles, styled: viewport, layout: None, painter: bare_paint::Painter::new(), size: (1, 1), scale: 1.0, started, first_frame: None };
    let result = bare_window::Window::open(&config).and_then(|w| w.run(&mut page));
    match result {
        Ok(stats) => {
            if std::env::var_os("BARE_WINDOW_STATS").is_some() {
                eprintln!("{stats:?}, first frame {:?}", page.first_frame);
            }
            0
        }
        Err(e) => {
            eprintln!("error: {e}");
            1
        }
    }
}

/// `--window URL`: the page runs in a session (scripts, `fetch`, navigation), and the window sends pointer and keyboard
/// input to it (see `page.rs`). The VM needs a big stack, as for `--run`. With `BARE_WINDOW_STATS` set, print the counts.
fn show_interactive(url: Option<&str>, viewport: (f32, f32), profile: Option<&str>) -> i32 {
    bare_css::at_rules::set_prefers_dark(bare_os::scheme::prefers_dark());
    let url = url.map(str::to_string);
    let profile = match bare::profile::Profile::choose(profile) {
        Ok((p, note)) => {
            if !note.is_empty() {
                eprintln!("bare: {note}");
            }
            p
        }
        Err(e) => {
            eprintln!("error: {e}");
            return 2;
        }
    };
    bare::MEDIA_SOUND.store(true, std::sync::atomic::Ordering::Relaxed);
    // The sandbox goes on before the page thread starts, so that every later thread is limited too.
    #[cfg(target_os = "linux")]
    match bare::sandbox::enter(profile.as_ref().map(|p| p.dir())) {
        Ok(note) if note.is_empty() => {}
        Ok(note) => eprintln!("bare: {note}"),
        Err(e) => eprintln!("bare: {e}; the window runs without a sandbox"),
    }
    #[cfg(not(target_os = "linux"))]
    eprintln!("bare: this system has no sandbox yet; the window runs without one");
    let run = move || {
        let size = (viewport.0 as u32, viewport.1 as u32);
        // The tabs of the last window: a URL opens after them, as a new tab; with no URL the last current tab shows again.
        let mut tabs = profile.as_ref().and_then(|p| p.load_tabs()).unwrap_or_default();
        let (url, at) = match url {
            Some(u) => (u, tabs.tabs.len()),
            None if !tabs.tabs.is_empty() => (tabs.tabs.remove(tabs.cur).0, tabs.cur),
            None => ("about:blank".to_string(), 0),
        };
        let net = session_client();
        // The first page needs the HSTS hosts of the last window: the shell reads them only after the page opens.
        if let Some(p) = &profile {
            p.prime(&net);
        }
        let page = match bare::page::Page::open_in_with(&url, size, &net, None, None, profile, None) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("error: {e}");
                return 1;
            }
        };
        let mut shell = bare::shell::Shell::new(page, &url, net, size);
        shell.restore(tabs.tabs, at);
        if url == "about:blank" {
            shell.ask_address();
        }
        // `--no-chrome`: the keyboard-only window, with no edge and no strip.
        shell.set_chrome(!std::env::args().any(|a| a == "--no-chrome"));
        let config = bare_window::Config { title: format!("bare: {url}"), app_id: "bare".into(), size };
        let opened = bare_window::Window::open(&config).inspect(|w| {
            let waker = w.waker();
            shell.wake_on_done(move || waker.wake());
        });
        match opened.and_then(|w| w.run(&mut shell)) {
            Ok(stats) => {
                if std::env::var_os("BARE_WINDOW_STATS").is_some() {
                    eprintln!("{stats:?}, first frame {:?}", shell.page().first_frame);
                }
                0
            }
            Err(e) => {
                eprintln!("error: {e}");
                1
            }
        }
    };
    // AppKit wants the main thread. Its stack has 8 MiB, which is enough for a release build only.
    if cfg!(target_os = "macos") {
        return run();
    }
    let stack = if cfg!(debug_assertions) { 64 << 20 } else { 8 << 20 };
    let worker = std::thread::Builder::new().stack_size(stack).spawn(run);
    worker.map_or(1, |w| w.join().unwrap_or(1))
}

/// CPU time of this process (all threads), from `/proc/self/stat`. For `BARE_NET_TRACE` only.
fn cpu_us() -> u64 {
    let s = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
    let f: Vec<u64> = s.rsplit_once(')').map_or("", |x| x.1).split_whitespace().skip(11).take(2).filter_map(|v| v.parse().ok()).collect();
    f.iter().sum::<u64>() * 10_000
}

fn session_client() -> http::Client {
    http::Client::new().with_disk_cache(bare_os::cache_dir().map(|d| d.join("http")))
}

/// `--run`: a session over the real URL (document load, scripts, timers, `fetch`, navigations: `browser_session.rs`).
/// The VM needs a big stack: 8 MiB is the floor in release, a debug build uses more stack per frame.
/// Exit code: 0 settled or a budget ended it, 1 fatal or a failed load.
fn run_page(page: String, viewport: (f32, f32)) -> i32 {
    use bare::browser_session::{Session, SessionConfig, SessionStop};
    use bare::Stop;
    let stack = if cfg!(debug_assertions) { 64 << 20 } else { 8 << 20 };
    let worker = std::thread::Builder::new().stack_size(stack).spawn(move || {
        let mut cfg = SessionConfig::new(&page);
        cfg.client = Box::new(session_client);
        cfg.viewport = Some(viewport);
        let mut s = Session::new(cfg);
        let wall = std::time::Instant::now();
        let r = s.run();
        if bare_net::trace::on() {
            eprintln!("wall_us\t{}\ncpu_us\t{}", wall.elapsed().as_micros(), cpu_us());
            bare_net::trace::dump();
        }
        println!("stop: {:?}", r.stop);
        println!("documents {}, tasks {}, rounds {}", r.pages.len(), r.tasks, r.rounds);
        for (u, p) in r.urls.iter().zip(&r.pages) {
            println!("document {u}: stop {:?}, ready {}", p.stop, p.ready_state);
            println!("  scripts run {}, threw {}, load errors {}, fetches {}, script bytes {}", p.scripts_run, p.script_throws, p.load_errors, p.fetches, p.bytes);
            for d in &p.diagnostics {
                println!("  note: {d}");
            }
            if p.dropped_diagnostics > 0 {
                println!("  note: {} more not shown", p.dropped_diagnostics);
            }
        }
        if let Some(b) = s.browser() {
            for d in b.take_fetch_diagnostics() {
                println!("fetch: {d}");
            }
        }
        if matches!(r.stop, SessionStop::Page(Stop::Fatal(_)) | SessionStop::LoadFailed(_)) { 1 } else { 0 }
    });
    worker.map_or(1, |w| w.join().unwrap_or(1))
}
