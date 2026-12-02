//! The URL of a top-level document that is not an http(s) URL (`docs/internal/design-opaque-documents.md`, design B1).
//!
//! The document URL stays a `String` (`PageConfig.url`, the history, the navigation record). `bare_url::Url` stays "a fetchable http(s) URL". A
//! document with no such URL gets the base `http://opaque.invalid/` where code needs a `Url` (the loader, the cookie site, `fetch`): relative
//! references join to it, and `Client::start` refuses its host, so they never reach the network. The origin of such a document is opaque: it
//! serializes as `"null"` and equals no origin (`Rec::same_origin`). The code that writes the base into a header or an origin text
//! (`browser_fetch::origin`, `resources::referrer`, `resources::metadata_site`) checks `is_opaque`.

use bare_url::{FILE_HOST, Url};

/// Why a document URL is refused, and the schemes that work. Each PR that opens a scheme adds it here.
pub const NOT_SUPPORTED: &str = "the URL is not an http(s) URL. Schemes that work: http, https, about:blank, data, file (only with --file-root)";

/// Is `href` (a fragment is allowed) the blank document?
pub(crate) fn is_blank(href: &str) -> bool {
    href.split('#').next().is_some_and(|h| h.eq_ignore_ascii_case("about:blank"))
}

/// Is `href` a `data:` URL (any case)?
pub(crate) fn is_data(href: &str) -> bool {
    href.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("data:"))
}

/// Does `href` name a document with no http(s) URL, that gets a synthetic base?
pub(crate) fn is_opaque_href(href: &str) -> bool {
    is_blank(href) || is_data(href) || crate::browser_doc_file::is_file(href)
}

/// Is `u` the base of a document with no http(s) URL?
pub(crate) fn is_opaque(u: &Url) -> bool {
    bare_url::is_synthetic_host(&u.host)
}

/// The `Url` of the document at `href` (a fragment is allowed): the URL itself, the opaque base for `about:blank` and `data:`, or the file base
/// (`http://file.invalid/<path of the file>`) for a `file:` URL.
pub fn doc_url(href: &str) -> Result<Url, String> {
    if crate::browser_doc_file::is_file(href) {
        return Url::parse(&format!("http://{FILE_HOST}{}", crate::browser_doc_file::url_path(href)?));
    }
    if is_opaque_href(href) { Url::parse("http://opaque.invalid/") } else { Url::parse(href.split('#').next().unwrap_or("")) }
}

/// A short text of a document URL for a log or a result: the origin and the path of an http(s) URL, `about:blank` for the blank document,
/// `data:` for a data document, `file:` and the path for a file. It never holds a query, a fragment or a payload.
pub(crate) fn label_of(href: &str) -> Option<String> {
    if is_blank(href) {
        return Some("about:blank".into());
    }
    if is_data(href) {
        return Some("data:".into());
    }
    if crate::browser_doc_file::is_file(href) {
        return Some(format!("file:{}", crate::browser_doc_file::url_path(href).ok()?));
    }
    doc_url(href).ok().map(|u| crate::browser_loader::label(&u))
}

/// The document of a `data:` URL, by the Fetch "data: URL processor": cut the fragment, split at the first comma, read the media type before it
/// (`text/plain;charset=US-ASCII` when it is empty or has only parameters) and decode the body (base64 when the type ends in `;base64`, else
/// percent). The reply is a 200 at `href`. A type that the browser does not show (`non_html_document`) is an error, as for a frame.
pub(crate) fn data_document(href: &str) -> Result<crate::browser_session::DocumentResponse, String> {
    let bare = href.split('#').next().unwrap_or("");
    let head = bare.get(5..).and_then(|r| r.split_once(',')).map(|(h, _)| h.trim()).ok_or("the data: URL has no comma")?;
    let body = crate::images::data_url(bare).ok_or("the data: URL body is not valid base64")?;
    let ty = match head.len().checked_sub(7).and_then(|i| head.get(i..)).filter(|t| t.eq_ignore_ascii_case(";base64")) {
        Some(_) => head[..head.len() - 7].trim_end(),
        None => head,
    };
    let ty = if ty.is_empty() { "text/plain;charset=US-ASCII".to_string() } else if ty.starts_with(';') { format!("text/plain{ty}") } else { ty.to_string() };
    let mut r = crate::browser_session::blob_document(bare, &body, &ty)?;
    r.url = href.to_string();
    Ok(r)
}
