//! Make the `::before` and `::after` nodes of a document from its styles (CSS Generated Content). The nodes are in `dom/pseudo.rs`.
//!
//! The cascade cannot change the document, so the host calls `sync` after it, before each layout. A page with no pseudo-element pays two
//! `is_empty` checks. A page whose boxes ask for a counter or a quote pays a walk of the elements.
//!
//! The host lays out again at each step of an animation and after each change of a script. The styles say which boxes moved since the last `sync`
//! (`Last`), so a `sync` with the same tree looks at these boxes only, and walks only when a counter can have another value.

use bare_html::dom::{Document, NodeData, NodeId};

use crate::cascade::{ComputedStyle, Styles};
use crate::content::{self, Ask};
use crate::grid::Grid;
use crate::rare::Atom;
use crate::selector::LETTER;
use crate::values::{Keyword, Property, Value};

/// What moved in the styles since the last `sync`. The cascade writes it.
#[derive(Clone)]
pub(crate) struct Last {
    /// `Document::pseudo_stamp` and `Document::pseudo_revision` after it. `NEVER` before the first one.
    stamp: u64,
    revision: u64,
    /// The elements with a box that has another style, or that is new or gone.
    boxes: Vec<u32>,
    /// All the boxes are to be made again: a counter or a quote can have another value.
    all: bool,
    /// How many times all were made.
    #[cfg(test)]
    pub(crate) made: u32,
}

const NEVER: u64 = u64::MAX;

impl Default for Last {
    fn default() -> Last {
        Last { stamp: NEVER, revision: 0, boxes: Vec::new(), all: false, #[cfg(test)] made: 0 }
    }
}

impl Last {
    /// The boxes of `el` moved. `len` is how many elements have one: a longer list costs more than all of them.
    pub(crate) fn moved(&mut self, el: u32, counts: bool, len: usize) {
        self.all |= counts || self.boxes.len() > len;
        if self.stamp != NEVER && !self.all {
            self.boxes.push(el);
        }
    }

    pub(crate) fn counts(&mut self) {
        self.all = true;
    }
}

/// `sync` when the nodes are those of the last `sync` of `styles` and the tree is the same: only the boxes that moved. `false` when all are to be made.
fn sync_moved(doc: &mut Document, styles: &Styles) -> bool {
    let last = &mut *styles.synced();
    if last.all || last.stamp != doc.pseudo_stamp() || last.revision != doc.pseudo_revision(reads_attrs(styles)) {
        return false;
    }
    for el in last.boxes.drain(..) {
        let Some(el) = doc.node_at(el as usize) else { return false };
        for which in [crate::selector::BEFORE, crate::selector::AFTER] {
            let shown = doc.pseudo(el, which);
            let node = match styles.generated(el, which) {
                // The text is as it was: a counter that can have moved makes all again.
                Some(style) if reads(style) & ASKS != 0 => shown,
                Some(style) => {
                    let t = text(doc, styles, el, style, &|_| vec![0], &mut 0);
                    Some(doc.show_pseudo(el, which, &t))
                }
                None => {
                    doc.hide_pseudo(el, which);
                    shown
                }
            };
            if let Some(node) = node {
                styles.set_pseudo_node(node, el, which);
            }
        }
    }
    last.stamp = doc.pseudo_stamp();
    true
}

/// Show a pseudo node for each `::before` and `::after` box of `styles`, with the text of its `content`, and hide the others. Then
/// `styles` gives the style of each node.
pub fn sync(doc: &mut Document, styles: &Styles) {
    if !doc.has_pseudo() && !styles.has_generated() {
        styles.set_letters([]);
        return;
    }
    if !sync_moved(doc, styles) {
        sync_all(doc, styles);
        let last = &mut *styles.synced();
        (last.stamp, last.revision, last.all) = (doc.pseudo_stamp(), doc.pseudo_revision(reads_attrs(styles)), false);
        last.boxes.clear();
        #[cfg(test)]
        (last.made += 1);
    }
    let letters: Vec<_> = styles.with_part(LETTER).into_iter().filter_map(|(el, s)| first_letter(doc, styles, doc.node_at(el as usize)?).map(|(n, a, b)| (n, (a, b, s)))).collect();
    styles.set_letters(letters);
}

fn sync_all(doc: &mut Document, styles: &Styles) {
    let mut pairs = styles.generated_pairs();
    for (el, which) in doc.shown_pseudo() {
        if pairs.binary_search(&(el.index() as u32, which)).is_err() {
            doc.hide_pseudo(el, which);
        }
    }
    let mut nodes = Vec::with_capacity(pairs.len());
    let mut depth = 0;
    let mut show = |doc: &mut Document, el: NodeId, which: u8, text: String| nodes.push((doc.show_pseudo(el, which, &text), el, which));
    let walked = pairs.iter().any(|&(el, which)| doc.node_at(el as usize).and_then(|el| styles.generated(el, which)).is_some_and(|s| reads(s) & ASKS != 0));
    if walked {
        let mut texts = Vec::with_capacity(pairs.len());
        crate::counters::walk(doc, styles, &mut |el, which, scopes| {
            let Some(style) = styles.generated(el, which) else { return };
            texts.push((el, which, text(doc, styles, el, style, &|n| scopes.values(n), &mut depth)));
        });
        for (el, which, t) in texts {
            if let Ok(i) = pairs.binary_search(&(el.index() as u32, which)) {
                pairs.remove(i);
            }
            show(doc, el, which, t);
        }
    }
    // The rest: no counter to ask for, or not in the tree.
    for (el, which) in pairs {
        let Some(el) = doc.node_at(el as usize) else { continue };
        let Some(style) = styles.generated(el, which) else { continue };
        let t = text(doc, styles, el, style, &|_| vec![0], &mut 0);
        show(doc, el, which, t);
    }
    styles.set_pseudo_nodes(nodes);
}

/// The text of a box depends on the boxes before it: a counter or a quote.
pub(crate) const ASKS: u8 = 1;
/// The text of a box reads an attribute (`attr(x)`).
const ATTRS: u8 = 2;

/// What the `content` of a style reads. The cascade asks once for each different style and keeps the sum (`Styles::texts`).
pub(crate) fn reads(style: &ComputedStyle) -> u8 {
    let Value::Number(id) = style.picture(Property::Content) else { return 0 };
    let Some(t) = crate::urls::get(id as u32) else { return 0 };
    (if t.contains("counter") || t.contains("-quote") { ASKS } else { 0 }) | (if t.contains("attr(") { ATTRS } else { 0 })
}

/// Does the `content` of any style read an attribute (`attr(x)`)? Then a change of that attribute changes the text of a box and no style.
pub fn reads_attrs(styles: &Styles) -> bool {
    styles.texts() & ATTRS != 0
}

/// Does any element have a `::first-letter`? Then a text can get or lose it when nothing at the text changed. After `sync`, `Styles::letters_since`
/// has these texts.
pub fn has_letters(styles: &Styles) -> bool {
    !styles.with_part(LETTER).is_empty()
}

/// Can the text of a generated box change when nothing at its element changed (a counter, a quote, `attr(x)`)? After `sync`,
/// `Document::pseudo_since` has these boxes.
pub fn reads_text(styles: &Styles) -> bool {
    styles.has_generated() && styles.texts() != 0
}

fn text(doc: &Document, styles: &Styles, el: NodeId, style: &ComputedStyle, counter: &dyn Fn(&str) -> Vec<i32>, depth: &mut usize) -> String {
    let attr = |name: &str| doc.find_atom(name).and_then(|a| doc.attr(el, a)).map(str::to_string);
    let quotes = match style.picture(Property::Quotes) {
        Value::Keyword(Keyword::None) => None,
        Value::Grid(g) => match styles.grid(g) {
            Grid::Rare(r) => {
                let list: Vec<String> = r.0.iter().filter_map(|a| if let Atom::Str(s) = a { Some(s.to_string()) } else { None }).collect();
                Some(list.chunks_exact(2).map(|p| (p[0].clone(), p[1].clone())).collect())
            }
            _ => Some(content::english()),
        },
        _ => Some(content::english()),
    };
    content::text(style.picture(Property::Content), &Ask { attr: &attr, counter, quotes }, depth).unwrap_or_default()
}

/// The text node with the first letter of `el`, and the bytes of the letter with the punctuation around it (CSS Pseudo 4, 2.2).
fn first_letter(doc: &Document, styles: &Styles, el: NodeId) -> Option<(NodeId, u32, u32)> {
    let mut stack = vec![el];
    while let Some(n) = stack.pop() {
        match *doc.data(n) {
            NodeData::Text(span) => {
                let t = doc.text(span);
                let Some(start) = t.find(|c: char| !c.is_whitespace()) else { continue };
                let mark = |c: char| c.is_ascii_punctuation() || ('\u{2010}'..='\u{2027}').contains(&c) || matches!(c, '\u{ab}' | '\u{bb}' | '\u{a1}' | '\u{bf}');
                let mut end = start;
                let mut seen = false;
                for c in t[start..].chars() {
                    if c.is_whitespace() || seen && !mark(c) && !combines(c) {
                        break;
                    }
                    seen |= !mark(c);
                    end += c.len_utf8();
                }
                return Some((n, start as u32, end as u32));
            }
            NodeData::Element { .. } => {
                if n != el {
                    let Some(style) = styles.style(n) else { continue };
                    let out = !matches!(style.get(Property::Position), Value::Keyword(Keyword::Static | Keyword::Relative | Keyword::Sticky)) || style.get(Property::Float) != Value::Keyword(Keyword::None);
                    match style.get(Property::Display) {
                        Value::Keyword(Keyword::None) => continue,
                        _ if out => continue,
                        Value::Keyword(Keyword::Inline | Keyword::Block | Keyword::ListItem | Keyword::Contents | Keyword::FlowRoot) => {}
                        // A box in the line before the text: there is no first letter.
                        _ => return None,
                    }
                }
                let from = stack.len();
                stack.extend(doc.flat_children(n));
                stack[from..].reverse();
            }
            _ => {}
        }
    }
    None
}

/// A mark that sits on the letter before it.
fn combines(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{36f}' | '\u{200d}' | '\u{fe0f}' | '\u{93a}'..='\u{94f}' | '\u{d3e}'..='\u{d4d}')
}
