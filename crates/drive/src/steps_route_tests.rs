//! The steps `route` and `unroute` (`steps.rs`): the same words as the other verbs, and the rule that they make.

use crate::steps::{Action, parse};
use bare_net::routes::{Action as Rule, Body, Fail, Spec};
use std::collections::HashMap;

fn p(line: &str) -> Result<Action, String> {
    parse(line, &HashMap::new()).map(|mut v| v.remove(0).action)
}

fn spec(a: Result<Action, String>) -> Spec {
    match a {
        Ok(Action::Route(s)) => s,
        other => panic!("not a route: {other:?}"),
    }
}

#[test]
fn route_fulfill_takes_status_headers_body_type_method_and_times() {
    let s = spec(p("route https://x.test/api/*?a=1 fulfill status=500 header=X-A:b header=\"X-C: d e\" body=\"{\\\"e\\\":1}\" type=application/json method=get times=2"));
    assert_eq!((s.url.as_str(), s.method.as_deref(), s.times), ("https://x.test/api/*?a=1", Some("GET"), Some(2)));
    let Rule::Fulfill { status, headers, body } = s.action else { panic!("not fulfill") };
    assert_eq!(status, 500);
    assert_eq!(headers, vec![("X-A".to_string(), "b".to_string()), ("X-C".into(), "d e".into()), ("content-type".into(), "application/json".into())]);
    assert_eq!(body, Body::Text(br#"{"e":1}"#.to_vec()));
}

#[test]
fn route_defaults_and_the_other_actions() {
    assert!(p("route **/api").is_err(), "the action word is needed");
    assert_eq!(spec(p("route **/api fulfill")).action, Rule::Fulfill { status: 200, headers: vec![], body: Body::Text(vec![]) });
    assert_eq!(spec(p("route **/api abort")).action, Rule::Abort(Fail::Failed));
    assert_eq!(spec(p("route \"**/a b\" abort error=refused times=1")).action, Rule::Abort(Fail::Refused));
    assert_eq!(spec(p("route **/slow delay ms=2000 method=*")).action, Rule::Delay(2000));
    assert_eq!(spec(p("route **/f fulfill file=/tmp/x.json")).action, Rule::Fulfill { status: 200, headers: vec![], body: Body::File("/tmp/x.json".into()) });
}

#[test]
fn route_refuses_a_field_that_does_not_fit_its_action() {
    for line in ["route **/a abort status=500", "route **/a delay", "route **/a delay ms=99999", "route **/a fulfill ms=5", "route **/a abort error=slow", "route **/a fulfill body=x file=/f", "route **/a fulfill status=99", "route **/a explode", "route **/a fulfill bogus=1", "route"] {
        let refused = match p(line) {
            Err(_) => true,
            Ok(Action::Route(s)) => bare_net::routes::Routes::default().add(s).is_err(),
            Ok(_) => false,
        };
        assert!(refused, "{line}");
    }
}

#[test]
fn unroute_takes_an_id_or_all() {
    assert_eq!(p("unroute"), Ok(Action::Unroute(None)));
    assert_eq!(p("unroute all"), Ok(Action::Unroute(None)));
    assert_eq!(p("unroute 3"), Ok(Action::Unroute(Some(3))));
    assert_eq!(p("unroute #3"), Ok(Action::Unroute(Some(3))));
    assert!(p("unroute 3 4").is_err() && p("unroute x").is_err());
}
