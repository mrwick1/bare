//! `body_text` reads the tree. The script that it replaced gives the same answer.

use crate::run::body_text;
use bare::page::Page;

const SCRIPT: &str = "(function(){var o=[],n=0;(function f(e){for(var c=e.firstChild;c&&n<200;c=c.nextSibling){if(c.nodeType==3){var t=c.data.replace(/\\s+/g,' ').trim();if(t){o.push(t);n+=t.length}}else if(c.nodeType==1){var g=c.localName;if(g=='script'||g=='style'||g=='noscript'||g=='template')continue;if(/^(img|input|textarea|select|button|canvas|svg|video|iframe)$/.test(g)){o.push('['+g+']');n+=5}f(c);if(c.shadowRoot)f(c.shadowRoot)}}})(document.body||document.documentElement);return o.join(' ')})()";

fn page(html: &str) -> Page {
    let url: String = html.bytes().map(|b| format!("%{b:02x}")).collect();
    let mut p = Page::open(&format!("data:text/html;charset=utf-8,{url}"), (300, 200)).expect("a page");
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while p.loading() || !p.browser().is_some_and(|b| b.loaded()) {
        assert!(std::time::Instant::now() < end, "the page did not load");
        p.tick();
    }
    p
}

#[test]
fn the_text_is_the_one_of_the_script() {
    let part = [
        "word", " \n\t ", "\u{feff}", "&nbsp;", "two  words\n here", "<p>a<b>b</b> c</p>", "<script>var x = 1</script>", "<style>p { color: red }</style>", "<noscript>no</noscript>",
        "<template>t</template>", "<img alt=x>", "<button>go</button>", "<svg><text>s</text><style>q</style></svg>", "<!-- c -->", "<div><div> </div><i>deep</i></div>",
        "<div><template shadowrootmode=open>in <slot></slot></template>light</div>", "<select><option>o</select>", "<textarea>v</textarea>",
    ];
    let mut seed = 7usize;
    for case in 0..200 {
        let mut html = if case % 9 == 0 { String::from("<title>head</title>") } else { String::new() };
        for _ in 0..case % 7 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            html += part[(seed >> 33) % part.len()];
        }
        let mut p = page(&html);
        let old = p.browser().unwrap().script_text(SCRIPT).unwrap().1;
        assert_eq!(body_text(&mut p, 1000), crate::locate::norm(&old.replace('\u{feff}', " ")), "{html}");
        assert_eq!(body_text(&mut p, 1).is_empty(), old.trim().is_empty(), "{html}");
    }
}

#[test]
fn a_long_text_is_cut() {
    let mut p = page(&format!("<p>{}</p>", "word ".repeat(5_000)));
    assert_eq!(body_text(&mut p, 1), "word");
    assert!((200..210).contains(&body_text(&mut p, 200).len()));
}
