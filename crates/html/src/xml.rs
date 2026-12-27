//! XML: `DOMParser` with an XML type. The rules are those of XML 1.0 and Namespaces in XML, as Chrome applies them: names keep their case, every
//! tag is closed, and an element is in the namespace that its `xmlns` attributes say.
//!
//! A text with an error gives the tree up to the error, with a `parsererror` element as the first child of the top element (as in Chrome).
//!
//! Not kept: processing instructions, the internal subset of a doctype (an entity that it declares is an error), and the namespace of an
//! attribute with a prefix other than `xml`, `xmlns` and `xlink`. A CDATA section becomes a text node.

use crate::charref;
use crate::dom::{Document, NodeId, Ns};
use std::borrow::Cow;
use std::collections::HashMap;

type Res<T> = Result<T, &'static str>;

struct Open<'a> {
    node: NodeId,
    name: &'a str,
    /// The prefixes that this element declares.
    declared: Vec<&'a str>,
}

struct Parser<'a> {
    src: &'a str,
    at: usize,
    doc: Document,
    open: Vec<Open<'a>>,
    /// The namespaces of each prefix, the one of the innermost element last. The prefix of the default namespace is empty.
    bound: HashMap<&'a str, Vec<String>>,
    top: Option<NodeId>,
    /// An XHTML doctype declares the entities of HTML.
    html_entities: bool,
}

/// Parse an XML text. It always gives a document: see the top of this file for a text with an error.
pub fn parse(text: &str) -> Document {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let text = if text.contains('\r') { Cow::Owned(text.replace("\r\n", "\n").replace('\r', "\n")) } else { Cow::Borrowed(text) };
    let mut p = Parser { src: &text, at: 0, doc: Document::new(), open: Vec::new(), bound: HashMap::new(), top: None, html_entities: false };
    if let Err(message) = p.run() {
        p.report(message);
    }
    p.doc
}

fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n')
}

fn is_name(name: &str) -> bool {
    let ok = |b: u8, first: bool| b.is_ascii_alphabetic() || b == b'_' || b >= 0x80 || !first && (b.is_ascii_digit() || matches!(b, b'-' | b'.'));
    let part = |p: &str| p.bytes().enumerate().all(|(i, b)| ok(b, i == 0)) && !p.is_empty();
    match name.split_once(':') {
        Some((prefix, local)) => part(prefix) && part(local),
        None => part(name),
    }
}

impl<'a> Parser<'a> {
    fn rest(&self) -> &'a str {
        &self.src[self.at..]
    }

    fn eat(&mut self, what: &str) -> bool {
        let hit = self.rest().starts_with(what);
        self.at += if hit { what.len() } else { 0 };
        hit
    }

    /// The text up to `end`. The place moves past `end`.
    fn until(&mut self, end: &str, message: &'static str) -> Res<&'a str> {
        let text = &self.rest()[..self.rest().find(end).ok_or(message)?];
        self.at += text.len() + end.len();
        Ok(text)
    }

    /// Skip white space. Was there any?
    fn space(&mut self) -> bool {
        let n = self.rest().bytes().take_while(|&b| is_space(b)).count();
        self.at += n;
        n > 0
    }

    fn name(&mut self) -> Res<&'a str> {
        let rest = self.rest();
        let end = rest.bytes().position(|b| is_space(b) || matches!(b, b'/' | b'>' | b'=' | b'<' | b'"' | b'\'' | b'?')).unwrap_or(rest.len());
        let name = &rest[..end];
        if !is_name(name) {
            return Err("a name is not valid");
        }
        self.at += end;
        Ok(name)
    }

    fn run(&mut self) -> Res<()> {
        if self.src.starts_with("<?xml") && self.src.as_bytes().get(5).is_some_and(|&b| is_space(b)) {
            self.until("?>", "the XML declaration has no end")?;
        }
        while self.at < self.src.len() {
            let rest = self.rest();
            if !rest.starts_with('<') {
                let text = &rest[..rest.find('<').unwrap_or(rest.len())];
                self.text(text)?;
                self.at += text.len();
            } else if self.eat("<!--") {
                let text = self.until("--", "a comment has no end")?;
                if !self.eat(">") {
                    return Err("a comment has two hyphens inside");
                }
                let parent = self.parent();
                self.doc.append_comment_to(parent, text);
            } else if self.eat("<![CDATA[") {
                let text = self.until("]]>", "a CDATA section has no end")?;
                let parent = self.open.last().ok_or("a CDATA section is outside the top element")?.node;
                self.doc.append_text(parent, text);
            } else if self.eat("<!DOCTYPE") {
                self.doctype()?;
            } else if self.eat("<?") {
                if self.name()?.eq_ignore_ascii_case("xml") {
                    return Err("the XML declaration is not at the start");
                }
                self.until("?>", "a processing instruction has no end")?;
            } else if self.eat("</") {
                self.end_tag()?;
            } else {
                self.at += 1;
                self.start_tag()?;
            }
        }
        match (self.open.is_empty(), self.top) {
            (true, Some(_)) => Ok(()),
            (true, None) => Err("the document is empty"),
            _ => Err("an element has no end tag"),
        }
    }

    fn parent(&self) -> NodeId {
        self.open.last().map_or(self.doc.root(), |o| o.node)
    }

    fn text(&mut self, text: &'a str) -> Res<()> {
        let Some(parent) = self.open.last().map(|o| o.node) else {
            return if text.bytes().all(is_space) { Ok(()) } else { Err("there is text outside the top element") };
        };
        if text.contains("]]>") {
            return Err("the text has \"]]>\"");
        }
        let text = self.decode(text)?;
        self.doc.append_text(parent, &text);
        Ok(())
    }

    /// Replace the references of a text (`&amp;`, `&#38;`).
    fn decode(&self, text: &'a str) -> Res<Cow<'a, str>> {
        if text.bytes().any(|b| b < 0x20 && !is_space(b)) {
            return Err("a character is not allowed in XML");
        }
        if !text.contains('&') {
            return Ok(Cow::Borrowed(text));
        }
        let mut out = String::with_capacity(text.len());
        let mut parts = text.split('&');
        out.push_str(parts.next().unwrap_or(""));
        for part in parts {
            let (name, after) = part.split_once(';').ok_or("a reference has no \";\"")?;
            match name {
                "amp" => out.push('&'),
                "lt" => out.push('<'),
                "gt" => out.push('>'),
                "quot" => out.push('"'),
                "apos" => out.push('\''),
                _ if name.starts_with('#') => out.push(number(&name[1..]).ok_or("a character number is not valid")?),
                _ => match charref::decode(&part[..=name.len()], false) {
                    Some((letter, used)) if self.html_entities && used == name.len() + 1 => out.push_str(&letter),
                    _ => return Err("an entity is not defined"),
                },
            }
            out.push_str(after);
        }
        Ok(Cow::Owned(out))
    }

    fn doctype(&mut self) -> Res<()> {
        if self.top.is_some() || self.doc.children(self.doc.root()).any(|n| matches!(self.doc.data(n), crate::dom::NodeData::Doctype(_))) {
            return Err("a doctype is not at its place");
        }
        self.space();
        let name = self.name()?;
        let start = self.at;
        let (mut quote, mut subset) = (None, false);
        let len = self.rest().bytes().position(|b| {
            match (quote, b) {
                (Some(q), _) if q == b => quote = None,
                (Some(_), _) => {}
                (None, b'"' | b'\'') => quote = Some(b),
                (None, b'[') => subset = true,
                (None, b']') => subset = false,
                (None, b'>') => return !subset,
                _ => {}
            }
            false
        });
        let len = len.ok_or("the doctype has no end")?;
        self.html_entities = self.src[start..start + len].contains("-//W3C//DTD XHTML ");
        self.at = start + len + 1;
        self.doc.append_doctype(name);
        Ok(())
    }

    fn end_tag(&mut self) -> Res<()> {
        let name = self.name()?;
        self.space();
        if self.open.last().is_none_or(|o| o.name != name) {
            return Err("the start tag and the end tag do not match");
        }
        if !self.eat(">") {
            return Err("an end tag has no \">\"");
        }
        self.close();
        Ok(())
    }

    fn close(&mut self) {
        for prefix in self.open.pop().map_or(Vec::new(), |o| o.declared) {
            self.bound.get_mut(prefix).and_then(Vec::pop);
        }
    }

    /// The namespace of a prefix. An empty text is no namespace.
    fn lookup(&self, prefix: &str) -> Option<&str> {
        if prefix == "xml" {
            return Some(Ns::Xml.uri());
        }
        self.bound.get(prefix)?.last().map(String::as_str)
    }

    fn start_tag(&mut self) -> Res<()> {
        let name = self.name()?;
        if self.open.is_empty() && self.top.is_some() {
            return Err("there is a second top element");
        }
        let mut attrs: Vec<(&'a str, Cow<'a, str>)> = Vec::new();
        let empty = loop {
            let space = self.space();
            if self.eat("/>") {
                break true;
            }
            if self.eat(">") {
                break false;
            }
            if !space {
                return Err("a start tag is not valid");
            }
            let key = self.name()?;
            self.space();
            if !self.eat("=") {
                return Err("an attribute has no value");
            }
            self.space();
            let quote = if self.eat("\"") { "\"" } else if self.eat("'") { "'" } else { return Err("the value of an attribute has no quotes") };
            let start = self.at;
            let value = self.until(quote, "the value of an attribute has no end")?;
            if value.contains('<') {
                self.at = start;
                return Err("the value of an attribute has a \"<\"");
            }
            let value = if value.contains(['\n', '\t']) { Cow::Owned(self.decode(value)?.replace(['\n', '\t'], " ")) } else { self.decode(value)? };
            attrs.push((key, value));
        };
        let mut keys: Vec<&str> = attrs.iter().map(|a| a.0).collect();
        keys.sort_unstable();
        if keys.windows(2).any(|w| w[0] == w[1]) {
            return Err("an element has the same attribute two times");
        }
        let mut declared = Vec::new();
        for (key, value) in &attrs {
            let prefix = if *key == "xmlns" { "" } else if let Some(p) = key.strip_prefix("xmlns:") { p } else { continue };
            self.bound.entry(prefix).or_default().push(value.to_string());
            declared.push(prefix);
        }
        let mut list = Vec::with_capacity(attrs.len());
        for (key, value) in attrs {
            let ns = match key.split_once(':') {
                Some(("xmlns", _)) => Some(Ns::Xmlns),
                Some((prefix, _)) => Ns::from_uri(self.lookup(prefix).ok_or("the prefix of an attribute has no namespace")?),
                None => (key == "xmlns").then_some(Ns::Xmlns),
            };
            list.push((ns.filter(|n| matches!(n, Ns::Xml | Ns::Xmlns | Ns::Xlink)), key, value));
        }
        let (prefix, local) = name.split_once(':').map_or((None, name), |(p, l)| (Some(p), l));
        let uri = match prefix {
            Some(p) => self.lookup(p).ok_or("the prefix of an element has no namespace")?,
            None => self.lookup("").unwrap_or(""),
        }
        .to_string();
        let node = self.doc.insert_element_uri(self.parent(), &uri, prefix, local, &list);
        self.top.get_or_insert(node);
        self.open.push(Open { node, name, declared });
        if empty {
            self.close();
        }
        Ok(())
    }

    /// Put the `parsererror` element in the tree.
    fn report(&mut self, message: &str) {
        let before = &self.src[..self.at.min(self.src.len())];
        let line = before.matches('\n').count() + 1;
        let column = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
        let none: &[(&str, &str)] = &[];
        let doc = &mut self.doc;
        let parent = self.top.unwrap_or_else(|| {
            let html = doc.insert_element(doc.root(), None, "html", none);
            doc.insert_element(html, None, "body", none)
        });
        let first = doc.children(parent).next();
        let style = "display: block; white-space: pre; border: 2px solid #c77; padding: 0 1em 0 1em; margin: 1em; background-color: #fdd; color: black";
        let error = doc.insert_element(parent, first, "parsererror", &[("style", style)]);
        let head = doc.insert_element(error, None, "h3", none);
        doc.append_text(head, "This page contains the following errors:");
        let what = doc.insert_element(error, None, "div", &[("style", "font-family:monospace;font-size:12px")]);
        doc.append_text(what, &format!("error on line {line} at column {column}: {message}\n"));
        let below = doc.insert_element(error, None, "h3", none);
        doc.append_text(below, "Below is a rendering of the page up to the first error.");
    }
}

/// The character of `#38` or `#x26`, without the `#`.
fn number(digits: &str) -> Option<char> {
    let (digits, radix) = digits.strip_prefix('x').map_or((digits, 10), |d| (d, 16));
    if digits.starts_with('+') {
        return None;
    }
    let c = char::from_u32(u32::from_str_radix(digits, radix).ok()?)?;
    (c >= ' ' && !matches!(c, '\u{fffe}' | '\u{ffff}') || matches!(c, '\t' | '\n' | '\r')).then_some(c)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dom::NodeData;

    /// The tree as text: `{namespace}name[attributes](children)`.
    fn show(xml: &str) -> String {
        fn node(doc: &Document, n: NodeId, out: &mut String) {
            match *doc.data(n) {
                NodeData::Text(t) => *out += &format!("'{}'", doc.text(t)),
                NodeData::Comment(t) => *out += &format!("<!{}>", doc.text(t)),
                NodeData::Doctype(t) => *out += &format!("!{}", doc.text(t)),
                NodeData::Element { name, attrs } => {
                    *out += &format!("{{{}}}{}", doc.element_uri(n), doc.atom_str(name));
                    for a in doc.attrs(attrs) {
                        *out += &format!("[{}={}]", doc.atom_str(a.name), doc.text(a.value));
                    }
                }
                _ => {}
            }
            if doc.children(n).next().is_some() {
                out.push('(');
                doc.children(n).for_each(|c| node(doc, c, out));
                out.push(')');
            }
        }
        let doc = parse(xml);
        let mut out = String::new();
        doc.children(doc.root()).for_each(|c| node(&doc, c, &mut out));
        out
    }

    #[test]
    fn names_keep_their_case_and_a_link_has_text() {
        assert_eq!(show("<?xml version='1.0'?>\n<rss><link>a</link><pubDate/></rss>\n"), "{}rss({}link('a'){}pubDate)");
    }

    #[test]
    fn namespaces_follow_the_declarations() {
        assert_eq!(show("<f xmlns='u'><e/><x:g xmlns:x='v'><h xmlns=''/></x:g><e/></f>"), "{u}f[xmlns=u]({u}e{v}g[xmlns:x=v]({}h[xmlns=]){u}e)");
        assert_eq!(show("<p xmlns='http://www.w3.org/1999/xhtml'/>"), "{http://www.w3.org/1999/xhtml}p[xmlns=http://www.w3.org/1999/xhtml]");
    }

    #[test]
    fn text_references_and_sections() {
        assert_eq!(show("<a b='1&lt;\n2'>x&amp;&#65;&#x42;\r\n<![CDATA[<i>&]]><!--c--><?p q?></a>"), "{}a[b=1< 2]('x&AB\n<i>&'<!c>)");
        assert_eq!(show("<!DOCTYPE html PUBLIC '-//W3C//DTD XHTML 1.0 Strict//EN' 'x'><a>&copy;</a>"), "!html{}a('©')");
        assert_eq!(show("<!DOCTYPE a [<!ELEMENT a (b)>]><a/>"), "!a{}a");
    }

    #[test]
    fn an_error_keeps_the_tree_before_it() {
        let bad = |xml: &str| show(xml).contains("parsererror");
        for xml in ["", "a", "<a>", "<a></b>", "<a b=1/>", "<a b/>", "<a b='' b=''/>", "<a/><b/>", "<a>&nbsp;</a>", "<a>&</a>", "<x:a/>", "<a x:b=''/>", "<a><!-- -- --></a>", "<a b='<'/>", " <?xml version='1.0'?><a/>", "<a>\u{1}</a>", "<1/>", "<a", "<a>&#0;</a>", "<é", "<a>é&é</a>"] {
            assert!(bad(xml), "{xml}");
        }
        let tree = show("<a>\n<b></a>");
        assert!(tree.starts_with("{}a({http://www.w3.org/1999/xhtml}parsererror") && tree.ends_with("'\n'{}b)"), "{tree}");
    }
}
