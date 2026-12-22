//! The first page of a window already knows the HSTS hosts of the profile.
//! Before the fix, `main` opened the first page before the shell read `hsts.bin`.

use crate::profile::Profile;
use bare_net::http::{Client, Request};
use bare_url::Url;

#[test]
fn a_primed_client_upgrades_a_saved_host() {
    let d = std::env::temp_dir().join(format!("bare-hsts-first-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    let p = Profile::open(&d).unwrap();
    p.save_hsts(&[("first.test".to_string(), 4_000_000_000, true)]).unwrap();
    let net = Client::new();
    p.prime(&net);
    let url = Url::parse("http://www.first.test/").unwrap();
    assert!(net.fork().send_once(&Request::get(&url), 1024).is_ok_and(|r| r.status == 307));
    let _ = std::fs::remove_dir_all(&d);
}
