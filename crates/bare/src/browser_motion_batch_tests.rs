//! The tasks of one time are one step: a listener of one event does not take back the next event. The expected texts are from Chrome 159.

use crate::browser::*;
use crate::eng_new::Peek;

fn page(html: &str) -> Browser {
    let mut b = Browser::new(bare_html::tree::parse(html), Default::default(), Default::default(), Default::default()).expect("browser");
    b.use_virtual_clock_at(1000.0).unwrap();
    b
}

fn js(b: &mut Browser, src: &str) -> String {
    let v = b.run_script(src).expect("no limit");
    b.it.display(v)
}

#[test]
fn a_listener_that_removes_the_next_element_does_not_take_back_its_event() {
    let mut b = page("<!doctype html><style>i{display:block;height:9px;opacity:0;transition:opacity .1s}.a i{opacity:1}@keyframes k{to{opacity:.5}}b{animation:k .1s both}</style><div id=d><i id=i0></i><i id=i1></i><i id=i2></i></div><div id=q></div>");
    for read in ["", "; d.offsetWidth"] {
        js(&mut b, &format!("var log=[],$=i=>document.getElementById(i),d=$('d'),q=$('q');d.className='';d.innerHTML='<i id=i0></i><i id=i1></i><i id=i2></i>';
            for(const t of['run','start','end','cancel'])for(const e of d.children)e.addEventListener('transition'+t,()=>{{log.push(e.id+t);if(t=='end'&&e.id=='i0'){{$('i1').remove();$('i2').style.display='none'{read}}}}});
            d.offsetWidth;d.className='a'"));
        b.advance_time(300.0, 1000).expect("no limit");
        assert_eq!(js(&mut b, "log.join(' ')"), "i0run i0start i1run i1start i2run i2start i0end i1end i2end");
    }
    js(&mut b, "log=[];q.innerHTML='<b id=b0></b><b id=b1></b><b id=b2></b>';for(const e of q.children)for(const t of['start','end','cancel'])e.addEventListener('animation'+t,()=>{log.push(e.id+t);if(t=='start'&&e.id=='b0')$('b1').remove(),$('b2').style.display='none'})");
    b.advance_time(300.0, 1000).expect("no limit");
    assert_eq!(js(&mut b, "log.join(' ')"), "b0start b1start b2start b1cancel b2cancel b0end");
}

#[test]
fn an_animation_whose_name_goes_away_in_the_step_of_its_end_shows_nothing_more() {
    let mut b = page("<!doctype html><style>@keyframes k{to{opacity:.5}}.b{animation:k .1s both}</style><p class=b id=b0></p><p class=b id=b1></p>");
    js(&mut b, "var log=[],$=i=>document.getElementById(i);for(const i of['b0','b1'])$(i).addEventListener('animationend',()=>{log.push(i);$('b1').className='';$('b1').offsetWidth});$('b0').offsetWidth");
    b.advance_time(300.0, 1000).expect("no limit");
    assert_eq!(js(&mut b, "log+' '+getComputedStyle($('b0')).opacity+' '+getComputedStyle($('b1')).opacity"), "b0,b1 0.5 1");
    // It can start again.
    js(&mut b, "$('b1').className='b'");
    b.advance_time(300.0, 1000).expect("no limit");
    assert_eq!(js(&mut b, "log.join()"), "b0,b1,b1");
}

#[test]
fn listeners_that_change_the_page_do_not_style_it_for_each_event() {
    let mut b = page(&format!("<!doctype html><style>i{{opacity:0;transition:opacity .1s}}.a i{{opacity:1}}</style><div id=d>{}</div>", "<i>x</i>".repeat(300)));
    js(&mut b, "var n=0,d=document.getElementById('d');d.offsetWidth;d.addEventListener('transitionend',e=>{n++;e.target.title='x'});d.className='a'");
    let before = b.computed_stats().restyles;
    b.advance_time(300.0, 100_000).expect("no limit");
    assert_eq!(js(&mut b, "n"), "300");
    let ran = b.computed_stats().restyles - before;
    assert!(ran < 40, "{ran} restyles");
}
