//! The URL of a top-level document that is not an http(s) URL (`docs/internal/design-opaque-documents.md`, design B1).
//!
//! The document URL stays a `String` (`PageConfig.url`, the history, the navigation record). `bare_url::Url` stays "a fetchable http(s) URL". A
//! document with no such URL gets the base `http://opaque.invalid/` where code needs a `Url` (the loader, the cookie site, `fetch`): relative
//! references join to it, and `Client::start` refuses its host, so they never reach the network. The origin of such a document is opaque: it
//! serializes as `"null"` and equals no origin (`Rec::same_origin`). The code that writes the base into a header or an origin text
//! (`browser_fetch::origin`, `resources::referrer`, `resources::metadata_site`) checks `is_opaque`.

use bare_url::{OPAQUE_HOST, Url};

/// Why a document URL is refused, and the schemes that work. Each PR that opens a scheme adds it here.
pub const NOT_SUPPORTED: &str = "the URL is not an http(s) URL. Schemes that work: http, https, about:blank";

/// Is `href` (a fragment is allowed) the blank document?
pub(crate) fn is_blank(href: &str) -> bool {
    href.split('#').next().is_some_and(|h| h.eq_ignore_ascii_case("about:blank"))
}

/// Is `u` the base of a document with no http(s) URL?
pub(crate) fn is_opaque(u: &Url) -> bool {
    u.host == OPAQUE_HOST
}

/// The `Url` of the document at `href` (a fragment is allowed): the URL itself, or the opaque base for `about:blank`.
pub fn doc_url(href: &str) -> Result<Url, String> {
    if is_blank(href) { Url::parse("http://opaque.invalid/") } else { Url::parse(href.split('#').next().unwrap_or("")) }
}

/// A short text of a document URL for a log or a result: the origin and the path of an http(s) URL, `about:blank` for the blank document. It
/// never holds a query or a fragment.
pub(crate) fn label_of(href: &str) -> Option<String> {
    if is_blank(href) {
        return Some("about:blank".into());
    }
    doc_url(href).ok().map(|u| crate::browser_loader::label(&u))
}
