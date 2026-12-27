//! `document.write` from a script in the `head`: what belongs in the `body` goes there.

use crate::browser_loader_tests::{big, page, quick};

#[test]
fn a_write_from_the_head_puts_content_in_the_body() {
    big(|| {
        let html = "<head><script>var log=[]; for (const c of 'ab') document.write('<p id=' + c + '>' + c + '</p>'); document.write('<meta name=m>')</script><title>t</title></head><body><p id=tail>T</p>\
            <script>log.push([...document.body.children].slice(0, 4).map(e => e.id || e.name).join(), document.head.children.length)</script>";
        let (log, result, _) = page(html, vec![], quick());
        assert_eq!(result.script_throws, 0);
        assert_eq!(log, "a,b,m,tail|2");
    });
}

#[test]
fn a_write_of_head_content_stays_in_the_head() {
    big(|| {
        let html = "<head><script>var log=[]; document.write('<meta id=m><style id=s></style>')</script></head><body><script>log.push([...document.head.children].map(e => e.id).join())</script>";
        assert_eq!(page(html, vec![], quick()).0, ",m,s");
    });
}

#[test]
fn writes_into_an_empty_body_keep_their_order() {
    big(|| {
        let html = "<!doctype html><script>var log=[]; for (const c of 'abc') document.write('<p id=' + c + '>' + c + '</p>'); onload = () => log.push([...document.body.children].map(e => e.id).join())</script>\n";
        assert_eq!(page(html, vec![], quick()).0, "a,b,c");
    });
}
