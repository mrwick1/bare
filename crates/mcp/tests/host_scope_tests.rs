//! Section 11.5 of `design-shared-profiles.md`: the systemd scope of the agent that started the host stops. The host and the other agents go on.
#![cfg(target_os = "linux")] // The shared host is Linux only.
#[path = "host_common/mod.rs"]
mod common;
use common::{Client, Env, alive};
use std::process::Command;

#[test]
fn the_scope_of_the_client_that_started_the_host_stops_and_the_host_goes_on() {
    let env = Env::new("scope").with_idle(30_000);
    let scope = format!("bare-testscope-{}-{}", std::process::id(), env.root.file_name().unwrap().to_string_lossy().rsplit('-').next().unwrap());
    // A runs in a scope of its own, as an agent of T3 does. It starts the host.
    // `systemd-run --scope` talks to the real user manager, so it keeps the real environment. `env` gives the private one to bare-mcp.
    let inner = env.command(None);
    let mut cmd = Command::new("systemd-run");
    let real = std::env::var_os("BARE_MCP_HOST_SYSTEMD_XDG").or_else(|| std::env::var_os("XDG_RUNTIME_DIR")).unwrap();
    cmd.env("XDG_RUNTIME_DIR", real).env("DBUS_SESSION_BUS_ADDRESS", std::env::var_os("DBUS_SESSION_BUS_ADDRESS").unwrap_or_default());
    cmd.args(["--user", "--scope", "--quiet", "--collect", &format!("--unit={scope}"), "--", "env"]);
    for (k, v) in inner.get_envs() {
        match v {
            Some(v) => cmd.arg(format!("{}={}", k.to_string_lossy(), v.to_string_lossy())),
            None => cmd.arg("-u").arg(k),
        };
    }
    cmd.arg(inner.get_program());
    let mut a = Client::from(cmd);
    a.initialize();
    let r = a.open("main", None, "data:text/html,<title>a</title>");
    assert!(r.starts_with("ok"), "{r}");
    let host = env.lock_pid().expect("the host started");
    let mut b = env.client(None);
    assert!(b.open("main", None, "data:text/html,<title>b</title>").starts_with("ok"));
    // The scope stops: A and everything in its group end.
    let real = std::env::var_os("BARE_MCP_HOST_SYSTEMD_XDG").or_else(|| std::env::var_os("XDG_RUNTIME_DIR")).unwrap();
    let stop = Command::new("systemctl").env("XDG_RUNTIME_DIR", real).args(["--user", "stop", &format!("{scope}.scope")]).output().unwrap();
    assert!(stop.status.success(), "{}", String::from_utf8_lossy(&stop.stderr));
    assert!(a.child.wait().is_ok());
    assert!(alive(host), "the host died with the scope of its first client");
    assert!(b.eval("main", "document.title").contains('b'), "the session of B went on");
    assert!(b.open("again", None, "data:text/html,<title>c</title>").starts_with("ok"));
}
