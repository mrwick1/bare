//! Make the `::before` and `::after` nodes of a document from its styles (CSS Generated Content). The nodes are in `dom/pseudo.rs`.
//!
//! The cascade cannot change the document, so the host calls `sync` after it, before each layout. A page with no pseudo-element pays two
//! `is_empty` checks. A page whose boxes ask for a counter or a quote pays a walk of the elements.

use bare_html::dom::{Document, NodeData, NodeId};

use crate::cascade::{ComputedStyle, Styles};
use crate::content::{self, Ask};
use crate::grid::Grid;
use crate::rare::Atom;
use crate::selector::LETTER;
use crate::values::{Keyword, Property, Value};

/// Show a pseudo node for each `::before` and `::after` box of `styles`, with the text of its `content`, and hide the others. Then
/// `styles` gives the style of each node.
pub fn sync(doc: &mut Document, styles: &Styles) {
    if !doc.has_pseudo() && !styles.has_generated() {
        return;
    }
    let mut pairs = styles.generated_pairs();
    for (el, which) in doc.shown_pseudo() {
        if pairs.binary_search(&(el.index() as u32, which)).is_err() {
            doc.hide_pseudo(el, which);
        }
    }
    let mut nodes = Vec::with_capacity(pairs.len());
    let mut depth = 0;
    let mut show = |doc: &mut Document, el: NodeId, which: u8, text: String| nodes.push((doc.show_pseudo(el, which, &text), el, which));
    let walked = pairs.iter().any(|&(el, which)| doc.node_at(el as usize).and_then(|el| styles.generated(el, which)).is_some_and(|s| asks(s)));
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
    let letters: Vec<_> = styles.with_part(LETTER).into_iter().filter_map(|(el, s)| first_letter(doc, styles, doc.node_at(el as usize)?).map(|(n, a, b)| (n, (a, b, s)))).collect();
    styles.set_letters(letters);
}

/// Does the `content` of any style read an attribute (`attr(x)`)? Then a change of that attribute changes the text of a box and no style.
pub fn reads_attrs(styles: &Styles) -> bool {
    styles.any_style(|s| matches!(s.picture(Property::Content), Value::Number(id) if crate::urls::get(id as u32).is_some_and(|t| t.contains("attr("))))
}

/// Can a text get or lose its `::first-letter` when nothing at its element changed?
pub fn reads_far(styles: &Styles) -> bool {
    !styles.with_part(LETTER).is_empty()
}

/// Can the text of a generated box change when nothing at its element changed (a counter, a quote, `attr(x)`)? After `sync`,
/// `Document::pseudo_since` has these boxes.
pub fn reads_text(styles: &Styles) -> bool {
    styles.has_generated() && (styles.any_style(asks) || reads_attrs(styles))
}

/// Does the text of the box depend on the boxes before it?
fn asks(style: &ComputedStyle) -> bool {
    let v = style.picture(Property::Content);
    matches!(v, Value::Number(id) if crate::urls::get(id as u32).is_some_and(|t| t.contains("counter") || t.contains("-quote")))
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
