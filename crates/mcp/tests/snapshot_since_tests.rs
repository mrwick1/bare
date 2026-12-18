//! `snapshot` with `since` sends only what changed after the revision that the last snapshot or act printed.
//! Offline and headless, against pages that a test serves on loopback.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

struct Server {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    id: u64,
}

impl Server {
    fn start() -> Server {
        let mut child = Command::new(env!("CARGO_BIN_EXE_bare-mcp")).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let (stdin, stdout) = (child.stdin.take().unwrap(), BufReader::new(child.stdout.take().unwrap()));
        let mut s = Server { child, stdin, stdout, id: 0 };
        s.ask("initialize", json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "0"}}));
        writeln!(s.stdin, "{}", json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).unwrap();
        s
    }

    fn ask(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        writeln!(self.stdin, "{}", json!({"jsonrpc": "2.0", "id": self.id, "method": method, "params": params})).unwrap();
        let mut line = String::new();
        self.stdout.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    fn call(&mut self, name: &str, args: Value) -> (bool, String) {
        let r = self.ask("tools/call", json!({"name": name, "arguments": args}));
        (r["result"]["isError"] == true, r["result"]["content"][0]["text"].as_str().unwrap().to_string())
    }

    fn tool(&mut self, name: &str, args: Value) -> String {
        let (err, text) = self.call(name, args);
        assert!(!err, "{text}");
        text
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Serve `pages` (path, html) on loopback; gives the origin.
fn serve(pages: Vec<(&'static str, String)>) -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut c in listener.incoming().flatten() {
            let (mut head, mut b) = (Vec::new(), [0u8; 1]);
            while !head.ends_with(b"\r\n\r\n") && c.read(&mut b).unwrap_or(0) == 1 {
                head.push(b[0]);
            }
            let path = String::from_utf8_lossy(&head).split(' ').nth(1).unwrap_or("/").to_string();
            let body = pages.iter().find(|(p, _)| *p == path).map_or("", |(_, h)| h.as_str());
            let _ = write!(c, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        }
    });
    format!("http://127.0.0.1:{port}")
}

/// 80 buttons in a list (links would fold) and a button that renames the first one.
fn links_page() -> String {
    let links: String = (0..80).map(|i| format!("<li><button>Article number {i} about the news of the day</button></li>")).collect();
    format!("<!doctype html><title>Links</title><body><h1>News</h1><button onclick=\"document.querySelector('li button').textContent='Renamed'\">Go</button><ul>{links}</ul></body>")
}

/// The `d1:3` of the last `doc: d1 rev 3` line, or of `no change (d1 rev 3)`.
fn since_of(out: &str) -> String {
    let line = out.lines().rev().find(|l| l.starts_with("doc: ") || l.starts_with("no change (d")).unwrap_or_else(|| panic!("no revision in {out}"));
    let mut w = line.trim_end_matches(')').split_whitespace().rev();
    let rev = w.next().unwrap();
    w.next();
    format!("{}:{rev}", w.next().unwrap().trim_start_matches('('))
}

fn open(s: &mut Server, base: &str) {
    s.tool("open", json!({"session": "t", "url": format!("{base}/"), "snapshot": false, "timeout_ms": 30000}));
}

#[test]
fn unchanged_page_is_one_short_line() {
    let base = serve(vec![("/", links_page())]);
    let mut s = Server::start();
    open(&mut s, &base);
    let full = s.tool("snapshot", json!({"session": "t"}));
    assert!(full.len() > 4000, "the fixture outline is small: {}", full.len());
    let out = s.tool("snapshot", json!({"session": "t", "since": since_of(&full)}));
    assert!(out.starts_with("no change (d") && out.len() <= 200, "{out}");
    // The reply names the revision to send next.
    let again = s.tool("snapshot", json!({"session": "t", "since": since_of(&out)}));
    assert!(again.starts_with("no change (d"), "{again}");
}

#[test]
fn one_text_change_is_one_diff_line() {
    let base = serve(vec![("/", links_page())]);
    let mut s = Server::start();
    open(&mut s, &base);
    let full = s.tool("snapshot", json!({"session": "t"}));
    let go = full.lines().find(|l| l.contains("button \"Go\"")).unwrap().split(['[', ']']).nth(1).unwrap().to_string();
    s.tool("act", json!({"session": "t", "op": "click", "ref": go, "snapshot": false}));
    let out = s.tool("snapshot", json!({"session": "t", "since": since_of(&full)}));
    assert!(out.contains("*[e") && out.contains("button \"Renamed\"") && out.contains("of 83 lines changed)") && out.len() < 600, "{out}");
    assert!(!out.contains("reset:") && !out.contains("Article number 5 "), "{out}");
}

#[test]
fn another_document_or_revision_resets() {
    let base = serve(vec![("/", links_page()), ("/two", "<!doctype html><title>Two</title><body><button>Next</button></body>".into())]);
    let mut s = Server::start();
    open(&mut s, &base);
    let full = s.tool("snapshot", json!({"session": "t"}));
    let old = since_of(&full);
    let unknown = s.tool("snapshot", json!({"session": "t", "since": "d1:999"}));
    assert!(unknown.contains("reset: ") && unknown.contains("Article number 5 "), "{unknown}");
    s.tool("act", json!({"session": "t", "op": "goto", "url": format!("{base}/two"), "snapshot": false}));
    let out = s.tool("snapshot", json!({"session": "t", "since": old}));
    assert!(out.contains("reset: ") && out.contains("another document") && out.contains("button \"Next\""), "{out}");
}

#[test]
fn a_bad_since_is_an_error() {
    let base = serve(vec![("/", links_page())]);
    let mut s = Server::start();
    open(&mut s, &base);
    for bad in [json!({"since": "7"}), json!({"since": "d1:2", "root": "e1"}), json!({"since": "d1:2", "offset": 3})] {
        let mut args = json!({"session": "t"});
        args.as_object_mut().unwrap().extend(bad.as_object().unwrap().clone());
        let (err, text) = s.call("snapshot", args);
        assert!(err && text.contains("since"), "{text}");
    }
}

/// 120 buttons in a list, so that a bound cuts the outline (buttons do not fold, links do).
fn buttons_page() -> String {
    let buttons: String = (0..120).map(|i| format!("<li><button>Action number {i} of the toolbar</button></li>")).collect();
    format!("<!doctype html><title>Tools</title><body><h1>Tools</h1><ul>{buttons}</ul></body>")
}

#[test]
fn max_chars_bounds_the_whole_reply_and_the_cut_line_names_the_rest() {
    let base = serve(vec![("/", buttons_page())]);
    let mut s = Server::start();
    open(&mut s, &base);
    for max in [400, 1000, 3000] {
        let out = s.tool("snapshot", json!({"session": "t", "max_chars": max}));
        assert!(out.len() <= max, "{} chars for max {max}: {out}", out.len());
        let cut = out.lines().find(|l| l.contains("lines cut")).unwrap_or_else(|| panic!("no cut line in {out}"));
        assert!(cut.contains("snapshot root=e") && cut.contains("snapshot offset="), "{cut}");
    }
}

#[test]
fn the_cut_line_calls_reach_the_rest() {
    let base = serve(vec![("/", buttons_page())]);
    let mut s = Server::start();
    open(&mut s, &base);
    let out = s.tool("snapshot", json!({"session": "t", "max_chars": 1000}));
    let cut = out.lines().find(|l| l.contains("lines cut")).unwrap();
    let root = cut.split("root=").nth(1).unwrap().split([' ', ',']).next().unwrap().to_string();
    let offset: u64 = cut.split("offset=").nth(1).unwrap().split(' ').next().unwrap().parse().unwrap();
    // The root call gives the container with all its buttons, and it obeys max_chars too.
    let whole = s.tool("snapshot", json!({"session": "t", "root": root, "max_chars": 100_000}));
    assert!(whole.contains("Action number 119 of the toolbar") && !whole.contains("lines cut"), "{whole}");
    let bounded = s.tool("snapshot", json!({"session": "t", "root": root, "max_chars": 800}));
    assert!(bounded.len() <= 800 && bounded.contains("lines cut"), "{bounded}");
    // The offset call starts where the cut began.
    let next = s.tool("snapshot", json!({"session": "t", "offset": offset, "max_chars": 100_000}));
    assert!(next.contains("Action number 119 of the toolbar"), "{next}");
}

/// A reference-style page: an article and 6 navigation lists of 300 links each.
fn wiki_page() -> String {
    let navs: String = (0..6)
        .map(|n| {
            let links: String = (0..300).map(|i| format!("<li><a href=\"/n{n}/{i}\">Page {n}-{i} of the portal</a></li>")).collect();
            format!("<nav aria-label=\"Portal {n}\"><ul>{links}</ul></nav>")
        })
        .collect();
    format!("<!doctype html><title>Wiki</title><body><h1>Article</h1><form role=search><input aria-label=Search><button>Go</button></form><h2>History</h2><p>Text.</p>{navs}</body>")
}

/// The `eN` of each `-> snapshot root=eN` of the folded lines.
fn fold_roots(out: &str) -> Vec<String> {
    out.lines().filter(|l| l.contains("links x")).map(|l| l.rsplit("root=").next().unwrap().trim().to_string()).collect()
}

#[test]
fn folded_link_runs_shrink_a_reference_page_by_80_percent() {
    let base = serve(vec![("/", wiki_page())]);
    let mut s = Server::start();
    open(&mut s, &base);
    let out = s.tool("snapshot", json!({"session": "t", "max_chars": 1_000_000}));
    let roots = fold_roots(&out);
    assert_eq!(roots.len(), 6, "{out}");
    assert!(out.contains("links x300 (first 3: \"Page 0-0 of the portal\", \"Page 0-1 of the portal\", \"Page 0-2 of the portal\") -> snapshot root=e"), "{out}");
    // What the outline held before the fold: the same lines, as the `root` views of the runs give them.
    let folded: usize = out.lines().filter(|l| l.contains("links x")).map(|l| l.len() + 1).sum();
    let runs: usize = roots.iter().map(|r| s.tool("snapshot", json!({"session": "t", "root": r, "max_chars": 1_000_000})).len()).sum();
    let before = out.len() - folded + runs;
    assert!(out.len() * 5 <= before, "{} of {before} chars:\n{out}", out.len());
}

#[test]
fn a_folded_link_keeps_its_ref() {
    let base = serve(vec![("/", wiki_page())]);
    let mut s = Server::start();
    open(&mut s, &base);
    let out = s.tool("snapshot", json!({"session": "t", "max_chars": 1_000_000}));
    let list: u32 = fold_roots(&out)[0].trim_start_matches('e').parse().unwrap();
    // The fold hides the link lines, not the refs: link 10 of the first list is the 11th row after the list. No view of it is needed.
    let click = s.tool("act", json!({"session": "t", "op": "click", "ref": format!("e{}", list + 11), "snapshot": false}));
    assert!(click.starts_with("ok"), "{click}");
    let at = s.tool("eval", json!({"session": "t", "js": "location.pathname"}));
    assert!(at.contains("/n0/10"), "{at}");
}

#[test]
fn a_run_of_7_links_is_shown_and_a_run_of_8_is_folded() {
    let page = |n: usize| {
        let links: String = (0..n).map(|i| format!("<li><a href=\"/p{i}\">Item {i}</a></li>")).collect();
        format!("<!doctype html><title>t</title><body><ul>{links}</ul></body>")
    };
    let base = serve(vec![("/", page(7)), ("/eight", page(8))]);
    let mut s = Server::start();
    open(&mut s, &base);
    let seven = s.tool("snapshot", json!({"session": "t"}));
    assert!(!seven.contains("links x") && seven.contains("link \"Item 6\""), "{seven}");
    s.tool("act", json!({"session": "t", "op": "goto", "url": format!("{base}/eight"), "snapshot": false}));
    let eight = s.tool("snapshot", json!({"session": "t"}));
    assert!(eight.contains("links x8 (first 3: \"Item 0\", \"Item 1\", \"Item 2\") -> snapshot root=e") && !eight.contains("\"Item 7\""), "{eight}");
}

#[test]
fn a_changed_link_in_a_run_shows_on_its_own_line() {
    let links: String = (0..10).map(|i| format!("<li><a href=\"/p{i}\">Item {i}</a></li>")).collect();
    let page = format!("<!doctype html><title>t</title><body><button onclick=\"document.querySelectorAll('a')[5].textContent='Renamed'\">Go</button><ul>{links}</ul></body>");
    let base = serve(vec![("/", page)]);
    let mut s = Server::start();
    open(&mut s, &base);
    let first = s.tool("snapshot", json!({"session": "t"}));
    assert!(first.contains("links x10"), "{first}");
    s.tool("act", json!({"session": "t", "op": "click", "loc": "role=button name=\"Go\"", "snapshot": false}));
    let out = s.tool("snapshot", json!({"session": "t"}));
    assert!(out.contains("*[e") && out.contains("link \"Renamed\"") && !out.contains("links x"), "{out}");
}

#[test]
fn root_and_mode_all_do_not_fold() {
    let base = serve(vec![("/", wiki_page())]);
    let mut s = Server::start();
    open(&mut s, &base);
    let out = s.tool("snapshot", json!({"session": "t", "max_chars": 1_000_000}));
    let root = &fold_roots(&out)[0];
    let run = s.tool("snapshot", json!({"session": "t", "root": root, "max_chars": 1_000_000}));
    assert!(!run.contains("links x") && run.contains("Page 0-299 of the portal"), "{run}");
    let all = s.tool("snapshot", json!({"session": "t", "mode": "all", "max_chars": 1_000_000}));
    assert!(!all.contains("links x") && all.contains("Page 5-299 of the portal"), "{all}");
}

/// A news front page: a banner with a search form and a newsletter form, a main with 30 stories, a sidebar, a footer and a cookie dialog.
fn news_page() -> String {
    let nav: String = (0..8).map(|i| format!("<li><a href=\"/s{i}\">Section {i}</a></li>")).collect();
    let stories: String = (0..30)
        .map(|i| format!("<article><h2><a href=\"/story/{i}\">Story headline number {i} about something that happened today</a></h2><p>Summary {i}.</p><a href=\"/story/{i}/c\">{i} comments</a></article>"))
        .collect();
    let side: String = (0..10).map(|i| format!("<li><a href=\"/t{i}\">Trending topic {i}</a></li>")).collect();
    let foot: String = (0..20).map(|i| format!("<a href=\"/f{i}\">Footer link {i}</a> ")).collect();
    format!(
        "<!doctype html><title>The Daily Wire: breaking news, politics and sport</title><body>\
         <header><a href=\"/\">The Daily Wire</a><nav aria-label=Sections><ul>{nav}</ul></nav>\
         <form action=\"/search\" aria-label=\"Site search\"><input type=search aria-label=\"Search the site\"><button>Search</button></form>\
         <form action=\"/news\" aria-label=Newsletter><input type=email aria-label=\"Email address\"><button>Subscribe</button></form></header>\
         <main><h1>Top stories</h1>{stories}<h2>More from World</h2><h2>Sport</h2><h2>Business</h2><h2>Culture</h2><h2>Opinion</h2><h2>Science</h2></main>\
         <aside aria-label=Trending><h2>Trending</h2><ul>{side}</ul></aside><footer>{foot}</footer>\
         <div role=dialog aria-label=\"Cookie consent\"><p>We use cookies.</p><button>Accept all</button><button>Reject</button></div></body>"
    )
}

/// An open session on a small page, then a goto to the news page: gives the reply of that act.
fn goto_news(s: &mut Server, base: &str, extra: Value) -> String {
    s.tool("open", json!({"session": "t", "url": format!("{base}/two"), "snapshot": false, "timeout_ms": 30000}));
    s.tool("snapshot", json!({"session": "t"}));
    let mut args = json!({"session": "t", "op": "goto", "url": format!("{base}/")});
    args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    s.tool("act", args)
}

fn news_site() -> String {
    serve(vec![("/", news_page()), ("/two", "<!doctype html><title>Two</title><body><h1>Two</h1><button>Next</button></body>".into())])
}

#[test]
fn a_navigating_act_returns_a_short_card() {
    let base = news_site();
    let mut s = Server::start();
    let out = goto_news(&mut s, &base, json!({}));
    assert!(out.len() <= 600, "{} chars:\n{out}", out.len());
    for want in ["url: ", "title: The Daily Wire", "doc: d", "ready", "landmarks: ", "main", "headings: \"Top stories\"", "] form \"Site search\": [e", "] dialog \"Cookie consent\": [e", "snapshot for the full outline"] {
        assert!(out.contains(want), "{want} missing:\n{out}");
    }
    assert!(!out.contains("reset:") && !out.contains("Story headline number 3"), "{out}");
}

#[test]
fn the_refs_of_a_card_act_without_a_snapshot() {
    let base = news_site();
    let mut s = Server::start();
    let card = goto_news(&mut s, &base, json!({}));
    assert!(card.contains("snapshot for the full outline") && !card.contains("Story headline number 3"), "{card}");
    // `[e16] searchbox "Search the site"`: the ref sits before the role.
    let ref_of = |what: &str| {
        let at = card.find(what).unwrap_or_else(|| panic!("no {what} in {card}"));
        let start = card[..at].rfind("[e").unwrap() + 1;
        card[start..].split(']').next().unwrap().to_string()
    };
    let fill = s.tool("act", json!({"session": "t", "op": "fill", "ref": ref_of("searchbox \"Search the site\""), "text": "rust", "snapshot": false}));
    assert!(fill.starts_with("ok"), "{fill}");
    let value = s.tool("eval", json!({"session": "t", "js": "document.querySelector('input[type=search]').value"}));
    assert!(value.contains("rust"), "{value}");
    let click = s.tool("act", json!({"session": "t", "op": "click", "ref": ref_of("button \"Reject\""), "snapshot": false}));
    assert!(click.starts_with("ok"), "{click}");
}

#[test]
fn on_nav_outline_gives_the_full_outline_and_the_card_leaves_a_baseline() {
    let base = news_site();
    let mut s = Server::start();
    let out = goto_news(&mut s, &base, json!({"on_nav": "outline"}));
    assert!(out.contains("reset: new document") && out.contains("link \"Story headline number 3 about something that happened today\"") && !out.contains("snapshot for the full outline"), "{out}");
    let mut s = Server::start();
    let card = goto_news(&mut s, &base, json!({}));
    // The card counts as the baseline: nothing changed since it, and the full outline has no marks.
    let same = s.tool("snapshot", json!({"session": "t", "since": since_of(&card)}));
    assert!(same.starts_with("no change (d"), "{same}");
    let full = s.tool("snapshot", json!({"session": "t"}));
    assert!(full.contains("link \"Story headline number 3 about something that happened today\"") && !full.contains("*["), "{full}");
}

#[test]
fn an_act_that_does_not_navigate_still_gives_a_diff() {
    let page = "<!doctype html><title>t</title><body><button onclick=\"this.textContent='Done'\">Go</button><h1>Head</h1></body>".to_string();
    let base = serve(vec![("/", page)]);
    let mut s = Server::start();
    open(&mut s, &base);
    s.tool("snapshot", json!({"session": "t"}));
    let out = s.tool("act", json!({"session": "t", "op": "click", "loc": "role=button name=\"Go\""}));
    assert!(out.contains("button \"Done\"") && !out.contains("landmarks:"), "{out}");
}

#[test]
fn open_with_a_snapshot_gives_a_card_unless_on_nav_is_outline() {
    let base = news_site();
    let mut s = Server::start();
    let card = s.tool("open", json!({"session": "t", "url": format!("{base}/"), "snapshot": true, "timeout_ms": 30000}));
    assert!(card.contains("landmarks: ") && card.contains("snapshot for the full outline") && !card.contains("Story headline number 3"), "{card}");
    let outline = s.tool("open", json!({"session": "u", "url": format!("{base}/"), "snapshot": true, "on_nav": "outline", "timeout_ms": 30000}));
    assert!(outline.contains("Story headline number 3") && !outline.contains("landmarks: "), "{outline}");
}

#[test]
fn a_first_act_with_no_snapshot_returns_a_short_card() {
    let base = news_site();
    let mut s = Server::start();
    s.tool("open", json!({"session": "t", "url": format!("{base}/"), "snapshot": false, "timeout_ms": 30000}));
    let out = s.tool("act", json!({"session": "t", "op": "click", "loc": "role=button name=\"Reject\""}));
    assert!(out.len() <= 900, "{} chars:\n{out}", out.len());
    assert!(out.contains("snapshot for the full outline") && !out.contains("reset:") && !out.contains("Story headline number 3"), "{out}");
    // The card is the baseline: the next act gives a diff, not the outline.
    let next = s.tool("act", json!({"session": "t", "op": "click", "loc": "role=button name=\"Accept all\""}));
    assert!(!next.contains("Story headline number 3") && !next.contains("landmarks:"), "{next}");
    // on_nav: outline still asks for the outline.
    let mut s = Server::start();
    s.tool("open", json!({"session": "t", "url": format!("{base}/"), "snapshot": false, "timeout_ms": 30000}));
    let full = s.tool("act", json!({"session": "t", "op": "click", "loc": "role=button name=\"Reject\"", "on_nav": "outline"}));
    assert!(full.contains("reset: no earlier snapshot") && full.contains("Story headline number 3"), "{full}");
}
