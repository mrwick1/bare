//! `Memo::find` gives the answer of `locate::find` after every kind of change, and looks at a page that did not change once.

use super::Memo;
use crate::locate::{self, Cx, FINDS, Locator, Text};
use bare::page::Page;
use std::time::{Duration, Instant};

fn page(html: &str) -> Page {
    let url: String = html.bytes().map(|b| format!("%{b:02x}")).collect();
    let mut p = Page::open(&format!("data:text/html;charset=utf-8,{url}"), (300, 200)).expect("a page");
    let end = Instant::now() + Duration::from_secs(20);
    while p.loading() || !p.browser().is_some_and(|b| b.loaded()) {
        assert!(Instant::now() < end, "the page did not load");
        p.tick();
    }
    p
}

fn js(p: &mut Page, code: &str) {
    p.browser().unwrap().script_text(&format!("try {{ {code} }} catch (e) {{}}")).unwrap();
    p.touched();
}

fn next(seed: &mut u64, n: usize) -> usize {
    *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    (*seed >> 33) as usize % n
}

/// The search by text as it was: the text of every element is made, and the smallest elements that match are kept.
fn plain(p: &mut Page, t: &Text) -> (Vec<usize>, usize) {
    let all = p.query_all("*").unwrap();
    p.inspect(|doc, frame| {
        let cx = Cx::new(doc, &frame.styles);
        let hits: Vec<_> = all.iter().map(|h| h.node).filter(|&n| !cx.in_head(n) && t.matches(&cx.text(n))).collect();
        let holds = |n, m| std::iter::successors(doc.parent_or_host(m), |&x| doc.parent_or_host(x)).any(|x| x == n);
        let hits: Vec<_> = hits.iter().copied().filter(|&n| !hits.iter().any(|&m| holds(n, m))).collect();
        let (shown, hidden): (Vec<_>, Vec<_>) = hits.into_iter().partition(|&n| cx.rendered(n));
        (shown.into_iter().map(|n| n.index()).collect(), hidden.len())
    })
    .unwrap()
}

#[test]
fn a_text_is_found_as_when_the_text_of_every_element_is_made() {
    let open = [
        "<div>", "<p>", "<span>", "<b>", "<div style='display:none'>", "<div style='visibility:hidden'>", "<div aria-hidden=true>", "<noscript>", "<button>", "<label>", "<ul><li>",
        "<div><template shadowrootmode=open>go <slot></slot> on</template>", "<div><template shadowrootmode=open><p>go</p></template>", "<div><template shadowrootmode=open><slot name=a>fall go</slot></template>",
        "<div style='display:contents'>", "<b slot=a>",
    ];
    let leaf = ["go", "Go", " go on ", "g", "o", "on", "\u{3a3}\u{391}\u{3a3}", "&nbsp;go&nbsp;on", "<input type=submit value='go on'>", "<input value=go>", "<!-- go -->", "<script>go</script>", "<style>go</style>", "<br>", "<img alt=go>", "<textarea>go</textarea>"];
    let asked = ["go", "GO", "go on", "on", "g o", "", "o", "\u{3c3}\u{3b1}\u{3c2}", "none"];
    let mut seed = 11;
    let mut some = 0;
    for _ in 0..150 {
        let mut html = String::from("<!doctype html><title>go</title>");
        for _ in 0..next(&mut seed, 25) {
            html += match next(&mut seed, 5) {
                0 | 1 => open[next(&mut seed, open.len())],
                2 | 3 => leaf[next(&mut seed, leaf.len())],
                _ => ["</div>", "</p>", "</span>", "</b>"][next(&mut seed, 4)],
            };
        }
        let mut p = page(&html);
        for a in asked {
            for t in [Text::Is(a.into()), Text::Has(a.into())] {
                let old = plain(&mut p, &t);
                let f = locate::find(&mut p, &Locator::Text(t.clone())).unwrap();
                some += f.shown.len();
                assert_eq!((f.shown.iter().map(|h| h.node.index()).collect::<Vec<_>>(), f.hidden), old, "text{t} in {html}");
            }
        }
    }
    assert!(some > 500, "{some}");
}

const HTML: &str = "<!doctype html><style>.off, .o2 { display: none } .inv { visibility: hidden } #c:checked + p, #f:focus + p { display: none }</style>\
    <input id=c type=checkbox><p>Ready</p><input id=f><p id=q>x</p><button id=b class=off>Ready</button><label id=l>Name <input id=i></label><div id=d><i>wait</i></div><div id=h></div>";

#[test]
fn a_kept_answer_goes_when_the_page_changes() {
    let locs = [Locator::Text(Text::Is("Ready".into())), Locator::Role("button".into(), Some(Text::Is("Ready".into()))), Locator::Label(Text::Has("mail".into())), Locator::Placeholder(Text::Is("Mail".into())), Locator::Nth(Box::new(Locator::Text(Text::Has("read".into()))), 1)];
    let code = [
        "b.className = 'off'", "b.className = ''", "b.className = 'inv'", "b.textContent = 'Ready'", "b.firstChild && (b.firstChild.data = 'Wait')", "b.firstChild && (b.firstChild.data = 'Ready')", "b.setAttribute('aria-label', 'Ready')",
        "b.removeAttribute('aria-label')", "b.setAttribute('aria-hidden', 'true')", "b.removeAttribute('aria-hidden')", "i.setAttribute('aria-label', 'Mail')", "i.removeAttribute('aria-label')", "i.placeholder = 'Mail'", "i.placeholder = ''",
        "l.firstChild.data = 'Mail '", "l.firstChild.data = 'Name '", "c.checked = !c.checked", "f.focus()", "f.blur()", "d.setAttribute('role', 'button')", "d.removeAttribute('role')", "d.firstChild.textContent = 'Ready'", "d.firstChild.textContent = 'wait'",
        "h.shadowRoot || h.attachShadow({mode: 'closed'})", "h.innerHTML = '<p>Ready</p>'", "h.innerHTML = ''", "document.styleSheets[0].insertRule('#b { display: none }', 1)", "document.styleSheets[0].cssRules.length > 4 && document.styleSheets[0].deleteRule(1)",
        "var s = new CSSStyleSheet(); s.replaceSync('p { display: none }'); document.adoptedStyleSheets = [s]", "document.adoptedStyleSheets = []", "document.body.hidden = !document.body.hidden", "i.value = 'Mail'", "1", "1",
    ];
    let mut seed = 5;
    let (mut p, mut m) = (page(HTML), Memo::default());
    let mut none = 0;
    for step in 0..3000 {
        let c = code[next(&mut seed, code.len())];
        js(&mut p, c);
        // Mostly the same locator again and again, as a wait does.
        let loc = &locs[(step / 40) % locs.len()];
        let a = m.find(&mut p, loc).unwrap();
        let b = locate::find(&mut p, loc).unwrap();
        none += usize::from(b.shown.is_empty());
        assert_eq!((a.shown, a.hidden), (b.shown, b.hidden), "step {step}: {loc} after {c}");
    }
    assert!((500..2500).contains(&none), "{none}");
}

#[test]
fn a_page_that_does_not_change_is_searched_once() {
    let (mut p, mut m) = (page("<!doctype html><button>Wait</button><p>x</p>"), Memo::default());
    let loc = Locator::Role("button".into(), Some(Text::Is("Ready".into())));
    FINDS.with(|n| n.set(0));
    for _ in 0..10 {
        assert!(m.find(&mut p, &loc).unwrap().shown.is_empty());
        assert_eq!(m.near(&mut p, &loc).unwrap().0, "1 element(s) with role=button, none with that name");
    }
    let once = FINDS.with(|n| n.get());
    assert!(once <= 3, "{once} searches");
    js(&mut p, "document.querySelector('p').firstChild.data = 'y'");
    m.find(&mut p, &loc).unwrap();
    assert_eq!(FINDS.with(|n| n.get()), once + 1);
}

#[test]
fn an_animation_that_shows_the_element_ends_the_wait() {
    // It shows the element after 0.4 s and runs for 20 s: no event tells that the element is there.
    let html = "<!doctype html><style>@keyframes a { 0%, 2% { visibility: hidden } 2.1%, 100% { visibility: visible } } #a { animation: a 20s linear both }</style><p id=a>Ready</p>";
    let (mut p, mut m) = (page(html), Memo::default());
    let loc = Locator::Text(Text::Is("Ready".into()));
    let from = Instant::now();
    assert!(m.find(&mut p, &loc).unwrap().shown.is_empty());
    while m.find(&mut p, &loc).unwrap().shown.is_empty() {
        assert!(from.elapsed() < Duration::from_secs(15), "not seen");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn two_frames_with_equal_pages_have_their_own_answers() {
    let html = "<!doctype html><iframe srcdoc='<p>a</p>'></iframe><iframe srcdoc='<p>b</p>'></iframe>";
    let mut p = page(html);
    let end = Instant::now() + Duration::from_secs(20);
    let mut keys = Vec::new();
    while keys.len() < 2 {
        assert!(Instant::now() < end, "the frames did not load");
        p.tick();
        keys = (0..4).filter_map(|id| p.in_frame(id, |f| f.search_key()).flatten()).collect();
    }
    assert_ne!((keys[0].0, &keys[0].1), (keys[1].0, &keys[1].1));
}
