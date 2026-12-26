//! A worker thread serves the jobs of all forks of a client, and each session has a fork. A job uses the mock rules and the body
//! capture of the client that spawned it, not those of the client that the thread was made for.

use bare_net::http::Client;
use bare_net::routes::{Parts, Routes};
use bare_url::Url;
use std::sync::Arc;

fn get(c: &Client) -> Result<String, String> {
    // Nothing listens on this port: only a rule can answer.
    let url = Url::parse("http://127.0.0.1:1/x").unwrap();
    c.spawn(move |c| c.get(&url).map(|r| String::from_utf8_lossy(&r.body).into_owned()).map_err(|e| e.to_string())).wait().unwrap()
}

#[test]
fn a_worker_job_uses_the_rules_and_the_capture_of_the_client_that_spawned_it() {
    let session = |net: &Client, mock: Option<&str>| {
        let mut c = net.fork();
        let (rules, bodies) = (Arc::new(Routes::default()), Arc::new(bare_net::capture::Capture::default()));
        if let Some(body) = mock {
            rules.add(Parts { url: "http://127.0.0.1:1/x".into(), body: Some(body.into()), ..Parts::default() }.spec().unwrap()).unwrap();
        }
        bodies.arm(None, None, 0);
        c.use_routes(rules);
        c.use_capture(bodies.clone());
        (c, bodies)
    };
    let net = Client::new();
    let ((a, a_bodies), (b, b_bodies), (c, _)) = (session(&net, Some("from a")), session(&net, Some("from b")), session(&net, None));
    // The worker thread is made for `a`, and then it serves the others.
    assert_eq!(get(&a).as_deref(), Ok("from a"));
    let held = a_bodies.held();
    assert!(held > 0);
    assert_eq!(get(&b).as_deref(), Ok("from b"));
    assert!(get(&c).is_err(), "a session with no rule got the mock of another one");
    assert_eq!(a_bodies.held(), held, "a body of another session is in the capture of `a`");
    assert!(b_bodies.held() > 0);
}
