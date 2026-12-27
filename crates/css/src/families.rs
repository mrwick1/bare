//! The family lists that `font-family` names.
//!
//! A value is 8 bytes and `Copy`, so it cannot hold a list. `font-family` holds the keyword `serif`, `sans-serif` or `monospace` for a list
//! that is only that word. Any other list gets a number from `intern`: `Value::Number(id << 2 | face)`. `id` stands for the list, the same
//! in every document of the process. `face` is the built-in face that the first name gives (see `face_of_name`), so that layout needs no
//! table lookup. `text` gives the list back as Chrome writes it. The first `id` is 1 (`INITIAL`).

use crate::tokenizer::Token;
use crate::values::{Keyword, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Different lists at most. A page has a few.
const MAX_LISTS: usize = 1 << 16;
/// The longest name that is kept, in bytes.
const MAX_NAME: usize = 1 << 10;

/// A name in a list. A generic family (`serif`, `system-ui`) is a word and not a name of a font.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Name {
    pub text: Arc<str>,
    pub generic: bool,
}

struct List {
    /// The list as Chrome writes it.
    text: Arc<str>,
    names: Box<[Name]>,
}

struct Table {
    lists: Vec<List>,
    by_text: HashMap<Arc<str>, u32>,
}

/// The initial value of `font-family`: the list `"Times New Roman"`, as in Chrome on Linux. It is the first list of the table. The built-in face
/// for it is Noto Sans: with no installed fonts, a page that names no font keeps the sans face.
pub const INITIAL: Value = Value::Number((1 << 2) as f32);

impl Default for Table {
    fn default() -> Table {
        let names = vec![Name { text: "Times New Roman".into(), generic: false }];
        let text: Arc<str> = serialise(&names).into();
        Table { by_text: HashMap::from([(text.clone(), 1)]), lists: vec![List { text, names: names.into() }] }
    }
}

static TABLE: Mutex<Option<Table>> = Mutex::new(None);

const GENERIC: [&str; 13] = ["serif", "sans-serif", "monospace", "cursive", "fantasy", "system-ui", "ui-serif", "ui-sans-serif", "ui-monospace", "ui-rounded", "math", "emoji", "fangsong"];
/// Words that a list may not hold as a bare name.
const RESERVED: [&str; 6] = ["inherit", "initial", "unset", "revert", "revert-layer", "default"];

/// The built-in face that a name gives: Noto Sans Mono for a monospace name, Noto Serif for a serif name, Noto Sans for any other name. A name
/// with `mono` in it (`monospace`, `ui-monospace`, `SFMono-Regular`, `JetBrains Mono`), a name with the word `code` (`Source Code Pro`, `Fira
/// Code`), `Menlo`, `Monaco`, `Consolas` or `Courier` is monospace. A name with `serif` and no `sans` in it, `Times New Roman`, `Georgia`,
/// `Cambria`, `Garamond`, `Palatino`, `Book Antiqua` and a few more is serif. We cannot know that a font is missing, and a page that lists
/// `Verdana, monospace` wants proportional text. A name over 48 bytes is sans.
fn face_of_name(name: &str) -> Keyword {
    if name.len() > 48 {
        return Keyword::SansSerif;
    }
    let name = name.to_ascii_lowercase();
    let name = name.as_str();
    let mono = name.contains("mono") || name.split(' ').any(|w| w == "code") || matches!(name, "menlo" | "monaco" | "consolas" | "courier" | "courier new");
    let serif = (name.contains("serif") && !name.contains("sans"))
        || ["garamond", "palatino", "baskerville", "caslon"].iter().any(|w| name.contains(w))
        || matches!(name, "times" | "times new roman" | "georgia" | "cambria" | "book antiqua" | "bookman" | "bookman old style" | "century schoolbook" | "constantia" | "charter" | "didot" | "hoefler text" | "iowan old style" | "bodoni mt");
    if mono {
        Keyword::Monospace
    } else if serif {
        Keyword::Serif
    } else {
        Keyword::SansSerif
    }
}

/// The value for a list of tokens (the part after `font-family:`), or `None` when the list is not good: Chrome drops the declaration then.
/// A name is one string, or idents that white space separates (`Segoe UI`). Names are separated by commas.
pub fn parse<'a>(tokens: impl Iterator<Item = Token<'a>>) -> Option<Value> {
    let names = list(tokens)?;
    if let [Name { text, generic: true }] = &names[..] {
        match &**text {
            "serif" => return Some(Value::Keyword(Keyword::Serif)),
            "sans-serif" => return Some(Value::Keyword(Keyword::SansSerif)),
            "monospace" => return Some(Value::Keyword(Keyword::Monospace)),
            _ => {}
        }
    }
    let face = match face_of_name(&names[0].text) {
        Keyword::Monospace => 2,
        Keyword::Serif => 1,
        _ => 0,
    };
    let id = intern(names)?;
    Some(Value::Number((id << 2 | face) as f32))
}

/// The names of a list of tokens, or `None` when the list is not good. Names are separated by commas; a name is one string or idents.
pub fn list<'a>(tokens: impl Iterator<Item = Token<'a>>) -> Option<Vec<Name>> {
    let mut names: Vec<Name> = Vec::new();
    // The name being read: its words, and whether it was a string.
    let (mut word, mut string, mut words) = (String::new(), false, 0usize);
    let end = |word: &mut String, string: &mut bool, words: &mut usize, names: &mut Vec<Name>| -> Option<()> {
        if *words == 0 || word.len() > MAX_NAME {
            return None;
        }
        let lower = word.to_ascii_lowercase();
        let bare = !*string && *words == 1;
        if bare && RESERVED.contains(&lower.as_str()) {
            return None;
        }
        let generic = bare && GENERIC.contains(&lower.as_str());
        names.push(Name { text: if generic { lower.into() } else { std::mem::take(word).into() }, generic });
        word.clear();
        (*string, *words) = (false, 0);
        Some(())
    };
    for token in tokens {
        match token {
            Token::Whitespace => {}
            Token::Ident(w) if !string => {
                if words > 0 {
                    word.push(' ');
                }
                word.push_str(&w);
                words += 1;
            }
            Token::String(s) if words == 0 => {
                word.push_str(&s);
                (string, words) = (true, 1);
            }
            Token::Comma => end(&mut word, &mut string, &mut words, &mut names)?,
            _ => return None,
        }
    }
    end(&mut word, &mut string, &mut words, &mut names)?;
    Some(names)
}

fn intern(names: Vec<Name>) -> Option<u32> {
    let text: Arc<str> = serialise(&names).into();
    let mut guard = TABLE.lock().unwrap_or_else(|e| e.into_inner());
    let t = guard.get_or_insert_with(Table::default);
    if let Some(&id) = t.by_text.get(&text) {
        return Some(id);
    }
    if t.lists.len() >= MAX_LISTS {
        return None;
    }
    t.lists.push(List { text: text.clone(), names: names.into() });
    let id = t.lists.len() as u32;
    t.by_text.insert(text, id);
    Some(id)
}

/// Is `name` one identifier that Chrome writes with no quotes? Not `--x`, not a digit first, not `-` and a digit.
fn is_plain(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else { return false };
    let ok = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-' || !c.is_ascii();
    let second = name.chars().nth(1);
    ok(first) && name.chars().all(ok) && !first.is_ascii_digit() && !(first == '-' && (second == Some('-') || second.is_some_and(|c| c.is_ascii_digit()) || second.is_none()))
}

fn serialise(names: &[Name]) -> String {
    let mut out = String::new();
    for (i, n) in names.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        let t = n.text.to_ascii_lowercase();
        if n.generic || (is_plain(&n.text) && !GENERIC.contains(&t.as_str()) && !RESERVED.contains(&t.as_str())) {
            out.push_str(&n.text);
            continue;
        }
        out.push('"');
        for c in n.text.chars() {
            match c {
                '"' | '\\' => {
                    out.push('\\');
                    out.push(c);
                }
                c if c < ' ' || c == '\u{7f}' => out.push_str(&format!("\\{:x} ", c as u32)),
                c => out.push(c),
            }
        }
        out.push('"');
    }
    out
}

/// The list of a value as Chrome writes it, if the value is a `font-family` list.
pub fn text(v: Value) -> Option<String> {
    match v {
        Value::Keyword(k) => Some(k.name().to_string()),
        Value::Number(n) => get(n).map(|l| l.text.to_string()),
        _ => None,
    }
}

/// The names of the list of a value, in order.
pub fn names(v: Value) -> Option<Box<[Name]>> {
    match v {
        Value::Keyword(k) => Some(Box::new([Name { text: k.name().into(), generic: true }])),
        Value::Number(n) => get(n).map(|l| l.names.clone()),
        _ => None,
    }
}

fn get(n: f32) -> Option<ListRef> {
    let id = (n as u32 >> 2).checked_sub(1)? as usize;
    let mut guard = TABLE.lock().unwrap_or_else(|e| e.into_inner());
    guard.get_or_insert_with(Table::default).lists.get(id).map(|l| ListRef { text: l.text.clone(), names: l.names.clone() })
}

struct ListRef {
    text: Arc<str>,
    names: Box<[Name]>,
}

/// The built-in face of a `font-family` value: `Monospace`, `Serif`, `SansSerif`, or `Upright` for the letters of vertical text (`flow.rs`). It needs no table.
pub fn generic(v: Value) -> Keyword {
    match v {
        Value::Keyword(k @ (Keyword::Monospace | Keyword::Serif | Keyword::Upright)) => k,
        Value::Number(n) => match n as u32 & 3 {
            2 => Keyword::Monospace,
            1 => Keyword::Serif,
            _ => Keyword::SansSerif,
        },
        _ => Keyword::SansSerif,
    }
}
