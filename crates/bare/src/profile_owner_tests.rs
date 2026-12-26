//! One owner for each open profile in a process (`profile.rs`, `docs/internal/design-shared-profiles.md` section 7): sessions share the
//! live store, the last handle writes the rest, many threads lose nothing, a tab keeps the profile open, and the file formats stay.

use crate::browser_navigation_storage::{Permission, WebStorage};
use crate::profile::{Profile, Saver};
use crate::resources::test_server::{Reply, Server, serve};
use bare_net::cookie::Cookie;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("bare-owner-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn cookie(s: &WebStorage, name: &str, value: &str) {
    let jar = s.jar();
    let mut jar = jar.lock().unwrap();
    let now = jar.now();
    jar.insert(Cookie::new(name, value, "a.test", false, "/"), now);
}

fn cookie_value(st: &crate::browser_navigation_storage::StorageState, name: &str) -> Option<String> {
    st.cookies.iter().find(|c| c.name == name).map(|c| c.value.clone())
}

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap()
}

#[test]
fn sessions_of_one_profile_see_a_change_at_once() {
    let d = dir("live");
    let (a, b) = (Profile::open(&d).unwrap(), Profile::open(&d).unwrap());
    let (sa, sb) = (a.storage().unwrap(), b.storage().unwrap());
    cookie(&sa, "sid", "one");
    sa.set_item(false, "https://a.test", "k", "v1").unwrap();
    assert_eq!(cookie_value(&sb.export(), "sid").as_deref(), Some("one"));
    assert_eq!(sb.get_item(false, "https://a.test", "k").as_deref(), Some("v1"));
    // B replaces the cookie: A sees the new value, not its old one.
    cookie(&sb, "sid", "two");
    assert_eq!(cookie_value(&sa.export(), "sid").as_deref(), Some("two"));
    // A permission set in A shows in B. `sessionStorage` stays apart.
    assert!(sa.set_permission("https://a.test", "notifications", Some(Permission::Granted)));
    assert_eq!(sb.permission("https://a.test", "notifications"), Some(Permission::Granted));
    sa.set_item(true, "https://a.test", "s", "mine").unwrap();
    assert_eq!(sb.get_item(true, "https://a.test", "s"), None);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn the_last_handle_writes_the_rest_and_a_new_open_sees_it() {
    let d = dir("last");
    let a = Profile::open(&d).unwrap();
    let sa = a.storage().unwrap();
    let saver_a = Saver::new(a.clone(), sa.clone());
    let b = Profile::open(&d).unwrap();
    let sb = b.storage().unwrap();
    let saver_b = Saver::new(b, sb.clone());
    cookie(&sa, "sid", "from-a");
    drop((saver_a, sa, a));
    // A is gone. B replaces the cookie and closes, with no tick in between.
    cookie(&sb, "sid", "from-b");
    drop((saver_b, sb));
    let st = Profile::open(&d).unwrap().load().unwrap();
    assert_eq!(cookie_value(&st, "sid").as_deref(), Some("from-b"));
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn threads_that_change_different_things_lose_nothing() {
    let d = dir("threads");
    for round in 0..12 {
        let handles: Vec<_> = (0..3)
            .map(|t| {
                let d = d.clone();
                std::thread::spawn(move || {
                    let p = Profile::open(&d).unwrap();
                    let s = p.storage().unwrap();
                    let mut saver = Saver::new(p, s.clone());
                    for i in 0..40 {
                        s.set_item(false, &format!("https://t{t}.test"), &format!("r{round}i{i}"), "x").unwrap();
                        cookie(&s, &format!("c{t}"), &format!("{round}-{i}"));
                        saver.tick(Instant::now());
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        // Every thread is done and its handles are dropped: the files hold what all of them did, in this and the earlier rounds.
        let st = Profile::open(&d).unwrap().load().unwrap();
        for t in 0..3 {
            let items = &st.local.iter().find(|(o, _)| *o == format!("https://t{t}.test")).expect("the origin").1;
            for r in 0..=round {
                for i in 0..40 {
                    assert!(items.iter().any(|(k, _)| *k == format!("r{r}i{i}")), "lost t{t} r{r}i{i} after round {round}");
                }
            }
        }
        for t in 0..3 {
            assert_eq!(cookie_value(&st, &format!("c{t}")).as_deref(), Some(format!("{round}-39").as_str()), "cookie c{t} after round {round}");
        }
    }
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn an_open_races_with_the_last_drop_and_misses_nothing() {
    let d = dir("race");
    let p = Profile::open(&d).unwrap();
    let s = p.storage().unwrap();
    s.set_item(false, "https://a.test", "n", "0").unwrap();
    drop((s, p));
    for n in 1..=200 {
        // The thread opens while this one drops the only handle: it joins the owner, or it waits for its end and reads what it wrote.
        let p = Profile::open(&d).unwrap();
        let s = p.storage().unwrap();
        assert_eq!(s.get_item(false, "https://a.test", "n"), Some((n - 1).to_string()));
        s.set_item(false, "https://a.test", "n", &n.to_string()).unwrap();
        let d2 = d.clone();
        let opener = std::thread::spawn(move || {
            let q = Profile::open(&d2).unwrap();
            let t = q.storage().unwrap();
            t.get_item(false, "https://a.test", "n")
        });
        drop((s, p));
        assert_eq!(opener.join().unwrap(), Some(n.to_string()), "round {n}");
        // The thread dropped its handle too, so the owner ended again.
    }
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn two_profiles_share_nothing() {
    let (d1, d2) = (dir("iso1"), dir("iso2"));
    let (p1, p2) = (Profile::open(&d1).unwrap(), Profile::open(&d2).unwrap());
    let (s1, s2) = (p1.storage().unwrap(), p2.storage().unwrap());
    cookie(&s1, "sid", "one");
    s1.set_item(false, "https://a.test", "k", "v").unwrap();
    s1.set_permission("https://a.test", "notifications", Some(Permission::Granted));
    assert!(s2.export().cookies.is_empty());
    assert_eq!(s2.get_item(false, "https://a.test", "k"), None);
    assert_eq!(s2.permission("https://a.test", "notifications"), None);
    drop((s1, s2, p1, p2));
    assert!(Profile::open(&d2).unwrap().load().unwrap().cookies.is_empty());
    for d in [d1, d2] {
        let _ = std::fs::remove_dir_all(d);
    }
}

#[test]
fn a_tab_keeps_the_profile_open_and_its_change_is_saved_after_its_opener_ends() {
    let d = dir("tab");
    let p = Profile::open(&d).unwrap();
    let opener = p.storage().unwrap();
    let opener_saver = Saver::new(p.clone(), opener.clone());
    let st = opener.share();
    // What `Page::config_in` does for a state that holds a profile.
    let tab = WebStorage::for_state(Some(&st));
    let tab_saver = Saver::new(st.shared.as_ref().and_then(|s| s.profile().cloned()).expect("the tab holds the profile"), tab.clone());
    drop((opener_saver, opener, p, st));
    tab.set_item(false, "https://a.test", "from", "tab").unwrap();
    cookie(&tab, "sid", "tab");
    drop((tab_saver, tab));
    let st = Profile::open(&d).unwrap().load().unwrap();
    assert_eq!(st.local, vec![("https://a.test".to_string(), vec![("from".to_string(), "tab".to_string())])]);
    assert_eq!(cookie_value(&st, "sid").as_deref(), Some("tab"));
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_tick_that_finds_the_writer_busy_asks_to_be_called_again() {
    let d = dir("busy");
    let p = Profile::open(&d).unwrap();
    let s = p.storage().unwrap();
    let mut saver = Saver::new(p.clone(), s.clone());
    s.set_item(false, "https://a.test", "k", "v").unwrap();
    let now = Instant::now();
    let held = p.hold_writer();
    let due = saver.tick(now).expect("a due time, so that the change is not forgotten");
    assert!(due > now && due <= now + Duration::from_millis(100));
    drop(held);
    assert_eq!(saver.tick(due), None);
    assert!(d.join("local.bin").is_file(), "the next tick wrote it");
    let _ = std::fs::remove_dir_all(d);
}

/// A server with a page and a service worker for each of its origins. `/` registers `/sw.js`; `/gone` unregisters it.
fn sw_server(tag: &'static str) -> Server {
    let n = Arc::new(AtomicUsize::new(0));
    serve(move |path| match path {
        "/" => Reply::new(200, Some("text/html"), "<script>navigator.serviceWorker.register('/sw.js')</script>".to_string()),
        "/gone" => Reply::new(200, Some("text/html"), "<script>navigator.serviceWorker.getRegistration().then(function(r){ return r.unregister() })</script>".to_string()),
        "/sw.js" => {
            n.fetch_add(1, Ordering::Relaxed);
            Reply::js(match tag {
                "a" => "// worker a",
                _ => "// worker b",
            })
        }
        _ => Reply::new(404, Some("text/plain"), "no"),
    })
}

fn page_on(srv: &Server, path: &str, store: WebStorage) -> crate::browser_session::Session {
    let mut c = crate::browser_session::SessionConfig::new(&srv.url(path));
    c.virtual_clock = true;
    c.eval = crate::js_limits::EvalLimits { max_steps: 5_000_000, ..Default::default() };
    c.page.quiet = Duration::from_millis(100);
    c.storage = Some(store);
    crate::browser_session::Session::new(c)
}

#[test]
fn two_sessions_add_different_registrations_and_one_removes_its_own() {
    big(|| {
        let d = dir("workers");
        let (a, b) = (sw_server("a"), sw_server("b"));
        let p = Profile::open(&d).unwrap();
        let (sa, sb) = (p.storage().unwrap(), p.storage().unwrap());
        let (mut ta, mut tb) = (page_on(&a, "/", sa.clone()), page_on(&b, "/", sb.clone()));
        let (saver_a, saver_b) = (Saver::new(p.clone(), sa), Saver::new(p.clone(), sb));
        ta.run();
        tb.run();
        // Both are open: neither has written the whole list over the other.
        drop((saver_a, saver_b, ta, tb));
        drop(p);
        let scopes = |d: &PathBuf| {
            let mut v: Vec<_> = Profile::open(d).unwrap().load().unwrap().service_workers.into_iter().map(|r| (r.scope, r.text)).collect();
            v.sort();
            v
        };
        let mut want = vec![(a.url("/"), "// worker a".to_string()), (b.url("/"), "// worker b".to_string())];
        want.sort();
        assert_eq!(scopes(&d), want, "both registrations are saved");
        // Session C removes the registration of `a`; session D, open at the same time, only keeps `b`.
        let p = Profile::open(&d).unwrap();
        let (sc, sd) = (p.storage().unwrap(), p.storage().unwrap());
        let mut tc = page_on(&a, "/gone", sc.clone());
        let td = page_on(&b, "/", sd.clone());
        let (saver_c, saver_d) = (Saver::new(p.clone(), sc), Saver::new(p.clone(), sd));
        tc.run();
        drop((saver_c, saver_d, tc, td, p));
        assert_eq!(scopes(&d), vec![(b.url("/"), "// worker b".to_string())], "the removal of one leaves the other");
        let _ = std::fs::remove_dir_all(d);
    });
}

/// A file as an older build wrote it: the magic, the payload and the CRC, written by hand.
fn old_file(dir: &PathBuf, name: &str, magic: &[u8; 8], payload: &[u8]) {
    let mut b = magic.to_vec();
    b.extend_from_slice(payload);
    b.extend(crc32fast::hash(&b).to_le_bytes());
    std::fs::write(dir.join(name), b).unwrap();
}

#[test]
fn a_profile_written_by_the_old_code_opens() {
    let d = dir("old");
    std::fs::create_dir_all(&d).unwrap();
    let s = |out: &mut Vec<u8>, t: &str| {
        out.extend((t.len() as u32).to_le_bytes());
        out.extend(t.as_bytes());
    };
    // cookies: u32 count, (name, value, domain, path, flags, same site, f64 expires or NaN)
    let mut c = 1u32.to_le_bytes().to_vec();
    for t in ["sid", "old-token", "a.test", "/"] {
        s(&mut c, t);
    }
    c.extend([2, 2]);
    c.extend(f64::NAN.to_le_bytes());
    old_file(&d, "cookies.bin", b"bareck01", &c);
    // local: u32 origins, (origin, u32 items, (key, value))
    let mut l = 1u32.to_le_bytes().to_vec();
    s(&mut l, "https://a.test");
    l.extend(1u32.to_le_bytes());
    s(&mut l, "k");
    s(&mut l, "v");
    old_file(&d, "local.bin", b"barels01", &l);
    let p = Profile::open(&d).unwrap();
    let store = p.storage().unwrap();
    assert_eq!(cookie_value(&store.export(), "sid").as_deref(), Some("old-token"));
    assert_eq!(store.get_item(false, "https://a.test", "k").as_deref(), Some("v"));
    // A change that the new code writes still reads back.
    store.set_item(false, "https://a.test", "k2", "v2").unwrap();
    drop((store, p));
    let st = Profile::open(&d).unwrap().load().unwrap();
    assert_eq!(st.local[0].1.len(), 2);
    assert_eq!(cookie_value(&st, "sid").as_deref(), Some("old-token"));
    let _ = std::fs::remove_dir_all(d);
}
