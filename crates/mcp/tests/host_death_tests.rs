//! Sections 11.3 and 11.4 of `design-shared-profiles.md` through real processes: the host dies (`kill -9`), or one client dies in a call.
#![cfg(target_os = "linux")] // The shared host is Linux only.
#[path = "host_common/mod.rs"]
mod common;
use common::{Client, Env, alive, kill9, site};
use serde_json::json;

const SLOW: &str = "fetch('SITE/private').then(() => new Promise(r => setTimeout(() => r('late'), 4000)))";

#[test]
fn a_dead_host_ends_the_open_call_with_an_error_and_the_next_call_works_with_the_login_kept() {
    let (env, site) = (Env::new("death"), site());
    let mut a = env.client(None);
    a.open("main", Some("work"), &format!("{}/set?v=kept", site.origin));
    let host = env.lock_pid().expect("a host");
    // A call that is in the page when the host dies. It has sent one request to the site.
    a.send_call(7, "eval", json!({"session": "main", "js": SLOW.replace("SITE", &site.origin)}));
    while *site.private_hits.lock().unwrap() == 0 {
        std::thread::yield_now();
    }
    kill9(host);
    let (id, text, err) = a.reply();
    assert!(id == 7 && err, "{text}");
    assert!(text.contains("may have been sent") && text.contains("look at the page"), "{text}");
    // The next call starts a new host. The old session is gone, and the text says why.
    let (text, err) = a.try_call("eval", json!({"session": "main", "js": "1"}));
    assert!(err && text.contains("ended with the browser") && text.contains("open it again"), "{text}");
    // The login is still there, and the call that was open has not been sent again.
    a.open("main", Some("work"), &format!("{}/echo", site.origin));
    assert_eq!(site.cookies.lock().unwrap().last().unwrap(), "c=kept");
    assert_eq!(*site.private_hits.lock().unwrap(), 1, "the open call was sent again");
    let new_host = env.lock_pid().expect("a new host");
    assert!(new_host != host && alive(new_host));
}

#[test]
fn a_client_gets_its_own_process_after_three_deaths_in_a_minute() {
    let env = Env::new("deaths");
    let mut a = env.client(None);
    for _ in 0..3 {
        a.open("main", None, "data:text/html,<p>x</p>");
        kill9(env.lock_pid().expect("a host"));
        // The call that follows notices the death and goes to a new host, or to the own process after the third.
        let _ = a.try_call("sessions", json!({}));
    }
    let r = a.open("main", None, "data:text/html,<p>y</p>");
    assert!(r.contains("host: not used:") && r.contains("3 times"), "{r}");
    assert!(env.host_pids().iter().all(|p| !alive(*p)), "a host is still alive");
}

#[test]
fn a_client_that_dies_in_a_call_leaves_the_pages_of_the_other_client_going() {
    let (env, site) = (Env::new("clientdeath"), site());
    let (mut a, mut b) = (env.client(None), env.client(None));
    a.open("main", None, &format!("{}/page", site.origin));
    b.open("main", None, "data:text/html,<title>b</title>");
    let host = env.lock_pid().expect("a host");
    a.send_call(3, "eval", json!({"session": "main", "js": "new Promise(r => setTimeout(() => r('x'), 3000))"}));
    b.send_call(4, "eval", json!({"session": "main", "js": "new Promise(r => setTimeout(() => r(document.title), 1500))"}));
    kill9(a.pid());
    let (id, text, err) = b.reply();
    assert!(id == 4 && !err && text.contains('b'), "{text}");
    assert!(alive(host), "the host died with one client");
    assert!(b.eval("main", "document.title").contains('b'));
    assert!(b.open("again", None, "data:text/html,<p>z</p>").contains("ok"));
    drop(Client::from(env.command(None)));
}

#[test]
fn a_new_host_has_the_tool_list_setting_of_the_agent() {
    let env = Env::new("toolsetting");
    let mut a = Client::from({
        let mut c = env.command(None);
        c.env_remove("BARE_MCP_TOOLS");
        c
    });
    let names = |a: &mut Client| a.raw(json!({"jsonrpc": "2.0", "id": 90, "method": "tools/list"}))["result"]["tools"].as_array().unwrap().len();
    let few = names(&mut a);
    // The host sends `notifications/tools/list_changed` before the reply.
    a.send_call(5, "more_tools", json!({}));
    while a.reply().0 != 5 {}
    let all = names(&mut a);
    assert!(all > few);
    a.open("main", None, "data:text/html,<p>x</p>");
    kill9(env.lock_pid().expect("a host"));
    // The agent was told once that the list changed. The new host must not ask it again, and must show the whole list at once.
    let after = names(&mut a);
    assert_eq!(after, all, "the new host forgot more_tools");
}
