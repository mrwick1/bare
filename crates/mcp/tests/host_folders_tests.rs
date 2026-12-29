//! Section 11.7 of `design-shared-profiles.md` through real processes, and section 8.3: two agents with the same session name, the same
//! request id and the same relative path do not meet. Each agent's relative paths start in its own working folder: downloads, uploads,
//! secrets files, state files and `run_suite`.
#![cfg(target_os = "linux")] // The shared host is Linux only.
#[path = "host_common/mod.rs"]
mod common;
use common::{Client, Env, site};
use serde_json::json;
use std::path::PathBuf;

fn two(env: &Env) -> (PathBuf, PathBuf, Client, Client) {
    let (da, db) = (env.root.join("agent-a"), env.root.join("agent-b"));
    std::fs::create_dir_all(&da).unwrap();
    std::fs::create_dir_all(&db).unwrap();
    let (a, b) = (env.client(Some(&da)), env.client(Some(&db)));
    (da, db, a, b)
}

#[test]
fn a_downloads_folder_with_a_relative_path_is_in_the_folder_of_its_agent() {
    let (env, site) = (Env::new("dl"), site());
    let (da, db, mut a, mut b) = two(&env);
    for (c, who) in [(&mut a, "a"), (&mut b, "b")] {
        let (r, err) = c.call_id(1, "open", json!({"url": format!("{}/page", site.origin), "session": "main", "profile_mode": "memory", "downloads_dir": "got", "timeout_ms": 5000}));
        assert!(!err, "{who}: {r}");
        let (r, err) = c.call_id(2, "act", json!({"session": "main", "op": "click", "loc": "css=\"#get\"", "snapshot": false}));
        assert!(!err && r.contains("downloaded:"), "{who}: {r}");
    }
    assert_eq!(std::fs::read(da.join("got").join("got.txt")).unwrap(), b"from the site");
    assert_eq!(std::fs::read(db.join("got").join("got.txt")).unwrap(), b"from the site");
    assert_eq!(env.host_pids().len(), 1);
}
#[test]
fn an_upload_with_a_relative_path_reads_the_file_of_its_agent() {
    let (env, site) = (Env::new("up"), site());
    let (da, db, mut a, mut b) = two(&env);
    std::fs::write(da.join("up.txt"), "A").unwrap();
    std::fs::write(db.join("up.txt"), "BBB").unwrap();
    for (c, size) in [(&mut a, "1"), (&mut b, "3")] {
        let (r, err) = c.call_id(1, "open", json!({"url": format!("{}/page", site.origin), "session": "main", "profile_mode": "memory", "timeout_ms": 5000}));
        assert!(!err, "{r}");
        let (r, err) = c.call_id(2, "step", json!({"session": "main", "steps": "upload css=\"#f\" \"up.txt\""}));
        assert!(!err, "{r}");
        let r = c.eval("main", "document.getElementById('f').files[0].size");
        assert!(r.contains(size), "the upload read the file of the other agent: {r}");
    }
    assert_eq!(env.host_pids().len(), 1, "one host must serve both agents");
}
#[test]
fn a_secrets_file_with_a_relative_path_is_the_file_of_its_agent() {
    let env = Env::new("sec");
    let (da, db, mut a, mut b) = two(&env);
    std::fs::write(da.join("sec.env"), "WORD=alpha\n").unwrap();
    std::fs::write(db.join("sec.env"), "WORD=beta\n").unwrap();
    for (c, word) in [(&mut a, "alpha"), (&mut b, "beta")] {
        let steps = format!("open data:text/html,<title>${{WORD}}</title>\nexpect title=\"{word}\"");
        let (r, err) = c.call_id(1, "run_steps", json!({"steps": steps, "secrets_file": "sec.env", "timeout_ms": 5000}));
        assert!(!err && !r.contains("FAILED"), "{word}: {r}");
    }
    assert_eq!(env.host_pids().len(), 1, "one host must serve both agents");
}
#[test]
fn a_state_file_with_a_relative_path_is_the_file_of_its_agent() {
    let (env, site) = (Env::new("state"), site());
    let (da, db, mut a, mut b) = two(&env);
    for (c, v) in [(&mut a, "from-a"), (&mut b, "from-b")] {
        let (r, err) = c.call_id(1, "open", json!({"url": format!("{}/set?v={v}", site.origin), "session": "main", "profile_mode": "memory", "timeout_ms": 5000}));
        assert!(!err, "{r}");
        let (r, err) = c.call_id(2, "save_state", json!({"session": "main", "name": "s", "file": "state.json"}));
        assert!(!err, "{r}");
    }
    assert!(std::fs::read_to_string(da.join("state.json")).unwrap().contains("from-a"));
    assert!(std::fs::read_to_string(db.join("state.json")).unwrap().contains("from-b"));
    // A new process of each agent reads the file of its own folder.
    for (c, v) in [(&mut a, "from-a"), (&mut b, "from-b")] {
        let (r, err) = c.call_id(3, "open", json!({"url": format!("{}/echo", site.origin), "session": "back", "state": "never-saved-in-memory", "file": "state.json", "timeout_ms": 5000}));
        assert!(!err, "{r}");
        assert_eq!(site.cookies.lock().unwrap().last().unwrap(), &format!("c={v}"));
    }
    assert_eq!(env.host_pids().len(), 1, "one host must serve both agents");
}
#[test]
fn a_suite_folder_with_a_relative_path_is_the_folder_of_its_agent() {
    let env = Env::new("suite");
    let exe = std::path::PathBuf::from(env!("CARGO_BIN_EXE_bare-mcp"));
    assert!(exe.with_file_name("bare-drive").is_file() || std::process::Command::new(std::env::var("CARGO").unwrap_or("cargo".into())).args(["build", "-p", "bare-drive"]).status().unwrap().success());
    let (da, db, mut a, mut b) = two(&env);
    for (d, n) in [(&da, 1), (&db, 3)] {
        std::fs::create_dir_all(d.join("suite")).unwrap();
        for i in 0..n {
            std::fs::write(d.join("suite").join(format!("t{i}.steps")), "open data:text/html,<title>x</title>\nexpect title=\"x\"\n").unwrap();
        }
    }
    for (c, n) in [(&mut a, "1/1"), (&mut b, "3/3")] {
        let (r, err) = c.call_id(1, "run_suite", json!({"dir": "suite", "workers": 1, "timeout_ms": 5000}));
        assert!(!err && r.starts_with("ok") && r.contains(&format!("{n} passed")), "{n}: {r}");
    }
    assert_eq!(env.host_pids().len(), 1, "one host must serve both agents");
}
#[test]
fn two_agents_with_one_session_name_and_one_request_id_have_their_own_pages() {
    let env = Env::new("names");
    let (_da, _db, mut a, mut b) = two(&env);
    for (c, who) in [(&mut a, "A"), (&mut b, "B")] {
        let (r, err) = c.call_id(1, "open", json!({"url": format!("data:text/html,<title>{who}</title>"), "session": "main", "profile_mode": "memory", "timeout_ms": 5000}));
        assert!(!err, "{r}");
    }
    assert!(a.call_id(2, "eval", json!({"session": "main", "js": "document.title"})).0.contains('A'));
    assert!(b.call_id(2, "eval", json!({"session": "main", "js": "document.title"})).0.contains('B'));
    // `sessions` lists the sessions of the caller only, and a close in A leaves B.
    assert_eq!(a.call_id(3, "sessions", json!({})).0.matches("main:").count(), 1);
    a.call_id(4, "close", json!({"session": "main"}));
    assert!(b.call_id(5, "eval", json!({"session": "main", "js": "document.title"})).0.contains('B'));
    assert_eq!(env.host_pids().len(), 1);
}

#[test]
fn a_route_body_file_with_a_relative_path_is_the_file_of_its_agent() {
    let (env, site) = (Env::new("route"), site());
    let (da, db, mut a, mut b) = two(&env);
    std::fs::write(da.join("m.txt"), "mock of A").unwrap();
    std::fs::write(db.join("m.txt"), "mock of B").unwrap();
    for c in [&mut a, &mut b] {
        let (r, err) = c.call_id(1, "open", json!({"url": format!("{}/page", site.origin), "session": "main", "profile_mode": "memory", "timeout_ms": 5000}));
        assert!(!err, "{r}");
        let (r, err) = c.call_id(2, "route", json!({"session": "main", "op": "add", "url": format!("{}/mocked*", site.origin), "body_file": "m.txt"}));
        assert!(!err, "{r}");
    }
    // Many requests at once: some of them run on pool threads.
    let js = format!("Promise.all(Array.from({{length: 24}}, (_, i) => fetch('{}/mocked?' + i).then(r => r.text()))).then(a => [...new Set(a)].join('|'))", site.origin);
    assert!(a.eval("main", &js).contains("mock of A") && !a.eval("main", &js).contains("mock of B"));
    assert!(b.eval("main", &js).contains("mock of B") && !b.eval("main", &js).contains("mock of A"));
    assert_eq!(env.host_pids().len(), 1, "one host must serve both agents");
}

#[test]
fn a_screenshot_path_is_in_the_folder_of_its_agent() {
    let (env, site) = (Env::new("shot"), site());
    let (da, db, mut a, mut b) = two(&env);
    for (c, who) in [(&mut a, "a"), (&mut b, "b")] {
        let (r, err) = c.call_id(1, "open", json!({"url": format!("{}/page", site.origin), "session": "main", "profile_mode": "memory", "timeout_ms": 5000}));
        assert!(!err, "{who}: {r}");
        let (r, err) = c.call_id(2, "screenshot", json!({"session": "main", "path": "shot.png"}));
        assert!(!err, "{who}: {r}");
    }
    assert!(da.join("shot.png").is_file() && db.join("shot.png").is_file());
}
