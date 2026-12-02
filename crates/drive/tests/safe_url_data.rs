//! `safe_url` shows the type and the size of a `data:` URL, never its payload or its fragment, and keeps its work on http(s) URLs.

use bare_drive::run::safe_url;

#[test]
fn a_data_url_shows_its_type_and_size_and_not_its_page() {
    assert_eq!(safe_url("data:text/html,<p>secret</p>#token=x"), "data:text/html,…(13 bytes)");
    assert_eq!(safe_url("DATA:text/plain;base64,aGk="), "data:text/plain;base64,…(4 bytes)");
    assert_eq!(safe_url("data:,hi"), "data:,…(2 bytes)");
    assert_eq!(safe_url("data:no-comma"), "data:no-comma,…(0 bytes)");
    let long = format!("data:{},x", "a".repeat(100));
    assert!(safe_url(&long).len() < 90, "{}", safe_url(&long));
}

#[test]
fn an_http_url_is_still_cleaned_as_before() {
    assert_eq!(safe_url("https://a.test/p?token=1&x=2#frag"), "https://a.test/p?token=…&x=2");
}
