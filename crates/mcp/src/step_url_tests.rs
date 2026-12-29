//! The URL of an `open` or `goto` step line (`step_url`): the step parser gets it back as one argument, whatever characters it holds.

use super::step_url;
use bare_drive::steps::{parse, Action};
use std::collections::HashMap;

fn back(url: &str, verb: &str) -> Action {
    let list = parse(&format!("{verb} {}", step_url(url)), &HashMap::new()).unwrap();
    assert_eq!(list.len(), 1);
    list.into_iter().next().unwrap().action
}

#[test]
fn a_data_url_with_spaces_and_markup_is_one_argument() {
    let url = "data:text/html,<style>#a::before{content:'X'}</style><div id=a>y 100%</div>";
    assert_eq!(back(url, "open"), Action::Open(url.into(), None, None));
    assert_eq!(back(url, "goto"), Action::Goto(url.into()));
}

#[test]
fn quotes_backslashes_and_line_breaks_survive() {
    let url = "data:text/html,<p class=\"a\\b\">x\ny</p>";
    assert_eq!(back(url, "open"), Action::Open(url.into(), None, None));
}

#[test]
fn a_plain_url_stays_as_it_was() {
    assert_eq!(step_url("http://a.test/x?q=1&r=~2"), "http://a.test/x?q=1&r=~2");
}
