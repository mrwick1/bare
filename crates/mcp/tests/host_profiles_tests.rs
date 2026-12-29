//! Sections 11.1 and 11.2 of `design-shared-profiles.md` through real processes: two agents (two `bare-mcp` processes) on one host.
#![cfg(target_os = "linux")] // The shared host is Linux only.
#[path = "host_common/mod.rs"]
mod common;
use common::{Env, alive, site};
use serde_json::json;

#[test]
fn two_agents_on_one_profile_see_each_others_login_at_once() {
    let (env, site) = (Env::new("login"), site());
    let (mut a, mut b) = (env.client(None), env.client(None));
    a.initialize();
    b.initialize();
    a.open("main", Some("work"), &format!("{}/set?v=one", site.origin));
    // The second process is not refused: the host owns the profile for both.
    let r = b.open("main", Some("work"), &format!("{}/echo", site.origin));
    assert!(r.contains("shared with 1 session"), "{r}");
    assert_eq!(site.cookies.lock().unwrap().last().unwrap(), "c=one", "the login of A is sent by B");
    // A token that B rotates is the one that A sends next.
    b.open("other", Some("work"), &format!("{}/set?v=two", site.origin));
    assert!(a.eval("main", "document.cookie").contains("c=two"));
    a.open("main", Some("work"), &format!("{}/echo", site.origin));
    assert_eq!(site.cookies.lock().unwrap().last().unwrap(), "c=two");
    // One host holds the profile: its pid is in the lock file, and it is not a client.
    let hosts = env.host_pids();
    assert_eq!(hosts.len(), 1, "{hosts:?}");
    let lock = std::fs::read_to_string(env.data.join("profiles").join("work").join("profile.lock")).unwrap();
    assert_eq!(lock.trim(), hosts[0].to_string());
    assert!(alive(hosts[0]) && ![a.pid(), b.pid()].contains(&hosts[0]));
    let _ = json!(null);
}

#[test]
fn two_agents_on_two_profiles_share_no_cookie_storage_or_private_reply() {
    let (env, site) = (Env::new("apart"), site());
    let (mut a, mut b) = (env.client(None), env.client(None));
    a.open("main", Some("one"), &format!("{}/set?v=mine", site.origin));
    a.eval("main", "localStorage.setItem('k', 'mine')");
    a.open("main", Some("one"), &format!("{}/private", site.origin));
    b.open("main", Some("two"), &format!("{}/echo", site.origin));
    assert_eq!(site.cookies.lock().unwrap().last().unwrap(), "", "a cookie crossed");
    assert!(b.eval("main", "String(localStorage.getItem('k'))").contains("null"));
    b.open("main", Some("two"), &format!("{}/private", site.origin));
    assert_eq!(*site.private_hits.lock().unwrap(), 2, "a private reply of one profile served the other");
}
