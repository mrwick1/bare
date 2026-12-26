//! The rectangles of an inline element: what `getClientRects` and `getBoundingClientRect` give must not change when the index of
//! the fragments by node (`Layout::of`) and the second layout (`Layout::plain`) belong to the layout. The expected values were taken
//! from the code before that change.

use crate::browser::*;
use crate::eng_new::Peek;
use crate::eng_new::NewFault as Error;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

fn laid(body: &str) -> Browser {
    let mut b = Browser::new(tree::parse(&format!("<!doctype html><body style='margin:8px'>{body}</body>")), BrowserLimits::default(), EvalLimits { max_steps: 50_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    b.set_viewport(400.0, 300.0).expect("viewport");
    b
}

fn js(b: &mut Browser, src: &str) -> String {
    match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(Error::Unsupported(u)) => format!("unsupported:{u}"),
        Err(e) => format!("{e:?}"),
    }
}

/// The rectangles of a list as `x,y,wxh`, one after the other.
const R: &str = "function R(l){var o=[];for(var i=0;i<l.length;i++){var r=l[i];o.push(r.x+','+r.y+','+r.width+'x'+r.height)}return o.join(' ')} function B(e){var r=e.getBoundingClientRect();return r.x+','+r.y+','+r.width+'x'+r.height} function $(i){return document.getElementById(i)} ";

fn read(b: &mut Browser, src: &str) -> String {
    js(b, &format!("{R}{src}"))
}

#[test]
fn an_inline_that_wraps_over_three_lines_gives_one_rectangle_for_each_line() {
    let mut b = laid("<div style='width:70px'>x <a id=a href=#>aaa bbb ccc ddd eee fff</a> y</div><div style='width:70px'>x <a id=c href=#  style='background:#ccc'>aaa bbb ccc ddd eee fff</a></div>");
    assert_eq!(read(&mut b, "R($('a').getClientRects())"), "20.624000549316406,8,26.92799949645996x22 8,30,56.720001220703125x22 8,52,60.75200271606445x22 8,74,16.511999130249023x22");
    assert_eq!(read(&mut b, "B($('a'))"), "8,8,60.75199890136719x88");
    assert_eq!(read(&mut b, "R($('c').getClientRects())"), "20.624000549316406,96,26.927997589111328x22 8,118,56.720001220703125x22 8,140,60.75200271606445x22 8,162,16.511999130249023x22");
    assert_eq!(read(&mut b, "$('a').offsetWidth + ',' + $('a').offsetHeight"), "61,88");
}

#[test]
fn nested_inline_elements_each_give_their_own_rectangles() {
    let mut b = laid("<p style='width:120px'><span id=o>one <b id=i>two <i id=n>three four</i></b> five six</span> <u id=u>tail</u></p>");
    assert_eq!(read(&mut b, "['o','i','n','u'].map(function(k){return k+':'+R($(k).getClientRects())}).join(' ; ')"), "o:8,16,32.75199890136719x22 40.75199890136719,16,34.79999923706055x22 75.552001953125,16,43.599998474121094x22 8,38,33.74399948120117x22 41.74399948120117,38,55.36000061035156x22 ; i:40.75199890136719,16,34.79999923706055x22 75.552001953125,16,43.599998474121094x22 8,38,33.74399948120117x22 ; n:75.552001953125,16,43.599998474121094x22 8,38,33.74399948120117x22 ; u:101.26400756835938,38,23.007999420166016x22");
    assert_eq!(read(&mut b, "['o','i','n','u'].map(function(k){return B($(k))}).join(' ; ')"), "8,16,111.1520004272461x44 ; 8,16,111.1520004272461x44 ; 8,16,111.1520004272461x44 ; 101.26400756835938,38,23.007999420166016x22");
}

#[test]
fn an_inline_in_a_scroller_follows_the_scroll() {
    let mut b = laid("<div id=s style='width:150px;height:60px;overflow:auto'><div style='height:200px'><a id=a href=#>link text</a><br><br><br><a id=z href=#>far link</a></div></div><div style='height:900px'></div>");
    assert_eq!(read(&mut b, "R($('a').getClientRects()) + ' ; ' + R($('z').getClientRects())"), "8,8,59.88800048828125x22 ; 8,74,51.935997009277344x22");
    assert_eq!(read(&mut b, "$('s').scrollTop = 30; R($('a').getClientRects()) + ' ; ' + R($('z').getClientRects())"), "8,-22,59.88800048828125x22 ; 8,44,51.935997009277344x22");
    assert_eq!(read(&mut b, "window.scrollTo(0, 100); R($('a').getClientRects()) + ' ; ' + B($('z'))"), "8,-122,59.88800048828125x22 ; 8,-56,51.935997009277344x22");
}

#[test]
fn a_change_of_text_between_two_reads_in_one_script_shows_in_the_second() {
    let mut b = laid("<div style='width:90px'><a id=a href=#>short</a> <span id=t>tail</span></div>");
    assert_eq!(read(&mut b, "var o = [R($('a').getClientRects()), R($('t').getClientRects())]; $('a').firstChild.data = 'a much longer text that wraps'; o.push(R($('a').getClientRects()), R($('t').getClientRects())); o.join(' ; ')"), "8,8,39.61600112915039x22 ; 51.7760009765625,8,23.007999420166016x22 ; 8,8,55.552001953125x22 8,30,82.36799621582031x22 8,52,80.24000549316406x22 ; 8,74,23.007999420166016x22");
    assert_eq!(read(&mut b, "$('a').appendChild(document.createTextNode(' and more')); R($('a').getClientRects()) + ' ; ' + B($('t'))"), "8,8,55.552001953125x22 8,30,82.36799621582031x22 8,52,80.24000549316406x22 8,74,73.13600158691406x22 ; 8,96,23.007999420166016x22");
}

#[test]
fn a_change_of_style_between_two_reads_shows_in_the_second() {
    let mut b = laid("<div id=d style='width:200px'><a id=a href=#>aaa bbb ccc</a> <b id=b>bold</b></div>");
    assert_eq!(read(&mut b, "var o = [R($('a').getClientRects())]; $('a').style.fontSize = '30px'; o.push(R($('a').getClientRects()), R($('b').getClientRects())); $('d').style.width = '60px'; o.push(R($('a').getClientRects()), R($('b').getClientRects())); o.join(' ; ')"), "8,8,87.8080062866211x22 ; 8,8,164.63999938964844x41 ; 8,49,34.992000579833984x22 ; 8,8,50.4900016784668x41 8,49,55.349998474121094x41 8,90,43.20000076293945x41 ; 8,131,34.992000579833984x22");
}

#[test]
fn a_hidden_inline_has_no_rectangles_and_a_shown_one_has_them_again() {
    let mut b = laid("<p><a id=a href=#>one</a> <a id=h href=# style='display:none'>two</a> <a id=v href=# style='visibility:hidden'>three</a> <a id=x href=# hidden>four</a></p>");
    assert_eq!(read(&mut b, "['a','h','v','x'].map(function(k){return k+':'+$(k).getClientRects().length+':'+B($(k))}).join(' ; ')"), "a:1:8,16,28.591999053955078x22 ; h:0:0,0,0x0 ; v:1:40.75199890136719,16,40.31999969482422x22 ; x:0:0,0,0x0");
    assert_eq!(read(&mut b, "$('h').style.display = 'inline'; $('a').style.display = 'none'; ['a','h','v','x'].map(function(k){return k+':'+$(k).getClientRects().length+':'+B($(k))}).join(' ; ')"), "a:0:0,0,0x0 ; h:1:8,16,28.031999588012695x22 ; v:1:40.19200134277344,16,40.31999969482422x22 ; x:0:0,0,0x0");
}

#[test]
fn a_range_gives_the_rectangles_of_its_inline_children_and_text() {
    let mut b = laid("<p id=p style='width:110px'>start <a id=a href=#>link one</a> mid <b id=b>bold <i>it</i></b> end of the text</p>");
    assert_eq!(read(&mut b, "var r = document.createRange(); r.selectNodeContents($('p')); R(r.getClientRects()) + ' ; ' + B(r)"), "8,16,38.959999084472656x22 46.959999084472656,16,59.439998626708984x22 46.959999084472656,16,59.43999481201172x22 8,38,33.0880012512207x22 41.08799743652344,38,39.152000427246094x22 80.24000549316406,38,11.727999687194824x22 41.08799743652344,38,39.152000427246094x22 80.24000549316406,38,11.727996826171875x22 8,60,76.94400024414063x22 8,82,29.040000915527344x22 ; 8,16,98.39999389648438x88");
    assert_eq!(read(&mut b, "var r = document.createRange(); r.setStart($('p').firstChild, 2); r.setEnd($('b').firstChild, 3); R(r.getClientRects()) + ' ; ' + B(r)"), "21.439998626708984,16,25.520000457763672x22 46.959999084472656,16,59.439998626708984x22 46.959999084472656,16,59.43999481201172x22 8,38,33.0880012512207x22 41.08799743652344,38,24.87999725341797x22 ; 8,16,98.39999389648438x44");
    assert_eq!(read(&mut b, "var r = document.createRange(); r.selectNode($('a')); R(r.getClientRects())"), "46.959999084472656,16,59.439998626708984x22 46.959999084472656,16,59.43999481201172x22");
}

#[test]
fn a_br_and_an_empty_span_read_twice_see_the_new_layout_the_second_time() {
    let mut b = laid("<div id=d style='width:200px'>aa<br id=br>bb<span id=e></span>cc</div>");
    let all = "['br','e'].map(function(k){return k+':'+R($(k).getClientRects())}).join(' ; ') + ' ; ' + B($('br'))";
    assert_eq!(read(&mut b, all), "br:25.95199966430664,8,0x22 ; e:27.68000030517578,30,0x22 ; 25.95199966430664,8,0x22");
    assert_eq!(read(&mut b, all), "br:25.95199966430664,8,0x22 ; e:27.68000030517578,30,0x22 ; 25.95199966430664,8,0x22");
    // A new text before them moves them. The second layout must come from the new page layout.
    assert_eq!(read(&mut b, &format!("var o = [{all}]; $('d').insertBefore(document.createTextNode('0123456789 0123456789 0123456789 0123456789 '), $('d').firstChild); o.push({all}); o.join(' || ')")), "br:25.95199966430664,8,0x22 ; e:27.68000030517578,30,0x22 ; 25.95199966430664,8,0x22 || br:25.95199966430664,52,0x22 ; e:27.68000030517578,74,0x22 ; 25.95199966430664,52,0x22");
    b.set_viewport(100.0, 300.0).expect("viewport");
    assert_eq!(read(&mut b, all), "br:25.95199966430664,52,0x22 ; e:27.68000030517578,74,0x22 ; 25.95199966430664,52,0x22");
    assert_eq!(read(&mut b, "var r = document.createRange(); r.selectNodeContents($('d')); R(r.getClientRects())"), "8,8,187.1999969482422x22 8,30,187.1999969482422x22 8,52,17.95199966430664x22 25.95199966430664,52,0x22 8,74,19.68000030517578x22 27.68000030517578,74,0x22 27.68000030517578,74,15.360000610351563x22");
}

#[test]
fn the_rectangles_of_many_inline_elements_in_a_loop_match_one_by_one() {
    let body: String = (0..40).map(|i| format!("<a href=#>link {i}</a> <br>")).collect();
    let mut b = laid(&format!("<div id=d style='width:150px'>{body}</div>"));
    assert_eq!(read(&mut b, "var o = [], e = document.querySelectorAll('a, br'); for (var i = 0; i < e.length; i += 7) o.push(R(e[i].getClientRects())); o.join(' ; ')"), "8,8,40x22 ; 52.15999984741211,74,0x22 ; 8,162,40x22 ; 61.3120002746582,228,0x22 ; 8,316,49.152000427246094x22 ; 61.3120002746582,382,0x22 ; 8,470,49.152000427246094x22 ; 61.3120002746582,536,0x22 ; 8,624,49.152000427246094x22 ; 61.3120002746582,690,0x22 ; 8,778,49.152000427246094x22 ; 61.3120002746582,844,0x22");
}

/// An inline element in the document of an iframe (its own layout).
#[test]
fn an_inline_in_a_child_frame_gives_its_rectangles() {
    use crate::browser_session::*;
    use crate::resources::test_server::{Reply, serve};
    use std::time::Duration;
    let got = std::thread::Builder::new().stack_size(64 << 20).spawn(|| {
        let srv = serve(|path| match path {
            "/" => Reply::new(200, Some("text/html; charset=utf-8"), "<!doctype html><script>localStorage.log = ''; addEventListener('message', function (e) { localStorage.log += e.data })</script><iframe srcdoc=\"<div style='width:60px'>x <span id=s>aaa bbb ccc</span> <b id=b></b></div><script>function R(l){var o=[];for(var i=0;i<l.length;i++){var r=l[i];o.push(r.x+','+r.y+','+r.width+'x'+r.height)}return o.join(' ')};var s=document.getElementById('s');var o=[R(s.getClientRects())];s.firstChild.data='aaa bbb ccc ddd eee';o.push(R(s.getClientRects()));o.push(R(document.getElementById('b').getClientRects()));parent.postMessage(o.join(' ; '), '*')</script>\"></iframe>"),
            _ => Reply::new(404, Some("text/plain"), "no"),
        });
        let mut c = SessionConfig::new(&srv.url("/"));
        c.virtual_clock = true;
        c.eval = EvalLimits { max_steps: 5_000_000, ..Default::default() };
        c.page.quiet = Duration::from_millis(100);
        let mut s = Session::new(c);
        let r = s.run();
        assert_eq!(r.stop, SessionStop::Page(crate::browser_loader::Stop::Settled), "{r:?}");
        s.storage().get_item(false, &srv.url(""), "log").unwrap_or_default()
    }).unwrap().join().unwrap();
    assert_eq!(got, "20.624000549316406,8,26.92799949645996x22 8,30,56.720001220703125x22 ; 20.624000549316406,8,26.92799949645996x22 8,30,56.720001220703125x22 8,52,29.520000457763672x22 8,74,27.07200050354004x22 ; 39.23200225830078,74,0x22");
}

#[test]
fn many_reads_of_one_layout_build_the_index_once() {
    let body: String = (0..60).map(|i| format!("<a href=# id=a{i}>link {i}</a> ")).collect();
    let mut b = laid(&format!("<div style='width:200px'>{body}</div>"));
    let before = bare_layout::fragment::index_builds();
    assert_eq!(js(&mut b, "var n = 0; for (var i = 0; i < 60; i++) { var e = document.getElementById('a' + i); n += e.getClientRects().length + (e.getBoundingClientRect().width > 0) } n"), "127");
    assert_eq!(bare_layout::fragment::index_builds() - before, 1);
    // A change makes a new layout, and the next reads build one more index.
    assert_eq!(js(&mut b, "document.getElementById('a0').firstChild.data = 'changed'; for (var i = 0; i < 60; i++) document.getElementById('a' + i).getClientRects(); 1"), "1");
    assert_eq!(bare_layout::fragment::index_builds() - before, 2);
}

#[test]
fn many_reads_of_a_br_run_the_second_layout_once() {
    let body: String = (0..30).map(|i| format!("l{i}<br>")).collect();
    let mut b = laid(&format!("<div>{body}</div>"));
    let before = bare_layout::fragment::index_builds();
    assert_eq!(js(&mut b, "var n = 0, e = document.querySelectorAll('br'); for (var i = 0; i < e.length; i++) n += e[i].getClientRects().length; n"), "30");
    // The page layout and the layout with every inline box: one index for each.
    assert_eq!(bare_layout::fragment::index_builds() - before, 2);
    // More reads of the same layouts run no layout and build no index.
    let after = b.geometry_stats().layouts;
    assert_eq!(js(&mut b, "var n = 0, e = document.querySelectorAll('br'); for (var i = 0; i < e.length; i++) n += e[i].getClientRects().length; n"), "30");
    assert_eq!(b.geometry_stats().layouts, after);
    assert_eq!(bare_layout::fragment::index_builds() - before, 2);
}
