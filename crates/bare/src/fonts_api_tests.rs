//! `document.fonts` and `FontFace` on the real face set: what a script sees of the faces that rules and scripts make, what `load()` and
//! `check()` do, and the events and promises. Pages run against a loopback server. The order of the events and the promises is the one
//! that Chrome 159 gave on the same pages (probe pages: `docs/internal/progress/2026-12-27-document-fonts.md`).
use crate::browser_session::SessionConfig;
use crate::eng_new::Peek;
use crate::page::Page;
use crate::resources::test_server::{serve, Reply, Server};

const LATO: &[u8] = include_bytes!("../../layout/tests/fonts/Lato-Regular-subset.ttf");

fn server(html: &'static str) -> Server {
    serve(move |path| match path.split('?').next().unwrap_or("") {
        "/" => Reply::new(200, Some("text/html"), html),
        "/l.ttf" => Reply::new(200, Some("font/ttf"), LATO),
        "/kid" => Reply::new(200, Some("text/html"), KID),
        "/pad.js" => Reply::new(200, Some("text/javascript"), "document.getElementById('t').offsetWidth"),
        "/junk.ttf" => Reply::new(200, Some("font/ttf"), b"not a font at all".to_vec()),
        _ => Reply::new(404, Some("text/plain"), "no"),
    })
}

fn run(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap();
}

fn open(s: &Server) -> Page {
    let mut p = Page::open_cfg(SessionConfig::new(&s.url("/")), (400, 100)).unwrap();
    let _ = p.wait_load(std::time::Duration::from_secs(5));
    p.frame_now();
    p
}

fn js(p: &mut Page, src: &str) -> String {
    let b = p.browser().expect("a document");
    let v = b.run_script(src).unwrap_or_else(|e| panic!("{src}: {e:?}"));
    b.it.display(v)
}

/// Tick the page until `cond` (a script expression) is true.
fn until(p: &mut Page, cond: &str) {
    for _ in 0..1000 {
        p.tick();
        if js(p, cond) == "true" {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("never true: {cond}\nlog: {}", js(p, "typeof log==='undefined'?'':log.join(' | ')"));
}

const FACES: &str = "<!doctype html><style>@font-face{font-family:A;src:url(l.ttf);font-weight:700}@font-face{font-family:'B b';src:url(gone.ttf)}@font-face{font-family:C;src:url(junk.ttf)} body{margin:0;font:40px A,sans-serif}</style><span id=t style='display:inline-block'>Wilfred AVATAR</span>";

#[test]
fn rule_faces_are_listed_in_sheet_order() {
    run(|| {
        let s = server(FACES);
        let mut p = open(&s);
        assert_eq!(js(&mut p, "document.fonts.size"), "3");
        assert_eq!(js(&mut p, "[...document.fonts].map(f=>f.family+':'+f.weight+':'+f.status).join()"), "A:700:loading,B b:normal:unloaded,C:normal:unloaded");
        assert_eq!(js(&mut p, "document.fonts.has([...document.fonts][1]) && [...document.fonts][0]===[...document.fonts][0]"), "true");
        let s = server("<!doctype html><p>x");
        let mut p = open(&s);
        assert_eq!(js(&mut p, "document.fonts.size+document.fonts.status"), "0loaded");
    });
}

#[test]
fn a_rule_face_cannot_be_deleted_and_clear_keeps_it() {
    run(|| {
        let s = server(FACES);
        let mut p = open(&s);
        assert_eq!(js(&mut p, "var f=[...document.fonts][0];document.fonts.delete(f)+','+(document.fonts.add(f)===document.fonts)+','+(document.fonts.clear()===undefined)+','+document.fonts.size"), "false,true,true,3");
        assert_eq!(js(&mut p, "var o=document.implementation.createHTMLDocument('o'),n='';try{o.fonts.add(f)}catch(e){n=e.name}n"), "InvalidModificationError");
    });
}

#[test]
fn load_fetches_the_face_and_the_promise_gives_it() {
    run(|| {
        let s = server(FACES);
        let mut p = open(&s);
        assert_eq!(js(&mut p, "var f=[...document.fonts][0],r='',log=[];var w0=t.offsetWidth;var pr=f.load();pr.then(v=>{r=(v===f)+f.status});f.status+(f.load()===pr)+(f.loaded===pr)"), "loadingtruetrue");
        until(&mut p, "r!==''");
        assert_eq!(js(&mut p, "r"), "trueloaded");
        assert_eq!(s.hits("/l.ttf"), 1);
        assert_ne!(js(&mut p, "t.offsetWidth"), js(&mut p, "String(w0)"), "the text uses the face");
    });
}

#[test]
fn a_failed_load_rejects_with_a_network_error() {
    run(|| {
        let s = server(FACES);
        let mut p = open(&s);
        assert_eq!(js(&mut p, "var g=[...document.fonts][1],r='';g.load().catch(e=>{r=e.name+g.status});g.loaded.catch(()=>{});g.status"), "loading");
        until(&mut p, "r!==''");
        assert_eq!(js(&mut p, "r"), "NetworkErrorerror");
        // A file that is not a font fails the same way.
        assert_eq!(js(&mut p, "var h=[...document.fonts][2],q='';h.load().catch(e=>{q=e.name+h.status});h.loaded.catch(()=>{});0"), "0");
        until(&mut p, "q!==''");
        assert_eq!(js(&mut p, "q"), "NetworkErrorerror");
    });
}

const BYTES: &str = "var buf,bf,w0,w1,r='';fetch('/l.ttf').then(r=>r.arrayBuffer()).then(b=>{buf=b;r='got'});0";

#[test]
fn a_face_from_bytes_is_loaded_at_once_and_draws_after_add() {
    run(|| {
        let s = server("<!doctype html><style>body{margin:0;font:40px B,sans-serif}</style><span id=t style='display:inline-block'>Wilfred AVATAR</span>");
        let mut p = open(&s);
        js(&mut p, BYTES);
        until(&mut p, "r==='got'");
        assert_eq!(js(&mut p, "bf=new FontFace('B',buf);var l='';bf.loaded.then(v=>{l=v===bf});w0=t.offsetWidth;bf.status+document.fonts.size"), "loaded0");
        // Not a member yet: no change. After `add`, the next read in the same turn sees the face.
        assert_eq!(js(&mut p, "var a=t.offsetWidth;document.fonts.add(bf);w1=t.offsetWidth;(a===w0)+','+(w1!==w0)+','+document.fonts.size"), "true,true,1");
        assert_eq!(js(&mut p, "document.fonts.check('40px B')"), "true");
        assert_eq!(js(&mut p, "document.fonts.delete(bf)+','+(t.offsetWidth===w0)+','+document.fonts.size"), "true,true,0");
        until(&mut p, "l===true");
        assert_eq!(s.hits("/l.ttf"), 1, "bytes need no request");
    });
}

#[test]
fn bad_bytes_make_an_error_face() {
    run(|| {
        let s = server("<!doctype html><p>x");
        let mut p = open(&s);
        assert_eq!(js(&mut p, "var r='';var f=new FontFace('Z',new Uint8Array([1,2,3,4]).buffer);f.loaded.catch(e=>{r=e.name});var v=new FontFace('Y',new Uint8Array(4));f.status+v.status"), "errorerror");
        until(&mut p, "r!==''");
        assert_eq!(js(&mut p, "r"), "SyntaxError");
        assert_eq!(js(&mut p, "var n='';f.load().catch(e=>{n=e.name});0"), "0");
        until(&mut p, "n!==''");
    });
}

#[test]
fn descriptors_follow_the_spec() {
    run(|| {
        let s = server("<!doctype html><p>x");
        let mut p = open(&s);
        assert_eq!(js(&mut p, "var n=new FontFace('N','url(l.ttf)');[n.family,n.style,n.weight,n.stretch,n.unicodeRange,n.display,n.sizeAdjust,n.ascentOverride,n.status].join()"), "N,normal,normal,normal,U+0-10FFFF,auto,100%,normal,unloaded");
        assert_eq!(js(&mut p, "n.weight='700';n.unicodeRange='u+25-ff, U+4??';n.stretch='75% 125%';n.weight+'|'+n.unicodeRange+'|'+n.stretch"), "700|U+25-FF, U+400-4FF|75% 125%");
        assert_eq!(js(&mut p, "var out=[];for(var [k,v] of [['weight','bogus'],['weight','1500'],['unicodeRange','zzz'],['display','x'],['sizeAdjust','-5%'],['variant','1x'],['featureSettings','liga'],['variationSettings','\"wght\"']]){try{n[k]=v;out.push('no')}catch(e){out.push(e.name)}}out.join()+n.weight"), "SyntaxError,SyntaxError,SyntaxError,SyntaxError,SyntaxError,SyntaxError,SyntaxError,SyntaxError700");
        assert_eq!(js(&mut p, "n.width='125%';n.stretch+','+n.width"), "125%,125%");
        // The constructor does not throw for a bad descriptor or source: the face is in error and `loaded` rejects.
        assert_eq!(js(&mut p, "var r=[];var a=new FontFace('A','url(l.ttf)',{weight:'zzz'}),b=new FontFace('B','bogus');a.loaded.catch(e=>r.push('a'+e.name));b.loaded.catch(e=>r.push('b'+e.name));a.status+b.status+a.weight"), "errorerrornormal");
        until(&mut p, "r.length===2");
        assert_eq!(js(&mut p, "r.join()"), "aSyntaxError,bSyntaxError");
        assert_eq!(js(&mut p, "var t='';try{new FontFace('A')}catch(e){t=e.name}t+new FontFace('','url(l.ttf)').status+new FontFace('serif','url(l.ttf)').family"), "TypeErrorunloaded\"serif\"");
        assert_eq!(js(&mut p, "new FontFace('L','local(Arial)').status"), "unloaded");
    });
}

#[test]
fn check_and_load_follow_the_state_of_the_faces() {
    run(|| {
        let s = server(FACES);
        let mut p = open(&s);
        assert_eq!(js(&mut p, "var f=document.fonts;[f.check('40px A'),f.check('bold 40px A'),f.check('40px Nobody'),f.check('40px sans-serif'),f.check('40px A','\\u0d15')].join()"), "false,false,true,true,false");
        assert_eq!(js(&mut p, "var e=[];for(var s of ['bogus','40px ','12px inherit']){try{f.check(s)}catch(x){e.push(x.name)}}e.join()"), "SyntaxError,SyntaxError,SyntaxError");
        assert_eq!(js(&mut p, "var r='',log=[];f.load('bold 40px A','x').then(a=>{r=a.length+':'+a[0].family+':'+a[0].status});f.status"), "loading");
        until(&mut p, "r!==''");
        assert_eq!(js(&mut p, "r+','+f.check('bold 40px A')"), "1:A:loaded,true");
        assert_eq!(js(&mut p, "var z='';f.load('40px Nobody').then(a=>{z=a.length});var y='';f.load('bogus').catch(e=>{y=e.name});var w='';f.load('40px \"B b\"').catch(e=>{w=e.name});0"), "0");
        until(&mut p, "z===0 && y==='SyntaxError' && w==='NetworkError'");
        // The face of the error counts as ended: it blocks nothing.
        assert_eq!(js(&mut p, "f.check('40px \"B b\"')"), "true");
    });
}

const EVENTS: &str = "<!doctype html><style>@font-face{font-family:A;src:url(l.ttf)}@font-face{font-family:Z;src:url(gone.ttf)} body{margin:0;font:40px A,sans-serif}</style>\
<span id=t style='display:inline-block'>Wilfred AVATAR</span>\
<script>var log=[],f=document.fonts,w=()=>document.getElementById('t').offsetWidth;\
f.addEventListener('loading',e=>log.push('loading:'+e.constructor.name+':'+e.fontfaces.length));\
f.addEventListener('loadingdone',e=>log.push('done:'+e.fontfaces.map(x=>x.family+x.status)+':'+f.status));\
f.addEventListener('loadingerror',e=>log.push('error:'+e.fontfaces.map(x=>x.family+x.status)));\
f.ready.then(()=>log.push('ready:'+f.status+':'+document.readyState+':'+(w()>0)));\
log.push('start:'+f.status);</script>";

#[test]
fn the_events_and_ready_come_in_the_order_of_chrome() {
    run(|| {
        let s = server(EVENTS);
        let mut p = open(&s);
        until(&mut p, "log.includes('ready:loaded:complete:true')");
        // The page's text asks for A: it loads, and `ready` waits for it and for the layout after it. Z is not asked for.
        assert_eq!(js(&mut p, "log.join(' ')"), "start:loaded loading:FontFaceSetLoadEvent:0 done:Aloaded:loaded ready:loaded:complete:true");
        assert_eq!(s.hits("/l.ttf"), 1);
        // A load that fails: `loadingerror` and `loadingdone` are two events of one batch, and `ready` comes after both.
        assert_eq!(js(&mut p, "log.length=0;var z=[...f].find(x=>x.family==='Z');z.load().catch(()=>log.push('rejected'));f.ready.then(()=>log.push('ready2:'+f.status));f.status"), "loading");
        until(&mut p, "log.includes('ready2:loaded')");
        assert_eq!(js(&mut p, "log.join(' ')"), "loading:FontFaceSetLoadEvent:0 rejected done::loaded error:Zerror ready2:loaded");
    });
}

#[test]
fn the_text_has_the_new_size_when_ready_resolves() {
    run(|| {
        let s = server(EVENTS);
        let mut p = open(&s);
        assert_eq!(js(&mut p, "var before=w(),at=0;f.ready.then(()=>{at=w()});before>0"), "true");
        until(&mut p, "at>0");
        assert_ne!(js(&mut p, "String(at)"), js(&mut p, "String(before)"));
    });
}

#[test]
fn a_new_rule_set_keeps_the_script_faces() {
    run(|| {
        let s = server("<!doctype html><style>@font-face{font-family:A;src:url(l.ttf)}</style><p>x");
        let mut p = open(&s);
        js(&mut p, BYTES);
        until(&mut p, "r==='got'");
        assert_eq!(js(&mut p, "bf=new FontFace('B',buf);document.fonts.add(bf);[...document.fonts].map(f=>f.family).join()"), "A,B");
        let v = p.fonts_version();
        // Another sheet with the same faces changes nothing.
        js(&mut p, "var st=document.createElement('style');st.textContent='p{color:red}';document.head.appendChild(st);0");
        p.frame_now();
        assert_eq!(p.fonts_version(), v);
        assert_eq!(js(&mut p, "[...document.fonts].map(f=>f.family).join()+document.fonts.check('10px B')"), "A,Btrue");
        // A sheet with one more face: the rule faces come first, the script face stays a member and stays loaded.
        js(&mut p, "st.textContent='@font-face{font-family:C;src:url(l.ttf)}';0");
        p.frame_now();
        assert_eq!(js(&mut p, "[...document.fonts].map(f=>f.family+':'+f.status).join()+document.fonts.has(bf)+document.fonts.check('10px B')"), "A:unloaded,C:unloaded,B:loadedtruetrue");
    });
}

#[test]
fn a_page_that_never_names_the_api_pays_nothing() {
    run(|| {
        let s = server(FACES);
        let mut p = open(&s);
        for _ in 0..5 {
            p.tick();
        }
        assert!(!p.fonts_watched(), "no source ran");
        js(&mut p, "document.fonts.size");
        assert!(p.fonts_watched());
    });
}

const CONNECTED: &str = "<!doctype html><head id=h><style id=st>@font-face{font-family:W;src:url(l.ttf)}</style></head><body><p id=t style='font:20px W'>Wilfred</p>\
<script src=pad.js></script>\
<script>var n='',e='',f=document.fonts;f.size;document.getElementById('h').removeChild(document.getElementById('st'));document.fonts.load(\"12px 'W'\").then(a=>{n=a.length},x=>{e=x.name});</script>";

#[test]
fn load_uses_the_rules_as_they_are_now() {
    run(|| {
        let s = server(CONNECTED);
        let mut p = open(&s);
        until(&mut p, "n===0 || e!==''");
        assert_eq!(js(&mut p, "n+e"), "0");
        assert_eq!(s.hits("/l.ttf"), 0);
    });
}

const TALL: &str = "<!doctype html><style>@font-face{font-family:A;src:url(l.ttf)}body{margin:0;font:40px A,sans-serif}</style><p>Wilfred AVATAR<p style='font:700 30px A'>Bold AVATAR<p style='height:900px'>x";

#[test]
fn a_face_that_no_text_uses_does_not_change_the_pixels() {
    run(|| {
        let s = server(TALL);
        let mut p = open(&s);
        js(&mut p, "var f=document.fonts;0");
        until(&mut p, "f.check('40px A') && f.status==='loaded'");
        p.frame_now();
        let want = p.paint().to_vec();
        js(&mut p, "scrollTo(0,300);0");
        p.paint();
        // A face that is not a member moves no version, so the kept display list is drawn again.
        js(&mut p, "var x=new FontFace('Q','url(gone.ttf)');x.weight='300';scrollTo(0,0);0");
        assert!(p.paint() == &want[..], "the text lost its face");
        js(&mut p, "scrollTo(0,300);0");
        p.paint();
        js(&mut p, "x.load().catch(()=>{});scrollTo(0,0);0");
        assert!(p.paint() == &want[..], "the text lost its face while another one loads");
    });
}

#[test]
fn a_loaded_face_stays_loaded_when_its_rule_goes() {
    run(|| {
        let s = server("<!doctype html><style id=st>@font-face{font-family:A;src:url(l.ttf)}</style><p>x");
        let mut p = open(&s);
        js(&mut p, "var a=[...document.fonts][0],ok=0;a.load().then(()=>{ok=1});0");
        until(&mut p, "ok===1 && a.status==='loaded'");
        assert_eq!(js(&mut p, "st.remove();document.fonts.size+a.status"), "0loaded");
    });
}

const KID: &str = "<!doctype html><style>@font-face{font-family:A;src:url(l.ttf)}body{font:20px A}</style><p id=t>kid<script>window.log=[]</script>";

#[test]
fn ready_resolves_in_a_frame_that_a_driver_reads() {
    run(|| {
        let s = server("<!doctype html><iframe src=kid></iframe>");
        let mut p = open(&s);
        let id = |p: &mut Page| (0..4).find(|&i| p.in_frame(i, |k| js(k, "String(document.getElementById('t')!==null && document.readyState)")).as_deref() == Some("complete"));
        let mut kid = None;
        for _ in 0..1000 {
            p.tick();
            kid = id(&mut p);
            if kid.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let kid = kid.expect("the frame loaded");
        p.in_frame(kid, |k| k.frame_now().is_some()).expect("a frame");
        p.in_frame(kid, |k| js(k, "document.getElementById('t').offsetWidth;document.fonts.ready.then(()=>{log.push('ready')});[...document.fonts][0].load().then(()=>log.push('ok'),()=>log.push('no'));0"));
        p.in_frame(kid, |k| k.frame_now().is_some()).expect("a frame");
        for _ in 0..400 {
            p.tick();
            if p.in_frame(kid, |k| js(k, "log.length")).as_deref() == Some("2") {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("{:?}", p.in_frame(kid, |k| js(k, "log.join()")));
    });
}

#[test]
fn loadingdone_names_a_script_face_that_loaded() {
    run(|| {
        let s = server("<!doctype html><script>var log=[],f=document.fonts;(async()=>{await f.ready;const x=new FontFace('T','url(l.ttf)');f.add(x);await x.load();log.push('loaded');f.addEventListener('loadingdone',e=>log.push(e.fontfaces.length+':'+(e.fontfaces[0]===x)),{once:true})})()</script>");
        let mut p = open(&s);
        until(&mut p, "log.length===2");
        assert_eq!(js(&mut p, "log.join()"), "loaded,1:true");
    });
}

#[test]
fn a_script_that_runs_while_the_page_loads_can_load_a_face() {
    run(|| {
        let s = server("<!doctype html><script>var r='';new FontFace('T','url(l.ttf)').load().then(x=>{r=x.status},e=>{r=e.name})</script>");
        let mut p = open(&s);
        until(&mut p, "r!==''");
        assert_eq!(js(&mut p, "r"), "loaded");
    });
}

#[test]
fn a_face_outside_the_set_does_not_move_the_set() {
    // The log is the one of Chrome 159 on this page.
    run(|| {
        let s = server("<!doctype html><script>var log=[],f=document.fonts;for(const t of ['loading','loadingdone','loadingerror'])f.addEventListener(t,e=>log.push(t+e.fontfaces.length));\
(async()=>{await f.ready;log.push('ready');const x=new FontFace('T','url(l.ttf)');const q=x.load();log.push('st '+f.status+' '+x.status);await q;log.push('loaded');f.add(x);log.push('added '+f.status);await f.ready;log.push('ready2 '+f.check('10px T'));setTimeout(()=>log.push('end'),50)})()</script>");
        let mut p = open(&s);
        until(&mut p, "log.includes('end')");
        assert_eq!(js(&mut p, "log.join(' | ')"), "ready | st loaded loading | loaded | added loaded | ready2 true | end");
    });
}
