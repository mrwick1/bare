//! `ReadableStream.prototype.tee` (`shims/streams.js`). React reads the payload of a server component page through it.

use crate::browser_streams_shim_tests::{big, go, mk};

const ALL: &str = "async function all(n, s) { var r = s.getReader(); try { for (;;) { var x = await r.read(); if (x.done) break; out.push(n + x.value); } out.push(n + '.'); } catch (e) { out.push(n + '!' + e); } }";

#[test]
fn each_branch_gets_every_chunk() {
    big(|| {
        let r = go(&mut mk(), &format!("var out = []; {ALL} var s = new ReadableStream({{ start(c) {{ c.enqueue(1); c.enqueue(2); c.close(); }} }}); var t = s.tee(); out.push(t.length, s.locked, t[0] instanceof ReadableStream); all('a', t[0]).then(() => all('b', t[1]));"));
        assert_eq!(r, "2|true|true|a1|a2|a.|b1|b2|b.");
    });
}

#[test]
fn the_source_is_cancelled_when_both_branches_are() {
    big(|| {
        let r = go(&mut mk(), "var out = []; var s = new ReadableStream({ cancel(r) { out.push('c:' + r); } }); var t = s.tee(); t[0].cancel('x').then(() => out.push('one')); out.push('wait'); t[1].cancel('y').then(() => out.push('two'));");
        assert_eq!(r, "wait|c:x,y|one|two");
    });
}

#[test]
fn an_error_reaches_both_branches_and_a_locked_stream_throws() {
    big(|| {
        let r = go(&mut mk(), &format!("var out = []; {ALL} var c; var s = new ReadableStream({{ start(x) {{ c = x; }} }}); var t = s.tee(); all('a', t[0]); all('b', t[1]); c.error('bad'); try {{ s.tee(); }} catch (e) {{ out.push(e.name); }}"));
        assert!(r.starts_with("TypeError|") && r.contains("a!bad") && r.contains("b!bad"), "{r}");
    });
}

#[test]
fn the_body_of_a_response_can_be_teed() {
    big(|| {
        let r = go(&mut mk(), "var out = []; var t = new Response('hey').body.tee(); new Response(t[0]).text().then(x => { out.push(x); return new Response(t[1]).text(); }).then(x => out.push(x));");
        assert_eq!(r, "hey|hey");
    });
}
