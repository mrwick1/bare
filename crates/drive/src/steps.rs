//! The step file: one step on each line. `#` starts a comment line. A quoted text is `"..."` with `\"` and `\\`; `${NAME}` in a quoted
//! text or a URL is the value of a variable or a secret (`--var`, `--secrets`).
//!
//! ```text
//! open URL                    a new session (a new profile: empty storage), as a new window
//! open URL microphone="WAV"   use a looping PCM WAV on the secure origin of URL
//! open URL state="FILE"       the same, but the session starts from a file that `save-state` (or Playwright's `storageState`) made:
//!                             its cookies, `localStorage` and `sessionStorage`. A missing or bad file fails the step
//! save-state "FILE"           write the cookies, `localStorage` and `sessionStorage` of the session to FILE (mode 0600; it holds live
//!                             credentials). The step output gives counts only. IndexedDB is not saved
//! goto URL                    the address bar of the session
//! reload
//! back, forward           the history of the session, as the mouse buttons of the window do
//! click LOC
//! type LOC "text"             click the field, select its text, type one key in each tick (a line feed is Enter); "" clears it
//! fill LOC "text"             click the field, select its text, then insert the whole text as one edit, as Chrome's `Input.insertText`
//!                             (Playwright `fill`): one `beforeinput` and one `input`, no keys, so a page renders once and not once for each
//!                             character. A line feed is text. "" clears it. Use `type` for a field that needs keys (autocomplete, masks)
//! fill LOC "text" keys=last   the same, but the last character is one typed key (a line feed is Enter): a widget that waits for a key
//!                             (autocomplete) sees one, and the page renders about twice and not once for each character
//! press [LOC] KEY              at the element (it takes the focus first) or the focused element: Enter, Tab, Escape, a, Shift+Tab, Control+a
//! click|dblclick LOC force,  press LOC KEY force
//!                             the same, but an element with `aria-disabled="true"` is not refused (it still gets events); a disabled
//!                             control is
//! scroll LOC|page DY          the wheel over the element (or the middle of the window), DY CSS pixels down
//! expect LOC STATE            visible hidden enabled disabled checked unchecked focused | count N | text="x" | value~"x"
//! expect url="x" | url~"x"
//! expect title="x" | title~"x"
//! expect js "expression"      true in the page (an assertion: do not change the page in it)
//! expect cookie NAME [absent | value="x" | value~"x"]   the jar has (or lacks) the cookie that a request to the page would send
//! expect notification [title="x"|title~"x"] [body="x"|body~"x"]   a live web notification of the page that matches
//! expect notification new     an event of a notification (shown, replaced, closed, clicked, permission-requested) that no agent read
//! cookie set NAME VALUE [domain=D] [path=P]   put a cookie in the jar of the session (quote a VALUE that holds `=`); D is a host
//!                             (default: the host of the page), P defaults to /. A refused cookie (a public suffix) fails the step
//! wait ...                    the same as expect
//! shot NAME                   a PNG of the window: OUT/NAME.png
//! timeout MS                  the time limit of each later step (default 10000)
//! ```
//!
//! `open`, `goto` and `reload` return at once; the later steps wait for the document.
//!
//! LOC is `css="..."`, `role=NAME` with an optional `name="..."` or `name~"..."`, `label=`, `text=` or `placeholder=` (see `locate.rs`).

use crate::locate::{Locator, Text};
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Visible,
    Hidden,
    Enabled,
    Disabled,
    Checked,
    Unchecked,
    Focused,
    Count(usize),
    Text(Text),
    Value(Text),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Check {
    El(Locator, State),
    Url(Text),
    Title(Text),
    Js(String),
    Cookie(String, CookieState),
    Notification(NoteCheck),
}

#[derive(Clone, Debug, PartialEq)]
pub enum EventCheck {
    Download(u64),
    Tab { ready: bool, url: Text },
    Request { url: Text, method: bare_net::http::Method, status: u16 },
}

/// `expect notification`: the filters of a live notification, or with `new` any event of the log that no agent read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NoteCheck {
    pub title: Option<Text>,
    pub body: Option<Text>,
    pub new: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum CookieState {
    Present,
    Absent,
    Value(Text),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// The URL, an optional state file and an optional microphone WAV.
    Open(String, Option<String>, Option<String>),
    SaveState(String),
    Goto(String),
    Reload,
    Back,
    Forward,
    Click(Locator),
    Type(Locator, String),
    /// Click the field, select its text, then insert the whole text as one edit (no keys). `true`: the last character is a typed key.
    Fill(Locator, String, bool),
    /// Pick options of a `<select>` by label or value.
    Select(Locator, Vec<String>),
    Check(Locator, bool),
    Hover(Locator),
    DblClick(Locator),
    /// Press on the first element, move the pointer to the second, release.
    Drag(Locator, Locator),
    /// Set the files of an `<input type=file>` from local paths.
    Upload(Locator, Vec<String>),
    /// A key at the focused element, or at the element of the locator (focused first).
    Press(Option<Locator>, String),
    Scroll(Option<Locator>, f64),
    Expect(Check),
    ExpectEvent { check: EventCheck, since_test: bool },
    Shot(String),
    Timeout(u64),
    CookieSet { name: String, value: String, domain: Option<String>, path: Option<String> },
    /// Mock requests of this session (`bare_net::routes`).
    Route(bare_net::routes::Spec),
    /// Remove one rule, or all of them (`None`).
    Unroute(Option<u64>),
}

#[derive(Clone, Debug)]
pub struct Step {
    /// The line number in the file, from 1.
    pub line: usize,
    /// The line as written, with `${NAME}` and not the value.
    pub text: String,
    pub action: Action,
    /// A last word `force` on `click`, `dblclick` or `press`: act on an `aria-disabled` element.
    pub force: bool,
}

/// One word of a line: a bare word, `key=value` or `key~value` (the value may be quoted), or a quoted text.
#[derive(Debug, PartialEq)]
enum Word {
    Bare(String),
    Pair(String, bool, String),
    Quoted(String),
}

fn words(line: &str) -> Result<Vec<Word>, String> {
    let mut out = Vec::new();
    let mut it = line.chars().peekable();
    loop {
        while it.next_if(|c| c.is_whitespace()).is_some() {}
        let Some(&c) = it.peek() else { return Ok(out) };
        if c == '"' {
            out.push(Word::Quoted(quoted(&mut it)?));
            continue;
        }
        let mut head = String::new();
        while let Some(c) = it.next_if(|c| !c.is_whitespace() && *c != '=' && *c != '~' && *c != '"') {
            head.push(c);
        }
        match it.next_if(|c| *c == '=' || *c == '~') {
            Some(op) => {
                let value = if it.peek() == Some(&'"') {
                    quoted(&mut it)?
                } else {
                    let mut v = String::new();
                    while let Some(c) = it.next_if(|c| !c.is_whitespace() && *c != '"') {
                        v.push(c);
                    }
                    if it.peek() == Some(&'"') {
                        return Err(format!("a quote inside {head}={v}: quote the whole value"));
                    }
                    v
                };
                out.push(Word::Pair(head, op == '~', value));
            }
            None if it.peek() == Some(&'"') => return Err(format!("a quote after {head:?}: put a space or = before it")),
            None => out.push(Word::Bare(head)),
        }
    }
}

fn quoted(it: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Result<String, String> {
    it.next();
    let mut s = String::new();
    loop {
        match it.next() {
            Some('"') => return Ok(s),
            Some('\\') => match it.next() {
                Some('n') => s.push('\n'),
                Some(c) => s.push(c),
                None => return Err("a quoted text ends with \\".into()),
            },
            Some(c) => s.push(c),
            None => return Err("a quoted text has no closing quote".into()),
        }
    }
}

/// Put the values of `${NAME}` in.
fn expand(s: &str, vars: &HashMap<String, String>) -> Result<String, String> {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find("${") {
        out.push_str(&rest[..i]);
        let end = rest[i..].find('}').ok_or("a ${ with no }")? + i;
        let name = &rest[i + 2..end];
        out.push_str(vars.get(name).ok_or_else(|| format!("no variable or secret named {name}"))?);
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

/// Parse the step file. `vars` holds the variables and the secrets.
pub fn parse(src: &str, vars: &HashMap<String, String>) -> Result<Vec<Step>, String> {
    let mut steps = Vec::new();
    for (i, line) in src.lines().enumerate() {
        let text = line.trim();
        if text.is_empty() || text.starts_with('#') {
            continue;
        }
        let (body, force) = match text.strip_suffix(" force") {
            Some(b) if matches!(b.split_whitespace().next(), Some("click" | "dblclick" | "press")) => (b.trim_end(), true),
            _ => (text, false),
        };
        let action = parse_line(body, vars).map_err(|e| format!("line {}: {e}", i + 1))?;
        steps.push(Step { line: i + 1, text: text.to_string(), action, force });
    }
    Ok(steps)
}

fn parse_line(line: &str, vars: &HashMap<String, String>) -> Result<Action, String> {
    let (verb, raw) = line.split_once(char::is_whitespace).map_or((line, ""), |(v, r)| (v, r.trim()));
    // A URL can hold `=` and `~`: the argument of these verbs is the rest of the line, quoted or not.
    let one = || {
        let arg = if raw.starts_with('"') {
            let mut it = raw.chars().peekable();
            let s = quoted(&mut it)?;
            if it.next().is_some() {
                return Err(format!("{verb} takes one argument"));
            }
            s
        } else if raw.is_empty() || raw.contains(char::is_whitespace) {
            return Err(format!("{verb} takes one argument"));
        } else {
            raw.to_string()
        };
        expand(&arg, vars)
    };
    if verb == "open" && !raw.starts_with('"') {
        // The URL may itself contain '=' and '~': split it before reading the options.
        if let Some(i) = raw.find(char::is_whitespace) {
            let mut state = None;
            let mut microphone = None;
            for word in words(&raw[i..])? {
                let Word::Pair(key, false, value) = word else { return Err("open URL [state=FILE] [microphone=WAV]".into()) };
                let field = match key.as_str() {
                    "state" => &mut state,
                    "microphone" => &mut microphone,
                    _ => return Err(format!("open: unknown option {key}")),
                };
                if value.is_empty() || field.is_some() {
                    return Err(format!("open: give {key} one nonempty path"));
                }
                *field = Some(expand(&value, vars)?);
            }
            return Ok(Action::Open(expand(&raw[..i], vars)?, state, microphone));
        }
    }
    let w = if matches!(verb, "open" | "goto" | "press" | "shot" | "timeout" | "save-state" | "route") { Vec::new() } else { words(raw)? };
    let rest = &w[..];
    Ok(match verb {
        "open" => Action::Open(one()?, None, None),
        "save-state" => Action::SaveState(one()?),
        "goto" => Action::Goto(one()?),
        "reload" if raw.is_empty() => Action::Reload,
        "back" if raw.is_empty() => Action::Back,
        "forward" if raw.is_empty() => Action::Forward,
        "click" => match locator(rest, vars)? {
            (loc, n) if n == rest.len() => Action::Click(loc),
            _ => return Err("click LOC".into()),
        },
        "type" | "fill" => {
            let (loc, used) = locator(rest, vars)?;
            match &rest[used..] {
                [Word::Quoted(t)] if verb == "fill" => Action::Fill(loc, expand(t, vars)?, false),
                [Word::Quoted(t), Word::Pair(k, false, v)] if verb == "fill" && k == "keys" && v == "last" => Action::Fill(loc, expand(t, vars)?, true),
                [Word::Quoted(t)] if verb == "type" => Action::Type(loc, expand(t, vars)?),
                rest => {
                    let form = if verb == "fill" { "fill LOC \"text\" [keys=last]" } else { "type LOC \"text\"" };
                    return Err(match rest.first() {
                        None => format!("{form}: the text is missing"),
                        Some(Word::Quoted(_)) => form.into(),
                        Some(_) => format!("{form}: put the text in double quotes"),
                    });
                }
            }
        }
        "check" | "uncheck" | "hover" | "dblclick" => match locator(rest, vars)? {
            (loc, n) if n == rest.len() => match verb {
                "check" => Action::Check(loc, true),
                "uncheck" => Action::Check(loc, false),
                "hover" => Action::Hover(loc),
                _ => Action::DblClick(loc),
            },
            _ => return Err(format!("{verb} LOC")),
        },
        "drag" => {
            let (from, used) = locator(rest, vars)?;
            match rest.get(used) {
                Some(Word::Bare(t)) if t == "to" => match locator(&rest[used + 1..], vars) {
                    Ok((to, n)) if used + 1 + n == rest.len() => Action::Drag(from, to),
                    _ => return Err("drag LOC to LOC".into()),
                },
                _ => return Err("drag LOC to LOC".into()),
            }
        }
        "select" | "upload" => {
            let (loc, used) = locator(rest, vars)?;
            let vals = rest[used..].iter().map(|w| match w {
                Word::Quoted(t) => expand(t, vars),
                _ => Err(String::new()),
            }).collect::<Result<Vec<_>, _>>();
            match vals {
                Ok(v) if !v.is_empty() => if verb == "select" { Action::Select(loc, v) } else { Action::Upload(loc, v) },
                _ => return Err(format!("{verb} LOC \"{}\" [\"{}\" ...]", if verb == "select" { "option" } else { "path" }, if verb == "select" { "option2" } else { "path2" })),
            }
        }
        "press" => {
            // `press KEY`, or `press LOC KEY`: a key is one word, and a locator has `=` or `~` in its first word.
            let (loc, key) = match raw.split_once(char::is_whitespace) {
                Some((first, _)) if first.len() > 1 && first.contains(['=', '~']) => {
                    let w = words(raw)?;
                    match locator(&w, vars)? {
                        (loc, n) if n + 1 == w.len() => match &w[n] {
                            Word::Bare(k) => (Some(loc), expand(k, vars)?),
                            _ => return Err("press [LOC] KEY".into()),
                        },
                        _ => return Err("press [LOC] KEY".into()),
                    }
                }
                _ => (None, one()?),
            };
            bare::control::key_events(&key).ok_or_else(|| format!("not a key: {key}"))?;
            Action::Press(loc, key)
        }
        "scroll" => {
            let (loc, used) = match rest.first() {
                Some(Word::Bare(p)) if p == "page" => (None, 1),
                _ => locator(rest, vars).map(|(l, n)| (Some(l), n))?,
            };
            match &rest[used..] {
                [Word::Bare(d)] => Action::Scroll(loc, d.parse().map_err(|_| format!("not a number: {d}"))?),
                _ => return Err("scroll LOC|page DY".into()),
            }
        }
        "expect" | "wait" => match rest.first() {
            Some(Word::Bare(k)) if matches!(k.as_str(), "download" | "tab" | "request") => event_check(rest, vars)?,
            _ => Action::Expect(check(rest, vars)?),
        },
        "cookie" => match rest {
            [Word::Bare(set), name, value, opts @ ..] if set == "set" => {
                let (mut domain, mut path) = (None, None);
                for o in opts {
                    match o {
                        Word::Pair(k, false, v) if k == "domain" => domain = Some(expand(v, vars)?),
                        Word::Pair(k, false, v) if k == "path" => path = Some(expand(v, vars)?),
                        _ => return Err("cookie set NAME VALUE [domain=D] [path=P]".into()),
                    }
                }
                Action::CookieSet { name: plain(name, vars)?, value: plain(value, vars)?, domain, path }
            }
            _ => return Err("cookie set NAME VALUE [domain=D] [path=P]".into()),
        },
        "route" => route(raw, vars)?,
        "unroute" => match rest {
            [] => Action::Unroute(None),
            [Word::Bare(a)] if a == "all" => Action::Unroute(None),
            [Word::Bare(n)] => Action::Unroute(Some(n.trim_start_matches('#').parse().map_err(|_| "unroute [ID | all]")?)),
            _ => return Err("unroute [ID | all]".into()),
        },
        "shot" => {
            let name = one()?;
            if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
                return Err("a shot name has only letters, digits, - and _".into());
            }
            Action::Shot(name)
        }
        "timeout" => Action::Timeout(one()?.parse().map_err(|_| "timeout MS")?),
        _ => return Err(format!("not a step: {verb}")),
    })
}

/// `route URL_GLOB fulfill|abort|delay [status=N] [header=Name:Value]... [body=TEXT | file=PATH] [type=MIME] [error=KIND] [ms=N] [method=M] [times=N]`.
/// The URL is the first word (it can hold `=`), or a quoted text.
fn route(raw: &str, vars: &HashMap<String, String>) -> Result<Action, String> {
    const USAGE: &str = "route URL_GLOB fulfill [status=N] [header=Name:Value]... [body=TEXT | file=PATH] [type=MIME] [method=M] [times=N] | route URL_GLOB abort [error=failed|refused|timeout|reset|dns] | route URL_GLOB delay ms=N";
    let mut it = raw.trim().chars().peekable();
    let url = if it.peek() == Some(&'"') {
        quoted(&mut it)?
    } else {
        let mut u = String::new();
        while let Some(c) = it.next_if(|c| !c.is_whitespace()) {
            u.push(c);
        }
        u
    };
    let tail: String = it.collect();
    let w = words(&tail)?;
    let Some((Word::Bare(action), opts)) = w.split_first() else { return Err(USAGE.into()) };
    let mut p = bare_net::routes::Parts { url: expand(&url, vars)?, action: Some(action.clone()), ..Default::default() };
    for o in opts {
        let Word::Pair(k, false, v) = o else { return Err(USAGE.into()) };
        let v = expand(v, vars)?;
        match k.as_str() {
            "status" => p.status = Some(v.parse().map_err(|_| format!("not a status: {v}"))?),
            "header" => {
                let (n, val) = v.split_once(':').ok_or("header=Name:Value")?;
                p.headers.push((n.trim().to_string(), val.trim().to_string()));
            }
            "body" => p.body = Some(v),
            "file" => p.body_file = Some(v),
            "type" => p.content_type = Some(v),
            "error" => p.error = Some(v),
            "ms" => p.delay_ms = Some(v.parse().map_err(|_| format!("not a number: {v}"))?),
            "method" => p.method = Some(v),
            "times" => p.times = Some(v.parse().map_err(|_| format!("not a number: {v}"))?),
            _ => return Err(USAGE.into()),
        }
    }
    p.spec().map(Action::Route)
}

fn text_of(op: bool, v: String) -> Text {
    if op { Text::Has(v) } else { Text::Is(v) }
}

/// A locator at the start of `w`, and how many words it used.
fn locator(w: &[Word], vars: &HashMap<String, String>) -> Result<(Locator, usize), String> {
    // `frame=f1` first: the locator after it is looked for in that frame.
    if let Some(Word::Pair(k, false, v)) = w.first()
        && k == "frame"
    {
        let path = crate::snap::parse_path(&expand(v, vars)?)?;
        let (loc, used) = locator(&w[1..], vars)?;
        return Ok((Locator::Frame(path, Box::new(loc)), used + 1));
    }
    let (loc, used) = locator_only(w, vars)?;
    match w.get(used) {
        Some(Word::Pair(k, false, v)) if k == "nth" => {
            if matches!(loc, Locator::Ref(_)) {
                return Err("nth does not apply to a ref: a ref names one element".into());
            }
            let n = expand(v, vars)?.parse().map_err(|_| format!("not a match number: nth={v} (use nth=0 for the first)"))?;
            Ok((Locator::Nth(Box::new(loc), n), used + 1))
        }
        _ => Ok((loc, used)),
    }
}

fn locator_only(w: &[Word], vars: &HashMap<String, String>) -> Result<(Locator, usize), String> {
    let Some(Word::Pair(k, op, v)) = w.first() else { return Err("a locator is missing (ref=, css=, role=, label=, text=, placeholder=)".into()) };
    let v = expand(v, vars)?;
    let t = text_of(*op, v.clone());
    Ok(match k.as_str() {
        "css" if !op => (Locator::Css(v), 1),
        "role" if !op => match w.get(1) {
            Some(Word::Pair(n, op, name)) if n == "name" => (Locator::Role(v.to_ascii_lowercase(), Some(text_of(*op, expand(name, vars)?))), 2),
            _ => (Locator::Role(v.to_ascii_lowercase(), None), 1),
        },
        "label" => (Locator::Label(t), 1),
        "text" => (Locator::Text(t), 1),
        "placeholder" => (Locator::Placeholder(t), 1),
        "ref" if !op => (Locator::Ref(v.trim_start_matches('e').parse().map_err(|_| format!("not a ref: {v} (use ref=e7)"))?), 1),
        _ => return Err(format!("not a locator: {k}")),
    })
}

/// A bare or quoted word, with its variables put in.
fn plain(w: &Word, vars: &HashMap<String, String>) -> Result<String, String> {
    match w {
        Word::Bare(s) | Word::Quoted(s) => expand(s, vars),
        Word::Pair(k, ..) => Err(format!("quote a text that holds = or ~: {k}")),
    }
}

fn event_check(w: &[Word], vars: &HashMap<String, String>) -> Result<Action, String> {
    let (w, since_test) = match w.split_last() {
        Some((Word::Pair(k, false, v), rest)) if k == "since" && v == "test" => (rest, true),
        _ => (w, false),
    };
    let check = match w {
        [Word::Bare(kind), Word::Pair(b, false, bytes)] if kind == "download" && b == "bytes" => {
            EventCheck::Download(expand(bytes, vars)?.parse().map_err(|_| "expect download bytes=N")?)
        }
        [Word::Bare(kind), Word::Bare(state), Word::Pair(u, op, url)]
            if kind == "tab" && matches!(state.as_str(), "requested" | "ready") && u == "url" =>
        {
            EventCheck::Tab { ready: state == "ready", url: text_of(*op, expand(url, vars)?) }
        }
        [Word::Bare(kind), Word::Pair(u, op, url), Word::Pair(m, false, method), Word::Pair(s, false, status)]
            if kind == "request" && u == "url" && m == "method" && s == "status" =>
        {
            use bare_net::http::Method::*;
            let method = match expand(method, vars)?.as_str() {
                "GET" => Get, "POST" => Post, "PUT" => Put, "PATCH" => Patch,
                "DELETE" => Delete, "HEAD" => Head, "OPTIONS" => Options,
                _ => return Err("expect request: unknown HTTP method".into()),
            };
            let status = expand(status, vars)?.parse().ok().filter(|n| (100..=599).contains(n))
                .ok_or("expect request: status must be 100–599")?;
            EventCheck::Request { url: text_of(*op, expand(url, vars)?), method, status }
        }
        _ => return Err("expect download bytes=N | expect tab requested|ready url=URL | expect request url=URL method=METHOD status=N [since=test]".into()),
    };
    Ok(Action::ExpectEvent { check, since_test })
}

fn check(w: &[Word], vars: &HashMap<String, String>) -> Result<Check, String> {
    match w {
        [Word::Bare(k), rest @ ..] if k == "notification" => {
            let mut c = NoteCheck::default();
            for x in rest {
                match x {
                    Word::Bare(n) if n == "new" => c.new = true,
                    Word::Pair(k, op, v) if k == "title" => c.title = Some(text_of(*op, expand(v, vars)?)),
                    Word::Pair(k, op, v) if k == "body" => c.body = Some(text_of(*op, expand(v, vars)?)),
                    _ => return Err("expect notification [title=\"x\"|title~\"x\"] [body=\"x\"|body~\"x\"] | expect notification new".into()),
                }
            }
            return Ok(Check::Notification(c));
        }
        [Word::Bare(k), name, rest @ ..] if k == "cookie" => {
            let state = match rest {
                [] => CookieState::Present,
                [Word::Bare(a)] if a == "absent" => CookieState::Absent,
                [Word::Pair(k, op, v)] if k == "value" => CookieState::Value(text_of(*op, expand(v, vars)?)),
                _ => return Err("expect cookie NAME [absent | value=\"x\" | value~\"x\"]".into()),
            };
            return Ok(Check::Cookie(plain(name, vars)?, state));
        }
        [Word::Pair(k, op, v)] if k == "url" => return Ok(Check::Url(text_of(*op, expand(v, vars)?))),
        [Word::Pair(k, op, v)] if k == "title" => return Ok(Check::Title(text_of(*op, expand(v, vars)?))),
        [Word::Bare(k), Word::Quoted(js)] if k == "js" => return Ok(Check::Js(expand(js, vars)?)),
        _ => {}
    }
    let (loc, used) = locator(w, vars)?;
    let state = match &w[used..] {
        [Word::Bare(s)] => match s.as_str() {
            "visible" => State::Visible,
            "hidden" => State::Hidden,
            "enabled" => State::Enabled,
            "disabled" => State::Disabled,
            "checked" => State::Checked,
            "unchecked" => State::Unchecked,
            "focused" => State::Focused,
            _ => return Err(format!("not a state: {s}")),
        },
        [Word::Bare(c), Word::Bare(n)] if c == "count" => State::Count(n.parse().map_err(|_| format!("not a count: {n}"))?),
        [Word::Pair(k, op, v)] if k == "text" => State::Text(text_of(*op, expand(v, vars)?)),
        [Word::Pair(k, op, v)] if k == "value" => State::Value(text_of(*op, expand(v, vars)?)),
        rest => {
            let form = "expect LOC visible|hidden|enabled|disabled|checked|unchecked|focused|count N|text=\"x\"|value=\"x\"";
            return Err(if rest.is_empty() { format!("{form}: the state is missing") } else { form.into() });
        }
    };
    Ok(Check::El(loc, state))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(line: &str) -> Result<Action, String> {
        let vars = HashMap::from([("PASS".to_string(), "p\"w".to_string())]);
        parse_line(line, &vars)
    }

    #[test]
    fn steps_parse() {
        assert_eq!(p("click role=button name=\"Sign in\""), Ok(Action::Click(Locator::Role("button".into(), Some(Text::Is("Sign in".into()))))));
        assert_eq!(p("click role=menuitem name~\"sign out\""), Ok(Action::Click(Locator::Role("menuitem".into(), Some(Text::Has("sign out".into()))))));
        assert_eq!(p("type label=\"Password\" \"${PASS}\""), Ok(Action::Type(Locator::Label(Text::Is("Password".into())), "p\"w".into())));
        assert_eq!(p("type css=\"input[name=q]\" \"a\\\"b\\n\""), Ok(Action::Type(Locator::Css("input[name=q]".into()), "a\"b\n".into())));
        assert_eq!(p("fill label=\"Password\" \"${PASS}\""), Ok(Action::Fill(Locator::Label(Text::Is("Password".into())), "p\"w".into(), false)));
        assert_eq!(p("fill css=\"#q\" \"\""), Ok(Action::Fill(Locator::Css("#q".into()), "".into(), false)));
        assert_eq!(p("fill css=\"#q\""), Err("fill LOC \"text\" [keys=last]: the text is missing".into()));
        assert_eq!(p("fill css=\"#q\" \"ab\" keys=last"), Ok(Action::Fill(Locator::Css("#q".into()), "ab".into(), true)));
        assert_eq!(p("fill css=\"#q\" \"ab\" keys=all"), Err("fill LOC \"text\" [keys=last]".into()));
        assert_eq!(p("select label=\"Country\" \"Kenya\""), Ok(Action::Select(Locator::Label(Text::Is("Country".into())), vec!["Kenya".into()])));
        assert_eq!(p("select css=\"#f\" \"a\" \"b c\""), Ok(Action::Select(Locator::Css("#f".into()), vec!["a".into(), "b c".into()])));
        assert_eq!(p("check ref=e3"), Ok(Action::Check(Locator::Ref(3), true)));
        assert_eq!(p("uncheck ref=e3"), Ok(Action::Check(Locator::Ref(3), false)));
        assert_eq!(p("hover text=\"Menu\""), Ok(Action::Hover(Locator::Text(Text::Is("Menu".into())))));
        assert_eq!(p("dblclick ref=e1"), Ok(Action::DblClick(Locator::Ref(1))));
        assert_eq!(p("drag ref=e1 to css=\"#z\""), Ok(Action::Drag(Locator::Ref(1), Locator::Css("#z".into()))));
        assert!(p("drag ref=e1").is_err());
        assert_eq!(p("upload css=\"input\" \"/a b/c.txt\" \"d.txt\""), Ok(Action::Upload(Locator::Css("input".into()), vec!["/a b/c.txt".into(), "d.txt".into()])));
        assert!(p("select ref=e1").is_err() && p("upload ref=e1 bare").is_err() && p("check ref=e1 \"x\"").is_err());
        assert_eq!(p("expect css=\"li\" count 3"), Ok(Action::Expect(Check::El(Locator::Css("li".into()), State::Count(3)))));
        assert_eq!(p("expect url~\"/agents?q=x\""), Ok(Action::Expect(Check::Url(Text::Has("/agents?q=x".into())))));
        assert_eq!(p("wait js \"1 + 1 == 2\""), Ok(Action::Expect(Check::Js("1 + 1 == 2".into()))));
        assert_eq!(p("scroll page 600"), Ok(Action::Scroll(None, 600.0)));
        assert_eq!(p("cookie set consent 1"), Ok(Action::CookieSet { name: "consent".into(), value: "1".into(), domain: None, path: None }));
        assert_eq!(p("cookie set a \"b=c\" domain=x.test path=/p"), Ok(Action::CookieSet { name: "a".into(), value: "b=c".into(), domain: Some("x.test".into()), path: Some("/p".into()) }));
        assert_eq!(p("expect cookie sid"), Ok(Action::Expect(Check::Cookie("sid".into(), CookieState::Present))));
        assert_eq!(p("expect cookie sid absent"), Ok(Action::Expect(Check::Cookie("sid".into(), CookieState::Absent))));
        assert_eq!(p("expect cookie sid value~\"ab\""), Ok(Action::Expect(Check::Cookie("sid".into(), CookieState::Value(Text::Has("ab".into()))))));
        assert_eq!(p("open http://a.test/x?q=1"), Ok(Action::Open("http://a.test/x?q=1".into(), None, None)));
        assert_eq!(p("open http://a.test/x?q=1 state=\"s/${PASS}.json\""), Ok(Action::Open("http://a.test/x?q=1".into(), Some("s/p\"w.json".into()), None)));
        assert_eq!(p("open http://a.test state=f.json"), Ok(Action::Open("http://a.test".into(), Some("f.json".into()), None)));
        assert_eq!(p("save-state \"out/s.json\""), Ok(Action::SaveState("out/s.json".into())));
        assert_eq!(p("save-state s.json"), Ok(Action::SaveState("s.json".into())));
        for bad in ["open http://a.test state=", "open http://a.test state=\"f\" x", "save-state", "save-state a b"] {
            assert!(p(bad).is_err(), "{bad}");
        }
        assert_eq!(p("press Shift+Tab"), Ok(Action::Press(None, "Shift+Tab".into())));
        assert_eq!(p("press ref=e9 Enter"), Ok(Action::Press(Some(Locator::Ref(9)), "Enter".into())));
        assert_eq!(p("press css=\"#a\" Enter"), Ok(Action::Press(Some(Locator::Css("#a".into())), "Enter".into())));
        assert_eq!((p("back"), p("forward")), (Ok(Action::Back), Ok(Action::Forward)));
        assert!(p("back now").is_err());
        assert_eq!(p("goto http://a.test/x?q=1&r=~2"), Ok(Action::Goto("http://a.test/x?q=1&r=~2".into())));
        assert_eq!(p("expect placeholder~\"search\" value=\"\""), Ok(Action::Expect(Check::El(Locator::Placeholder(Text::Has("search".into())), State::Value(Text::Is("".into()))))));
        for bad in ["cookie", "cookie set a", "cookie set a b secure=1", "expect cookie", "expect cookie a shiny", "click", "type css=\"a\"", "expect css=\"a\" shiny", "nope", "type css=\"a\" \"${NOPE}\"", "shot ../x", "press Hyper+x", "click role=button\"x\"", "type css=\"a\" \"open"] {
            assert!(p(bad).is_err(), "{bad}");
        }
    }
}
