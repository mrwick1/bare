//! `document.write` from a script: what a `head` script writes for the `body` goes there, and the scripts in the text run.

use crate::browser_loader_tests::{big, js, page, quick};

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

#[test]
fn a_written_script_runs_at_its_place() {
    big(|| {
        let html = "<head><script>var log=[]; document.addEventListener('DOMContentLoaded', () => log.push('dcl'))</script><script defer src=/d1.js></script>\
            <script>document.write('<script src=/b.js><\\/script><script defer src=/d2.js><\\/script><script async src=/a.js><\\/script><script>log.push(\"inline\")<\\/script>'); log.push('after')</script>\
            <script>log.push('next')</script><script defer src=/d3.js></script></head><body><script>log.push('body')</script></body>";
        let routes = ["/a.js", "/b.js", "/d1.js", "/d2.js", "/d3.js"].map(|p| js(p, &format!("log.push('{p}')"))).into();
        let (log, result, _) = page(html, routes, quick());
        assert_eq!(result.script_throws, 0);
        assert_eq!(log, "after,/b.js,inline,next,body,/d1.js,/d2.js,/d3.js,dcl,/a.js".replace(',', "|"));
    });
}

#[test]
fn a_written_script_can_write_a_script() {
    big(|| {
        let html = "<script>var log=[]; document.write('<script src=/b.js><\\/script>')</script><script>log.push('next')</script>";
        let b = js("/b.js", "log.push('b'); document.write('<script>log.push(\"c\")<\\/script>')");
        assert_eq!(page(html, vec![b], quick()).0, "b|c|next");
    });
}
