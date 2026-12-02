# Top-level documents with a URL that is not http(s): `about:blank`, `data:` and `file:`

Status: owner approved 2026-12-02, recommendations taken (design B1, in the order a, b, c, d1, d2). `file:` is off unless `--file-root` or `BARE_FILE_ROOT` is set. The owner reviewed it before any code (CLAUDE.md, "How to improve a part", step 4).

## 1. Problem

An agent that tests a page often wants a page that no server gives:

- `about:blank`, then a script or a step that fills it (Playwright: `page.setContent`).
- A `data:text/html,...` page that holds a small test case.
- A `file:///.../test.html` page on disk, with its scripts, style sheets and images.

`open` and `goto` refuse all three. A first attempt on 2026-12-02 failed because the document URL is an http(s) `Url` in about 50 places.
This page lists how a document URL flows today, what a browser does, three designs, a plan for `file:`, a build plan and the open questions.
Nothing is built.

## 2. Current state

### 2.1 Facts of the brief, checked against `origin/main` (4251d7d6)

| Claim                                                       | Result                                                                                                                                                                   |
| ----------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `bare_url::Url` has only `Scheme::{Http, Https}`            | Right. `crates/url/src/lib.rs:19`. `Url` has four fields (`scheme`, `host`, `port`, `path`) and no fragment (`:53`). It has no `Clone`.                                  |
| `run_page` parses the page URL at `browser_loader.rs:759`   | The line is `:761`. The error text is at `:764`.                                                                                                                         |
| `nu::parse` is at `browser_navigation_url.rs:136`           | The line is `:124`. It returns `UErr::Scheme` for any other scheme at `:139`. `set_document_url` is `browser_navigation.rs:982`.                                         |
| `open` fails with "the page URL is not an http(s) URL"      | Not from `run_page`. `open` fails earlier, in `Page::live_session` (`page.rs:568`), with "`{url}: the URL is not an http(s) URL`". That is the text that the test reads. |
| Blob iframes and `data:` workers borrow the parent's URL    | Right. `browser_child.rs:568` (blob frame: `let url = from.clone()`) and `worker_doc` (`browser_child.rs:275`, a `data:` or `blob:` worker gets `from`).                 |
| About 60 `Url::parse` call sites assume http(s)             | 66 lines in `crates/bare`, 49 outside test code. `crates/drive` has 3. `crates/net` has none outside tests. So 52 product sites. Groups in 2.4.                          |
| The test `open_of_a_file_url_fails_at_once_with_the_reason` | Right. `crates/mcp/tests/server.rs:1079`. It reads "not an http(s) URL" in the receipt.                                                                                  |
| PR #1214 (quote a URL with spaces into the step line)       | Open, mergeable, not merged when this page was written. It adds `step_url` to `crates/mcp/src/main.rs`. This design assumes it.                                          |

### 2.2 What the brief did not say

1. The navigation record already models other schemes. `nu::parse_any` (`browser_navigation_url.rs:179`) reads `about:`, `data:`, `file:` and others into an `Alt`
   (`:35`) for the `URL` class. It stores an `Alt` inside the same `Rec` as a fake `Url`: scheme `Http`, empty host, port 0, and the whole href in `path`
   (`Alt::into_url`, `:288`; `Rec::is_alt`, `:314`). `set_document_url` calls `parse`, not `parse_any`. If it called `parse_any`, `Dom::fetch_base`
   (`browser_fetch.rs:1018`) would hand the fake `Url` to `fetch`, because it copies `entries[cur].url.u`.
2. An origin is a `String`. `Rec::origin()` (`:356`) returns `"null"` for `about:`, `data:` and `file:`. Six places compare two origin strings:
   `browser_navigation.rs:473` and `:704`, `browser_cssom.rs:634`, `browser_worker.rs:319`, `browser_popup.rs:47` and `:56`. Two different opaque
   documents would compare equal there (`"null" == "null"`).
3. Storage has no opaque check. `WebStorage` keys items by origin string (`by_origin: HashMap<String, Area>`, `browser_navigation_storage.rs:69`). The profile
   writes them to `local.bin` by origin string (`profile.rs:7`). IndexedDB (`browser_idb.rs:249`), permissions and caches use the same string. With origin `"null"`,
   every opaque document would share one `localStorage`, and the profile would keep it on disk.
4. `document.cookie` takes the host from the navigation record (`browser_cookie.rs:17`). An opaque document has host `""`, and nothing refuses it.
5. The network layer needs no change for the cookie site. `Client::set_site` takes an `Option<String>` (`net/src/http.rs:575`), and `cookie::same_site`
   strips an `http` or `https` prefix before it compares (`net/src/cookie.rs:182`). A site string that starts with neither never matches, so every request of
   that document is cross-site.
6. One function loads every top-level document: `load_document` (`browser_session.rs:585`). `open`, `goto`, a clicked link, a redirect and a frame use it
   (`start_load`, `browser_child.rs:300`). `blob_document` (`browser_session.rs:439`) and `non_html_document` (`:461`) turn bytes and a type into a document, and
   `images::data_url` (`images.rs:108`) decodes a `data:` body (percent and base64, no media type).
7. `load_document` runs on a worker thread (`Client::spawn`). A file read there does not block the page thread.
8. `about:blank` and `srcdoc` iframes keep a blank window that shares the parent realm (`browser_frames.rs:8`). Frames do not change in this design.
9. The MCP server speaks over stdio only (`crates/mcp/src/main.rs:3`). Two tools already read a path that the agent names: `upload` (`control.rs:554`: a
   regular file of at most `MAX_UPLOAD`, no root) and `open file=` (`main.rs:677`, `bare_drive::state::read`). Bare cannot tell if a wrapper
   forwards the stdio to a remote client.
10. `Client::start` already has a gate at its top: the tracker block list (`net/src/http.rs:933`). A gate there costs one branch in a path that
    is far larger.
11. `Url` has 14 struct literals outside `crates/url` that copy it field by field (`browser_fetch.rs:689` and `:694`, `browser_loader.rs:1102`, `:1131`,
    `:1528`, `:1652`, `resources.rs:493`, `:525`, `:532`, `preload.rs:259`, `sheets.rs:285`, `modules.rs:323`, `browser_navigation_url.rs:53` and `:291`).
    A `data:` URL of 1 MiB (`max_url_bytes`, `browser_navigation.rs:87`) in `path` would be copied by each one.

### 2.3 Where a document URL is needed as a `Url`

`run_page` makes `page: Url` from `cfg.url` (`browser_loader.rs:761`) and uses it for: the cookie site (`:771`), the child pages (`:778`), the fetch base
(`configure_fetch`, `:782`), resource discovery (`resources::discover`, `:799`), `Net::new` (`:828`) and `https_only` (`:836`). The fetch layer then uses the base
for `same_origin` (`browser_fetch.rs:2245`), the `Origin` header (`:2456`), the preflight (`:2686`), `Referer` (`resources::referrer`, `resources.rs:485`) and
`Sec-Fetch-Site` (`resources::metadata_site`, `:496`).

### 2.4 The 52 sites, by what they do (grouped by reading each line)

| Group                                                                                                    | Sites | Examples                                                                                                                                                                                                                                                                                                  |
| -------------------------------------------------------------------------------------------------------- | ----- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| D: the URL of a document (page, frame, worker) becomes an origin, a cookie site, a fetch base or a label | 28    | `browser_loader.rs:761`, `:786`, `:889`; `browser_session.rs:592`, `:599`, `:609`, `:724`, `:732`, `:1048`, `:1052`, `:1162`, `:1180`; `browser_child.rs:565`, `:566`, `:716`, `:852`, `:853`, `:944`; `browser_fetch.rs:2820`, `:2836`; `page.rs:568`; `drive/src/run.rs:1618`; `drive/src/snap.rs:1206` |
| S: a URL that a page, a script or a redirect names                                                       | 16    | `browser_loader.rs:498`, `:526`; `browser_fetch.rs:1031`; `images.rs:152`; `modules.rs:313`; `browser_xhr.rs:441`; `browser_session.rs:524`                                                                                                                                                               |
| I: helpers on a constant host, the CLI, WebSocket                                                        | 8     | `browser_navigation_url.rs:112`, `:173`, `:308`, `:477`; `browser_websocket.rs:116`; `main.rs:85`, `:91`, `:257`                                                                                                                                                                                          |

Group S must stay http(s) in every design: a web page must not name a `file:` or `data:` resource that the loader then reads.

## 3. The spec model

This is what a browser does. Items marked "from memory" are not checked in this session (section 12).

- Origin (HTML, "Origins"). An origin is a tuple (scheme, host, port) or an opaque origin. An opaque origin is equal only to itself. It serializes as `"null"`.
- The origin of a URL (URL standard). `http`, `https`, `ws`, `wss`, `ftp`: a tuple. `blob:`: the origin of the URL inside. `file:`: the standard leaves it to the
  implementation and says to return an opaque origin when in doubt. Every other scheme, `about:` and `data:` included: a new opaque origin.
- `about:blank`. The initial document of a top-level browsing context that the user or a tool opened has an opaque origin: `location.origin` is `"null"`. The
  initial `about:blank` of an iframe or a popup that a script made inherits the creator's origin. The blank iframes of Bare already do (section 2.2, item 8).
- `data:` (Fetch standard, "data: URL processor"). Cut the fragment. Split at the first comma. Parse the part before it as a media type
  (default `text/plain;charset=US-ASCII`); if it ends in `;base64` (any case), decode the rest as forgiving base64; else percent-decode it. The origin of
  the document is opaque. Chrome and Firefox refuse a top-level navigation to `data:` that a page starts. They allow one that the user or a tool starts (address
  bar, DevTools protocol; from memory).
- Base URL. `about:blank` and `data:` have no base: a relative reference in the document does not resolve. An absolute http(s) reference loads.
- Opaque origin and APIs. `localStorage`, `sessionStorage` and `document.cookie` throw `SecurityError` (HTML standard). IndexedDB, Cache storage and service workers
  also refuse (Chrome: "Access to the IndexedDB API is denied in this context", from memory). `fetch` and XHR send `Origin: null` on a cross-origin
  CORS request. A request from an opaque document is cross-site for cookies.
- Referrer (Referrer Policy). A document whose URL is `about:`, `blob:` or `data:` sends no `Referer`.
- `file:`. Chrome: `location.origin` is `"file://"`. A file page cannot read another file with `fetch` or XHR (flag `--allow-file-access-from-files` lifts
  this). `localStorage` works with one shared bucket for all file pages (from memory). Firefox: since version 68 each file is a unique opaque origin
  (`privacy.file_unique_origin`, `"null"`; from memory). Both load `<script>`, `<link rel=stylesheet>` and `<img>` from a file page without CORS. Both refuse
  a module script and `fetch` of a `file:` URL from a file page (Chrome: "Cross origin requests are only supported for protocol schemes: http, data, ...";
  from memory). An http(s) page never loads a `file:` resource ("Not allowed to load local resource"). A directory shows a listing.
- Navigation. A page may link from `file:` to `file:`. A link from http(s) to `file:` is blocked. A page may link to `about:blank`.

## 4. What every design must give

1. `location.href`, `document.URL` and `document.baseURI` show the real URL (`about:blank`, the `data:` URL, the `file:` URL).
2. The origin is opaque for `about:blank` and `data:`. Two opaque documents are never the same origin. Storage, cookies, IndexedDB, caches, permissions, service workers
   throw `SecurityError` or refuse. Nothing is written under `"null"`, in memory or in the profile.
3. A request from an opaque document sends `Origin: null` (when it sends `Origin`), sends no `Referer`, and counts as cross-site for cookies.
4. A relative reference in a `data:` or `about:blank` document does not resolve and does not touch the network.
5. The network layer still reads only http(s). No page code can make `Client` read `file:`, and a redirect cannot lead to `file:`.
6. Cost on the http(s) path is about 0 instructions and 0 bytes (the CLAUDE.md rule). Each design below gives its number as a hypothesis, to measure with the rows of section 8.

## 5. Designs

### Design A: add `About`, `Data` and `File` to `bare_url::Scheme`, and an `Origin` type

`Scheme` gets three variants. `Url` keeps its fields. For `about:` and `data:` the host is empty, the port 0 and `path` holds the rest of the URL. `Url::origin()`
returns `enum Origin { Tuple(Scheme, String, u16), Opaque }`. `same_origin` becomes false for `Opaque`. `parse` stays strict (http(s) only). A new `parse_doc`
reads the other schemes, and only the document sites call it.

- Changed sites: the 28 of group D call `parse_doc`. `Scheme` matches that do not compile any more: `cookie::scheme` (`cookie.rs:169`), `Scheme::default_port` and
  `Display` (`lib.rs:28`, `:36`). The `Alt` code in `nu` (about 110 lines) can go, because the navigation record reads real schemes. `Url::join` needs a rule per base
  scheme (a `file:` base may join `file:`; any other base joins http(s) only). About 12 callers of `same_origin` keep their code and change meaning.
- Cookies and storage: the `Origin` enum forces every `match` to decide. `Rec::origin()` becomes the `Origin` value, so the six string comparisons of section 2.2
  change to a method that is false for opaque. Storage keys come from `Origin::Tuple` only. The compiler finds all the sites.
- Network layer: `Request::get(&Url)` accepts a `Data` URL. `Client::start` must refuse it, one scheme test at its top (hypothesis: 1 to 2 instructions; a
  scheme test already exists at `http.rs:876`, `:1074` and `:1255`). The cache key (`http.rs:131`) and the `Host` header code see a type that allows
  a value they cannot use.
- Fail-open risk: any missed `join` or `parse_doc` call lets a web page reach `file:`. Mitigation: keep `parse` strict. This needs a test for each
  loader (script, style, image, module, worker, redirect).
- Memory: `Scheme` and `Url` keep their size. A `data:` URL of 1 MiB in `path` is copied by the 14 literals of item 11 in 2.2. Fix: keep the payload out of `Url`, which
  gives back the problem of a second place for the document URL.
- http(s) cost: `same_origin` gets one more test (hypothesis: about 2 instructions, at most 12 calls for a page, not per byte). `parse` is unchanged.

### Design B: a `Doc` layer for the document URL; `Url` stays http(s) (recommended)

A new module in `bare` (`browser_doc_url.rs`, about 150 lines) holds:

```
enum Doc    { Net(Url), Blank, Data, File(PathBuf) }      // classified by the scheme of the href
enum Origin { Tuple(String), Opaque }                      // Opaque never equals anything
fn doc_of(href: &str) -> Result<Doc, String>
fn doc_base(href: &str) -> Option<Url>                     // Net: the Url. Blank, Data: the synthetic base. File: see section 6
fn origin_of(href: &str) -> Origin
```

`Url` and `bare-net` do not change. The document URL stays a `String` in the places that keep it today (`PageConfig.url`, `Hist`, `Session::url`).
The navigation record uses `parse_any` that it already has. `Dom::fetch_base` returns `doc_base` of the current entry, so the fake `Url` of `Alt` never leaves `nu`.

The loader needs a `Url` for the page. For `Blank` and `Data` it gets the synthetic base `http://opaque.invalid/` (`.invalid` never resolves: RFC 6761; the
code already uses `http://blob.invalid/` at `browser_xhr.rs:441`). The base is only there so that relative references have something to join. The guards that keep it
from the network and from the wire:

- `Client::start` refuses the host `opaque.invalid` before DNS, next to the block list gate (`http.rs:933`). The block list can be turned off with `BARE_TRACKERS=allow`,
  so this is a separate test. Result: a relative `<script src>` in a `data:` page is a network error with no lookup.
- Five places must not show the synthetic host. Found by reading: `resources::referrer` (return `None`), `browser_fetch::origin` (return `"null"`),
  the preflight origin (`browser_fetch.rs:2686`), `resources.rs:532` (`cors_origin` of a module), `resources::metadata_site` (always `cross-site`). A test
  records the headers that a local server receives from a `data:` page and checks that none holds `opaque.invalid`.
- The cookie site is the sentinel `"opaque:"` (section 2.2, item 5).
- `https_only` is false for an opaque document (mixed content is not applied; to verify against Chrome).

- Changed sites: the 28 of group D call `doc_base` or `origin_of`. About 15 of them (`browser_session.rs` and `browser_child.rs`) only need the site and a label, and take
  one helper. The six origin comparisons call `Origin` equality. Storage, IndexedDB, permissions, caches, cookies, BroadcastChannel and service workers get one
  check in the functions that read the origin (`origin_of` in `browser_navigation_storage.rs:455`, `browser_cookie.rs:17`, `browser_idb.rs:249`, `browser_broadcast.rs:115`, `:153`,
  `browser_web.rs:847`). About 25 lines.
- Cookies and storage: an `Origin::Opaque` returns `SecurityError` before any key is made. Nothing reaches `by_origin` or the profile.
- Network layer: unchanged except the one `opaque.invalid` test. The invariant "a `Url` is a fetchable http(s) URL" stays true for the 24 sites of groups S and I and for all of `bare-net`.
- Fail-closed: a missed D site fails to parse `about:blank` and gives an error, not a read. A missed leak point shows `opaque.invalid` on the wire, which is
  wrong but safe. The test above finds it.
- http(s) cost: `doc_of` looks at the first bytes of the href (`h` of `http`). Hypothesis: under 10 instructions for each document, 0 for each request. Memory: 0.
- Weakness: a synthetic host is a trick. Variant B2 gives `Scan.page` and `discover` an `Option<&Url>` and has no synthetic host. It touches `scan.rs` (3 uses),
  `resources.rs` (`discover` and `document_base`), `Net::new` and the `https_only` lines (`browser_loader.rs:836`, `:916`): about 15 lines in hot loader code.
  B2 is the better type, B1 is the smaller first step. B1 can become B2 later with no change of behavior.

### Design C: serve `data:` and `about:` from a loopback origin

The session starts an HTTP server on `127.0.0.1:PORT` and opens `http://127.0.0.1:PORT/doc/N`, so no URL type changes.

- Wrong for the page. `location.href` shows the loopback URL, not `about:blank`. The origin is a tuple, so `localStorage` works, is shared with other documents of that
  port, and the profile writes it to disk. Cookies work and are first-party. `fetch('/x')` reaches the loopback server. A test of `location.href === 'about:blank'` or of
  the `SecurityError` fails.
- Wrong for cost. It adds a thread and a socket for each session (the memory-first rule), and a copy of the document through a socket.
- Wrong for safety. A page can reach the server. A `file:` page would need a file server, and its root is the sandbox, which is the same decision as section 6.
- Right for one thing: it needs no change in `Url`, the loader or the origin code. An agent that needs it today can run `python3 -m http.server`.
- Rejected.

### Other option: an `html` parameter on `open`

`open html="<p>x</p>"` opens `about:blank` and sets the content, with no URL to quote or encode. It uses the `Blank` path of A or B and adds about 30 lines in `crates/mcp`.
It is useful for agents that would otherwise percent-encode HTML. It is not in the build plan. The owner decides (question 2).

### Comparison

| Measure                      | A: new schemes in `Url`                        | B: `Doc` layer                                | C: loopback                            |
| ---------------------------- | ---------------------------------------------- | --------------------------------------------- | -------------------------------------- |
| Product sites changed        | 28 (D) + `cookie.rs`, `lib.rs`, `start`        | 28 (D) + 5 leak points + 6 origin comparisons | 0 in URL code; session code            |
| Crates touched               | `url`, `net`, `bare`, `drive`                  | `bare`, `drive`, one test in `net`            | `bare`                                 |
| Opaque origin is explicit    | Yes, in `Url`                                  | Yes, in `Doc`                                 | No                                     |
| Web page can reach `file:`   | Yes, if one `join` is missed                   | No: the loader never sees a `file:` `Url`     | No                                     |
| Storage and cookie risk      | Low: compile errors show each site             | Low: one check in the 6 origin readers        | High: shared origin, kept in profile   |
| http(s) request path         | +1 to 2 instructions in `start`, `same_origin` | 0                                             | 0                                      |
| http(s) document path        | `parse` unchanged                              | under 10 instructions for each document       | 0                                      |
| Memory                       | 1 MiB `data:` copied 14 times (item 11)        | 0                                             | a thread and a socket for each session |
| Type tells what is fetchable | No                                             | Yes                                           | Yes                                    |

All numbers in the instruction rows are hypotheses until measured (section 8).

## 6. `file:`

### 6.1 What a `file:` document needs

- Parse. `file:///path`, `file://localhost/path`. A host that is not empty or `localhost` is refused: on Windows it is a UNC path (`file://server/share`), and
  opening it makes the OS send credentials to that server. Percent-decode the path. Refuse a decoded `/`, `\` (Windows) or NUL. Refuse a `?` query as part
  of the path: the query and fragment stay in the URL and the file name ignores them.
- Open. Only a regular file (`metadata.is_file()` as `upload` does at `control.rs:577`). Not a directory, a device, a FIFO or `/proc`. The size is at most `max_document_bytes`. Resolve symlinks with
  `canonicalize` and check the root on the result. A race between the check and the read is possible (hypothesis: acceptable; open the file once and read from the handle).
- Type. From the extension: `html`, `htm` and `xhtml` are HTML; `css`, `js`, `mjs`, `json`, `txt`, `svg`, `png`, `jpg`, `gif`, `webp`, `ico` by the table that Chrome uses (a short
  table in code). Anything else is `application/octet-stream`: refused as a document, tried as an image for `<img>`. No MIME sniffing of text.
- A directory: error "a directory" in the first build. Chrome shows a listing. A listing is not in the plan (question 5).
- Origin: opaque, as Firefox does. Reason: one rule for the three schemes, and `localStorage` has no shared "file://" bucket to leak between test pages. A page that needs
  `localStorage` uses `http://` (question 4).
- Base: the `file:` URL. `Doc::File` joins relative paths with the rules of a path (dot segments, `..` stops at the root) and refuses a join that leaves the allowed root.
- Windows: `file:///C:/Users/x/a.html` becomes `C:\Users\x\a.html`. Refuse a drive-relative `file:///C:x`, a `\\?\` prefix, an alternate data stream (`a.html:x`) and
  a reserved name (`CON`, `NUL`). The path compare for the root is case-insensitive on Windows and case-sensitive on Linux. Not implemented or run on Windows
  in this design (section 12). `nu::parse_any` already gates "file drives and backslashes" (`browser_navigation_url.rs:178`).

### 6.2 Subresources

Where the bytes of a subresource come from, for a `file:` document:

| Subresource                                                   | Plan                                                                                                        |
| ------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------- |
| `<script src>` (classic), `<link rel=stylesheet>`, `@import`  | Allowed. Same root rule as the document.                                                                    |
| `<img>`, CSS `url()` images, `<link rel=icon>`                | Allowed.                                                                                                    |
| `<script type=module>`, `import()`, workers                   | Refused with a console error, as Chrome does (CORS, origin `null`).                                         |
| `@font-face`                                                  | Refused in the first build (Chrome: blocked by CORS, from memory). To decide with evidence.                 |
| `fetch`, XHR to a `file:` URL                                 | Refused: `TypeError: Failed to fetch` (the loader already rejects another scheme, `browser_fetch.rs:1037`). |
| Any `file:` resource of an http(s), `data:` or blank document | Refused. Never read.                                                                                        |

Where to read the file. The loaders for scripts, styles and images all call a `Client` (`resources.rs:559`, `images.rs:158`). One hook in `Client::start` covers all of them:
a `Client` has `file_root: Option<Arc<FileRoot>>`, `None` by default and set only on the forks of a `file:` document. In `start`, a `file:` URL with no root is an error
before any I/O. With a root, `start` reads the file and builds a `replay::Entry` (status 200, `Content-Type` from the extension, `complete: true`) and returns
`Client::replayed(entry, url, plan)`, the path that replay and the planned `route` mocks use (`http.rs:993`). That gives the timing record, the `network` line and
the body type with no per-kind code.

This puts `file:` into `bare-net`. The cost: `Url` must carry a `file:` value, so `file:` is the one scheme that needs Design A's change to `Scheme` (a `File` variant,
host empty, path the decoded path). `parse` stays strict and `Url::parse_file` is called only by the `file:` document code. A redirect cannot reach it: `redirect_allowed`
(`browser_session.rs:575`) and the `Location` join use `parse`. The alternative is a file loader above `Client` in `bare`, one call in each of the 3 loaders. It keeps
`Url` http(s) but repeats the hook, and a forgotten loader means a subresource that does not load (safe), not one that loads too much. The owner can pick (question 6).
Hypothesis for this document: the loader copy is safer and the `Client` hook is shorter.

### 6.3 Who may open a file URL (the owner's call)

The facts: the MCP server speaks stdio and is started by the agent's host. `upload` and `open file=` already read any local path that the agent names, with no root. A page script
cannot read a `file:` resource that the page loads (no `fetch`; a script gets masked errors, to verify). But `open file:///etc/passwd` shows the text in the snapshot, so a
prompt-injected agent in a host that has no file tool could read local files through Bare. Bare cannot tell if the agent's host is local.

| Option                                                                                                                            | Result                                                                                                                                                                                                                                                   |
| --------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 1. Allowed whenever the server runs (like `upload`)                                                                               | Shortest. Opens a read gadget for an agent that has no file access.                                                                                                                                                                                      |
| 2. Off by default. A root turns it on: `bare-mcp --file-root DIR` (or `BARE_FILE_ROOT`), set by the user in the MCP configuration | The agent cannot change it. A file under the root, after `canonicalize`, may be opened and loaded. Everything else is refused with the reason and the flag name. Playwright's MCP server does the same (a workspace root, a flag for more; from memory). |
| 3. A per-call argument `open root=...`                                                                                            | The agent can set it, so a prompt-injected agent can too. No protection.                                                                                                                                                                                 |
| 4. Never                                                                                                                          | An agent that must test a local file starts a server.                                                                                                                                                                                                    |

Recommendation: option 2, with no default root. Setting `BARE_FILE_ROOT=.` is one word. This is the owner's call (question 1).

## 7. Navigation rules

Who starts the navigation decides what is allowed. `Session::navigate` (`browser_session.rs:822`) knows only a URL today.

| Starter                                              | `about:blank` | `data:` | `file:`                   | `http(s)` |
| ---------------------------------------------------- | ------------- | ------- | ------------------------- | --------- |
| The agent (`open`, `goto`)                           | yes           | yes     | yes, under the root (6.3) | yes       |
| A link, a form or a script (`location`) from http(s) | yes           | no      | no                        | yes       |
| The same from `file:`                                | yes           | no      | yes, same root            | yes       |
| The same from `data:` or `about:blank`               | yes           | no      | no                        | yes       |
| A redirect (`Location`)                              | no            | no      | no                        | yes       |

`reload` of a `data:` or `about:blank` document builds it again from the URL, with no network. `back` and `forward` over these entries work the same way (the history keeps the
href as a `String`, `Hist`, `browser_session.rs:177`). `history.pushState` in an opaque document resolves its URL against a base that does not exist, so a relative URL is
a `SecurityError`; a fragment-only URL works (to verify against Chrome). The existing refusal of a `data:` navigation by a script
(`UErr::Scheme` from `nu::parse`) stays: it is the Chrome rule.

## 8. Cost

Rule: the http(s) path stays at about 0 instructions and 0 bytes. All numbers are hypotheses until the rows run.

| Place                                      | Design B                                                                                                                                   |
| ------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------ |
| `load_document` (`browser_session.rs:585`) | One test of the first bytes of `url` before `Url::parse`, for each document                                                                |
| `Client::start`                            | One host compare (`opaque.invalid`) beside the block list gate. A fork copies one more `Option<Arc>` if the `Client` hook of 6.2 is chosen |
| `Dom::fetch_base`                          | One `Alt` test per call (a `port == 0` test, as `Rec::is_alt` does)                                                                        |
| `origin_of`, `doc_cookie_*`, storage       | One `Origin` test, in the functions that already read the origin                                                                           |
| Memory                                     | 0 for an http(s) page. An opaque document holds its href once (the history entry)                                                          |

Cost gate rows by PR, from `tools/js/cost_rows.txt` (all exist there):

- PR a and b: `session_load`, `loader_load`, `fetch_load`, `navigation_load`, `web_apis_load`.
- PR d: `resources_load`, `loader_load`, `session_load`, plus `fetch_load` if `Client` gets `file_root`.

Each PR records its rows in a new progress file (rapid mode: a row over the rule is recorded, not blocking).

## 9. Build plan

Each PR is under about 700 lines. Tests go in new files, `<module>_doc_<topic>_tests.rs`. PR c and PR d wait for the owner's answers (section 10).

| PR  | Content                                                                                                                                                                                                                                                                      | Estimate   |
| --- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------- |
| a   | `Doc` and `Origin`. `about:blank` for `open` and `goto`. The origin guards for storage, cookie, IndexedDB, caches, permissions, BroadcastChannel, service worker. The six origin comparisons. The synthetic base and its five leak points. Error text for the other schemes. | 500 to 700 |
| b   | `data:` processor (media type, base64 and percent), the document from the type (`blob_document`), size limit, `Origin: null`, cross-site cookies, no `Referer`.                                                                                                              | 300 to 450 |
| c   | Navigation rules of section 7 (starter), `reload`, `back` and `forward`, `pushState` in an opaque document.                                                                                                                                                                  | 200 to 350 |
| d1  | `file:` document under `--file-root`: parse, root check, regular files, types, refusal text. Replaces the `file:` assertion of the MCP test. Windows path rules.                                                                                                             | 400 to 600 |
| d2  | `file:` subresources: script, style, image, with the refusals of 6.2.                                                                                                                                                                                                        | 300 to 500 |

### Tests

PR a (`crates/bare`, `crates/mcp`):

- `open about:blank` gives `location.href == "about:blank"`, an empty body, `location.origin == "null"`.
- `localStorage`, `sessionStorage`, `document.cookie`, `indexedDB.open` and `caches.open` throw or refuse with `SecurityError` in `about:blank`. The profile file has no `"null"` origin after a run.
- Two `about:blank` documents are not the same origin (`pushState`, a `cssRules` read and a `postMessage` check each fail across them).
- A page fills the blank document with `document.write` or `innerHTML`, then a click works and the snapshot shows it.
- `goto about:blank` from an http(s) page, then `back`, restores the first page.
- The wire test: a local server records the headers of a `fetch` from the blank document. `Origin: null`, no `Referer`, and no header holds `opaque.invalid`.
- A relative `<script src="x.js">` in `about:blank` does not reach the network (a local server counts requests: 0).
- An http(s) page still gets `Origin: http://...` and `Referer` as before (a regression test).

PR b:

- A `data:text/html,...` page with spaces, `#`, quotes and a newline (with #1214's `step_url`) opens, and `document.URL` equals the URL without the fragment handling of the processor.
- `;base64`, `;charset=`, a missing media type (text/plain), an invalid base64 body, a body over `max_url_bytes` and a non-displayable type each give the plain error or document that 3 lists.
- `data:image/svg+xml,...` and `data:image/png;base64,...` show as an image document.
- `fetch('https://local/api')` from a `data:` page: `Origin: null`; the server's CORS answer decides; a `Set-Cookie` with `SameSite=Lax` is not sent back, `SameSite=None; Secure` is.
- A script in the page that sets `location.href = 'data:...'` is refused.
- The existing frame and worker tests for `blob:` and `data:` still pass (`browser_child_blob_tests.rs`).

PR c:

- The table of section 7, one row each, from a local http page, a `data:` page and (after d1) a `file:` page.
- `reload` of a `data:` page keeps its content and runs its scripts again.

PR d1 and d2:

- With no root: `open file:///...` fails with the flag name in the text. The MCP test changes to read it.
- With a root: a file in the root opens. `..` and a symlink that leaves the root are refused. A directory, a FIFO and a file over the size limit are refused.
- `file://server/share` and a `%2f` in a path are refused. On Windows (not run here): `C:`-relative, `\\?\`, `CON`.
- A `file:` page loads a script, a style sheet and an image from its folder. A `type=module` script and `fetch` of a `file:` URL fail with the console text.
- An http page with `<script src="file:///...">`, an `<img src="file:///...">` and a redirect to `file:///...` load nothing (a counter on the file read).
- End to end, headless, on the release `bare-mcp`, with a local folder.

## 10. Recommendation

Build Design B, variant B1, in the order a, b, c, d1, d2.

- `Url` stays "a fetchable http(s) URL" for 24 of the 52 sites and for all of `bare-net`. The new code is in `bare`.
- A missed site fails closed. A web page cannot reach `file:`, because the loader never gets a `file:` URL.
- Cost on the http(s) path is about 0.
- B1 can become B2 later with no change of behavior. A and the `Client` hook of 6.2 stay possible for `file:` only.

## 11. Questions for the owner

1. Who may open `file:` URLs? Recommendation: off by default, on with `--file-root DIR` / `BARE_FILE_ROOT` (6.3, option 2). Or like `upload` (option 1)? Or never?
2. Is an `html` parameter on `open` wanted, or are `about:blank` plus a script and `data:` enough?
3. Synthetic base (B1, the smaller step) or no base (B2, the cleaner type)?
4. Is an opaque origin for `file:` right (Firefox), or the shared `"file://"` bucket of Chrome, so that `localStorage` works on file pages?
5. Is a directory listing for `file:///dir/` wanted, or is "a directory" as an error enough?
6. `file:` reading in `bare-net` (`Client` hook, shorter) or in `bare` above the three loaders (safer)?
7. May PR a and b ship before the answer to question 1? They contain no file access.
8. Is `@font-face` from a file page needed in the first build, or does it wait for evidence?

## 12. Not verified

- Every browser behavior in section 3 marked "from memory" and each `to verify` in sections 5 to 7: Chrome and Firefox were not run in this session.
- Which Chrome rule applies to `Referer` from a `file:` document, `isSecureContext` and mixed content for `data:` documents, and `document.cookie` on a top-level `about:blank`
  (spec: `SecurityError`; the behavior of Chrome is not checked).
- The grouping of the 52 `Url::parse` sites (2.4) was made by reading each line. The count 52 comes from `grep`. The split into D, S and I may be off by a few.
- The five leak points of the synthetic host (B1) were found by reading `browser_fetch.rs` and `resources.rs`. The wire test is what proves there is no sixth.
- `Dom::fetch_base` and `Rec::is_alt` behavior with an `Alt` document entry was read, not run.
- The cost numbers in section 5 and 8 are hypotheses. No row was run.
- Windows: no code was read for the Windows file API, and nothing was run. The rules of 6.1 for Windows come from the platform documentation, from memory.
- Whether a `file:` script error leaks text to the page (masked or not) in Bare: not checked.
- Whether `bare-mcp` is ever wrapped so that a remote client reaches it: not checked. `offstage` was not read for this.
- The MCP `open` receipt and the snapshot for a `data:` page (the "redirect to another address" note at `main.rs:725`) were not checked.
- PR #1214 was read from its diff (`gh pr diff`), not built.
