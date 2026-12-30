//! `getElementsByTagName` and `getElementsByClassName` on `Document` and `Element`.
//!
//! These return a plain snapshot array of the matching descendants in tree order (not the element itself). They are
//! NOT live `HTMLCollection`s: `item` only (from the shared prototype of `wrap_coll`), no `namedItem`, and the array does not change when the tree does. The page
//! code the staging login needs only reads `length` and indexes the result at once (`webpack-runtime.js`).
//!
//! - The walk is iterative over the native tree, charges one step for each node (class lookups also charge for the
//!   length of the `class` attribute and the number of names). A result list has no cap. No document borrow is held while wrappers are made.
//! - `getElementsByTagName(name)`: `*` matches every element. Any other name is lowercased (ASCII) and compared with the
//!   element name for an HTML element. An SVG or MathML element is compared with its qualified name as given (case-sensitive), as the DOM
//!   Standard says for an HTML document. A name that is not in the document name table cannot match an HTML element, and a page with no
//!   foreign element costs nothing for it.
//! - `getElementsByClassName(names)`: `names` is split on ASCII white space; an element matches when its `class`
//!   attribute has every name (case-sensitive: the document is always in standards mode here, no quirks mode). No names:
//!   empty result. More than `max_class_tokens` distinct names is a Limit.

use crate::eng::Eng;
use crate::browser::*;
use crate::browser_dom::{NEAR, next_in, pick};
use crate::browser_scoped::*;
use bare_html::dom::{NodeData, NodeId};
use bare_js_api::{Args, Local};
use std::{collections::HashSet, rc::Rc};

pub(crate) fn install<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>) -> Res<'s, ()> {
    let p = d.p();
    for target in [p.element, p.document] {
        table!(rows1 = [
            Row::method(1, "getElementsByTagName", 1, by_tag),
            Row::method(1, "getElementsByTagNameNS", 2, by_tag_ns),
            Row::method(1, "getElementsByClassName", 1, by_class),
        ]);
        let targets = [d.obj_local(s, target)];
        d.install_rows(s, &targets, &rows1::T::<E>::V)?;
    }
    Ok(())
}

/// The last lists of the whole document, each with what it is a list of and the revision that it is right for. A page asks again and again
/// (`document.scripts[i]` in a loop). The newest is at the end.
pub(crate) type Finds = std::cell::RefCell<Vec<(Kind, Box<str>, u64, Rc<[NodeId]>)>>;

const MAX_FINDS: usize = 16;

/// What the text of a list in `Finds` is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// The name of `getElementsByTagName`.
    Tag,
    /// The tag of `document.scripts` and the like, and the attribute that its elements must have.
    Html(&'static str),
    /// The names of `getElementsByClassName`.
    Class,
}

/// `make`, or the list that it gave for the same question when nothing that it reads changed since.
fn found<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, root: NodeId, kind: Kind, text: &str, make: impl FnOnce(&mut Sc<'s, E>) -> Res<'s, Vec<NodeId>>) -> Res<'s, Rc<[NodeId]>> {
    let (tree, all) = {
        let doc = d.doc.borrow();
        if root != doc.root() {
            drop(doc);
            return Ok(make(s)?.into());
        }
        (doc.tree_revision(), doc.revision())
    };
    // A tag list reads the tree only.
    let rev = |kind| if matches!(kind, Kind::Tag | Kind::Html("")) { tree } else { all };
    let at = d.finds.borrow().iter().position(|f| f.0 == kind && *f.1 == *text && f.2 == rev(kind));
    let ids: Rc<[NodeId]> = match at {
        Some(i) => d.finds.borrow_mut().remove(i).3,
        None => {
            d.finds.borrow_mut().retain(|f| f.2 == rev(f.0));
            make(s)?.into()
        }
    };
    s.charge(1 + ids.len() as u64)?;
    let mut finds = d.finds.borrow_mut();
    if finds.len() == MAX_FINDS {
        finds.remove(0);
    }
    finds.push((kind, text.into(), rev(kind), ids.clone()));
    Ok(ids)
}

/// The elements under `root` for which `keep` says yes, in tree order. `cost` is charged for each node.
fn collect<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, root: NodeId, mut keep: impl FnMut(&bare_html::dom::Document, NodeId) -> (bool, u64)) -> Res<'s, Vec<NodeId>> {
    let doc = d.doc.borrow();
    let mut out = Vec::new();
    let (mut cur, mut depth) = (root, 0usize);
    while let Some((c, cd)) = next_in(&doc, root, cur, depth) {
        (cur, depth) = (c, cd);
        if !matches!(doc.data(c), NodeData::Element { .. }) {
            s.charge(1)?;
            continue;
        }
        let (yes, cost) = keep(&doc, c);
        s.charge(1 + cost)?;
        if yes {
            out.push(c);
        }
    }
    Ok(out)
}

/// `getElementsByTagNameNS(namespace, localName)`: `*` matches every namespace or name. The case counts.
fn by_tag_ns<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let root = d.nd_s(s, this)?;
    if a.len() < 2 {
        return Err(s.type_error("Failed to execute 'getElementsByTagNameNS': 2 arguments required."));
    }
    let arg0 = arg_s::<E>(s, a, 0);
    let uri = crate::browser_namespace::ns_arg(d, s, arg0)?.unwrap_or_default();
    let name = d.arg_str_s(s, a, 1)?;
    let ids = collect(d, s, root, |doc, c| ((name == "*" || doc.element_name(c) == name) && (uri == "*" || doc.element_uri(c) == uri), 0))?;
    wrap_coll_s(d, s, &ids)
}

fn by_tag<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let root = d.nd_s(s, this)?;
    if a.is_empty() {
        return Err(s.type_error("Failed to execute 'getElementsByTagName': 1 argument required, but only 0 present."));
    }
    let name = d.arg_str_s(s, a, 0)?;
    let ids = found(d, s, root, Kind::Tag, &name, |s| if name == "*" {
        collect(d, s, root, |_, _| (true, 0))
    } else {
        // An HTML element is compared with the lowercase name. An SVG or MathML element is compared, with its prefix, with the name as given.
        let (atom, foreign) = {
            let doc = d.doc.borrow();
            (doc.find_atom(&name.to_ascii_lowercase()), doc.has_foreign())
        };
        if atom.is_none() && !foreign {
            Ok(Vec::new())
        } else {
            collect(d, s, root, |doc, c| {
                let NodeData::Element { name: local, .. } = *doc.data(c) else { return (false, 0) };
                if !doc.is_foreign(c) {
                    return (Some(local) == atom, 0);
                }
                let own = doc.atom_str(local);
                (
                    match doc.element_prefix(c) {
                        None => name == own,
                        Some(p) => name.strip_prefix(p).and_then(|r| r.strip_prefix(':')) == Some(own),
                    },
                    0,
                )
            })
        }
    })?;
    wrap_coll_s(d, s, &ids)
}

/// `document.scripts`: the HTML `script` elements of the document in tree order, as a snapshot array like `getElementsByTagName`.
pub(crate) fn scripts<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    html_of_tag(d, s, this, "script")
}

/// `document.forms`: the same for `form` elements.
pub(crate) fn forms<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    html_of_tag(d, s, this, "form")
}

/// `document.images`, `embeds`: the HTML `img` and `embed` elements, like `scripts`.
pub(crate) fn images<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    html_of_tag(d, s, this, "img")
}

pub(crate) fn embeds<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    html_of_tag(d, s, this, "embed")
}

/// `document.links`: the HTML `a` and `area` elements that have an `href`.
pub(crate) fn links<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    html_with_attr(d, s, this, &["a", "area"], "href")
}

/// `document.anchors`: the HTML `a` elements that have a `name`.
pub(crate) fn anchors<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    html_with_attr(d, s, this, &["a"], "name")
}

fn html_of_tag<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, tag: &str) -> Res<'s, Local<'s>> {
    html_with_attr(d, s, this, &[tag], "")
}

/// The HTML elements of the document with one of `tags`, in tree order, that have the attribute `attr` (any, when it is empty).
/// A snapshot array, as `getElementsByTagName` gives.
fn html_with_attr<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, tags: &[&str], attr: &'static str) -> Res<'s, Local<'s>> {
    let root = d.nd_s(s, this)?;
    if !matches!(d.data(root), NodeData::Document) {
        return Err(s.type_error("Illegal invocation"));
    }
    let (atoms, want): (Vec<_>, _) = {
        let doc = d.doc.borrow();
        (tags.iter().filter_map(|t| doc.find_atom(t)).collect(), if attr.is_empty() { None } else { Some(doc.find_atom(attr)) })
    };
    let ids = found(d, s, root, Kind::Html(attr), tags[0], |s| if atoms.is_empty() || want == Some(None) {
        Ok(Vec::new())
    } else {
        collect(d, s, root, |doc, c| {
            let hit = matches!(doc.data(c), NodeData::Element { name, .. } if atoms.contains(name)) && !doc.is_foreign(c) && want.is_none_or(|a| a.is_some_and(|a| doc.attr(c, a).is_some()));
            (hit, 0)
        })
    })?;
    wrap_coll_s(d, s, &ids)
}

/// The elements under `root` with all the classes `want`, from the class index. `None`: walk the tree.
fn by_class_index<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, root: NodeId, want: &[&str]) -> Res<'s, Option<Vec<NodeId>>> {
    let doc = d.doc.borrow();
    let (mut cur, mut depth) = (root, 0);
    for _ in 0..NEAR {
        let Some(next) = next_in(&doc, root, cur, depth) else { return Ok(None) };
        (cur, depth) = next;
    }
    let mut work = 0;
    let found = want.iter().take(4).find_map(|w| doc.class_candidates(w, &mut work));
    let found = found.map(|c| pick(&doc, root, c, &mut work, |n, _, _| want.iter().all(|w| doc.has_class(n, w))));
    s.charge(work)?;
    Ok(found)
}

fn by_class<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let root = d.nd_s(s, this)?;
    if a.is_empty() {
        return Err(s.type_error("Failed to execute 'getElementsByClassName': 1 argument required, but only 0 present."));
    }
    let text = d.arg_str_s(s, a, 0)?;
    let mut seen = HashSet::new();
    let want: Vec<&str> = text.split_ascii_whitespace().filter(|t| seen.insert(*t)).collect();
    if want.len() > d.pl_limits().max_class_tokens {
        return Err(d.lim_s(s, "class-tokens"));
    }
    let ids = found(d, s, root, Kind::Class, &text, |s| if want.is_empty() {
        Ok(Vec::new())
    } else {
        if let Some(ids) = by_class_index(d, s, root, &want)? {
            return Ok(ids);
        }
        let mut steps = 0;
        let ids = collect(d, s, root, |doc, c| {
            steps += 1;
            let len = doc.attr(c, bare_html::dom::Atom::CLASS).map_or(0, str::len);
            (len > 0 && want.iter().all(|w| doc.has_class(c, w)), (want.len() + len / 16) as u64)
        })?;
        d.doc.borrow().class_walked(steps);
        Ok(ids)
    })?;
    wrap_coll_s(d, s, &ids)
}
