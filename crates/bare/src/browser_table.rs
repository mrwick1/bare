//! The members of `HTMLTableElement`, `HTMLTableSectionElement`, `HTMLTableRowElement` and `HTMLTableCellElement` (HTML Standard "Tables").
//! Cause: pages read `table.rows` and `tr.cells`; they were `undefined`.
//!
//! - `table.rows`: the `tr` children of each `thead` child, then the `tr` children of the table and of each `tbody` child in tree order, then
//!   the `tr` children of each `tfoot` child. `table.tBodies`: the `tbody` children. `section.rows`: the `tr` children. `tr.cells`: the `td`
//!   and `th` children. Each is one live `HTMLCollection` (`browser_nodelist::of`).
//! - `tHead`, `tFoot`, `caption`: the first such child, else `null`. They have no setters (deviation).
//! - `insertRow`, `deleteRow`, `insertCell`, `deleteCell`, `createTHead`, `createTFoot`, `createTBody`, `createCaption`, `deleteTHead`,
//!   `deleteTFoot`, `deleteCaption` follow the standard steps. An index out of range is an `IndexSizeError`. The message text is bare's own.
//! - `rowIndex`, `sectionRowIndex`, `cellIndex`: the index in the collection of the parent, else -1.
//! - Cells reflect `colSpan` (clamped to 1..1000, default 1), `rowSpan` (0..65534, default 1), `headers`, `abbr` and `scope` (the four words,
//!   else `""`).

use crate::eng::Eng;
use crate::browser::*;
use crate::browser_scoped::*;
use bare_js_api::{Args, Local, Type};
use crate::browser_reflect::{reflect, this_of};
use bare_html::dom::{Document, NodeData, NodeId};
use std::cell::Cell;

/// The kinds of `Src::Of` lists of this module. `FORM` is `form.elements` (`browser_form.rs`).
const ROWS: u8 = 0;
const BODIES: u8 = 1;
const SECTION_ROWS: u8 = 2;
const CELLS: u8 = 3;
pub(crate) const FORM: u8 = 4;

const SECTIONS: &[&str] = &["thead", "tbody", "tfoot"];

/// The HTML children of `n` whose tag is one of `tags`.
fn kids(doc: &Document, n: NodeId, tags: &[&str]) -> Vec<NodeId> {
    doc.children(n).filter(|&c| tags.iter().any(|t| doc.is_html(c, t))).collect()
}

fn table_rows(doc: &Document, t: NodeId) -> Vec<NodeId> {
    let mut out = Vec::new();
    for c in kids(doc, t, &["thead"]) {
        out.extend(kids(doc, c, &["tr"]));
    }
    for c in doc.children(t) {
        if doc.is_html(c, "tr") {
            out.push(c);
        } else if doc.is_html(c, "tbody") {
            out.extend(kids(doc, c, &["tr"]));
        }
    }
    for c in kids(doc, t, &["tfoot"]) {
        out.extend(kids(doc, c, &["tr"]));
    }
    out
}

/// The children of `n` from the first (`last` false) or from the last. `scanned` counts what the caller looks at, for `charge`.
fn kids_dir<'a>(doc: &'a Document, n: NodeId, last: bool, scanned: &'a Cell<u64>) -> impl Iterator<Item = NodeId> + 'a {
    let mut c = if last { doc.last_child(n) } else { doc.children(n).next() };
    std::iter::from_fn(move || {
        let r = c?;
        c = if last { doc.prev_sibling(r) } else { doc.next_sibling(r) };
        scanned.set(scanned.get() + 1);
        Some(r)
    })
}

/// The first (`last` false) or the last member of the list `kind` of `n`, found without the list. An edit at one end does not need more.
/// A table puts the rows of `thead` first and those of `tfoot` last, wherever the sections are, so the end that is asked for comes
/// from the group that is first (or last) in that order, if it has a row.
fn edge(doc: &Document, n: NodeId, kind: u8, last: bool, scanned: &Cell<u64>) -> Option<NodeId> {
    let row_in = |sec| kids_dir(doc, sec, last, scanned).find(|&c| doc.is_html(c, "tr"));
    let head = || kids_dir(doc, n, last, scanned).filter(|&c| doc.is_html(c, "thead")).find_map(row_in);
    let foot = || kids_dir(doc, n, last, scanned).filter(|&c| doc.is_html(c, "tfoot")).find_map(row_in);
    let body = || kids_dir(doc, n, last, scanned).find_map(|c| if doc.is_html(c, "tr") { Some(c) } else if doc.is_html(c, "tbody") { row_in(c) } else { None });
    match kind {
        ROWS if last => foot().or_else(body).or_else(head),
        ROWS => head().or_else(body).or_else(foot),
        SECTION_ROWS => row_in(n),
        _ => kids_dir(doc, n, last, scanned).find(|&c| doc.is_html(c, "td") || doc.is_html(c, "th")),
    }
}

/// The members of the list `kind` of `n` (`browser_nodelist.rs` calls it to rebuild a stale list).
pub(crate) fn ids<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, n: NodeId, kind: u8) -> Res<'s, Vec<NodeId>> {
    if kind == FORM {
        return old::<E, _>(s, |it| d.form_elements(it, n));
    }
    let doc = d.doc.borrow();
    // A table walks its children and the children of its sections; charge both.
    s.charge(1 + doc.children(n).count() as u64)?;
    Ok(match kind {
        ROWS => {
            s.charge(kids(&doc, n, SECTIONS).iter().map(|&st| doc.children(st).count() as u64).sum())?;
            table_rows(&doc, n)
        }
        BODIES => kids(&doc, n, &["tbody"]),
        SECTION_ROWS => kids(&doc, n, &["tr"]),
        _ => kids(&doc, n, &["td", "th"]),
    })
}

/// The `long index` argument (default -1).
fn index<'s, E: Eng>(s: &mut Sc<'s, E>, a: Args<'s>) -> Res<'s, i32> {
    let v = arg_s::<E>(s, a, 0);
    match s.type_of(v) {
        Type::Undefined => Ok(-1),
        _ => Ok(crate::js_num::to_int32(s.to_number(v)?)),
    }
}

fn range<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, what: &str, on: &str, i: i32, len: usize, close: char) -> bare_js_api::Error<'s> {
    d.dom_err_s(s, "IndexSizeError", &format!("Failed to execute '{what}' on '{on}': The index provided ({i}) is outside the range [-1, {len}{close}."))
}

/// A new HTML element `name`, inserted into `parent` before `before`.
fn add<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, parent: NodeId, name: &str, before: Option<NodeId>) -> Res<'s, NodeId> {
    let n = {
        let mut doc = d.doc.borrow_mut();
        doc.create_element(name)
    };
    d.insert_checked_s(s, parent, n, before, crate::browser_dom::NO_OP)?;
    Ok(n)
}

/// `insertRow` of a section and `insertCell`: a new `name` at `index` among the members `kind` of `parent`. Index -1 and 0 need no list.
#[allow(clippy::too_many_arguments)]
fn insert_at<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, parent: NodeId, kind: u8, a: Args<'s>, name: &str, what: &str, on: &str) -> Res<'s, Local<'s>> {
    let i = index::<E>(s, a)?;
    if i == -1 || i == 0 {
        let scanned = Cell::new(0);
        let before = if i == 0 { edge(&d.doc.borrow(), parent, kind, false, &scanned) } else { None };
        s.charge(1 + scanned.get())?;
        let n = add(d, s, parent, name, before)?;
        return d.wrap_s(s, n);
    }
    let list = ids(d, s, parent, kind)?;
    if i < -1 || i > list.len() as i32 {
        return Err(range(d, s, what, on, i, list.len(), ']'));
    }
    let before = list.get(i as usize).copied();
    let n = add(d, s, parent, name, before)?;
    d.wrap_s(s, n)
}

/// `deleteRow` and `deleteCell`: remove member `index` of the list `kind` of `n` (-1: the last one, if any). Index -1 and 0 need no list.
fn delete_at<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, n: NodeId, kind: u8, a: Args<'s>, what: &str, on: &str) -> Res<'s, Local<'s>> {
    let i = index::<E>(s, a)?;
    let victim = if i == -1 || i == 0 {
        let scanned = Cell::new(0);
        let v = edge(&d.doc.borrow(), n, kind, i == -1, &scanned);
        s.charge(1 + scanned.get())?;
        if v.is_none() && i == 0 {
            return Err(range(d, s, what, on, i, 0, ')'));
        }
        v
    } else {
        let list = ids(d, s, n, kind)?;
        if i < 0 || i >= list.len() as i32 {
            return Err(range(d, s, what, on, i, list.len(), ')'));
        }
        Some(list[i as usize])
    };
    if let Some(v) = victim {
        d.doc.borrow_mut().detach(v);
    }
    Ok(s.undefined())
}

// ------------------------------------------------------------------------------------------ table

fn table<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>) -> Res<'s, NodeId> {
    this_of(d, s, this, &["table"])
}

fn first<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, tag: &str) -> Res<'s, Local<'s>> {
    let t = table(d, s, this)?;
    let c = kids(&d.doc.borrow(), t, &[tag]).first().copied();
    d.wrap_opt_s(s, c)
}

/// A new `tr` at the end of the last `tbody` of the table `t`; a new `tbody` first if there is none. For a table with no row.
fn row_in_body<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, t: NodeId) -> Res<'s, NodeId> {
    let body = {
        let doc = d.doc.borrow();
        kids_dir(&doc, t, true, &Cell::new(0)).find(|&c| doc.is_html(c, "tbody"))
    };
    let body = match body {
        Some(b) => b,
        None => add(d, s, t, "tbody", None)?,
    };
    add(d, s, body, "tr", None)
}

fn insert_row<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let t = table(d, s, this)?;
    let i = index::<E>(s, a)?;
    // Index -1 and 0 need the last or the first row only, and not the list.
    if i == -1 || i == 0 {
        let scanned = Cell::new(0);
        let at = edge(&d.doc.borrow(), t, ROWS, i == -1, &scanned);
        s.charge(1 + scanned.get())?;
        let n = match at {
            Some(row) => {
                let p = d.doc.borrow().parent(row).expect("a row has a parent");
                add(d, s, p, "tr", if i == 0 { Some(row) } else { None })?
            }
            None => row_in_body(d, s, t)?,
        };
        return d.wrap_s(s, n);
    }
    let rows = ids(d, s, t, ROWS)?;
    if i < -1 || i > rows.len() as i32 {
        return Err(range(d, s, "insertRow", "HTMLTableElement", i, rows.len(), ']'));
    }
    let n = match rows.last() {
        None => row_in_body(d, s, t)?,
        Some(&last) if i == rows.len() as i32 => {
            let p = d.doc.borrow().parent(last).expect("a row has a parent");
            add(d, s, p, "tr", None)?
        }
        Some(_) => {
            let at = rows[i as usize];
            let p = d.doc.borrow().parent(at).expect("a row has a parent");
            add(d, s, p, "tr", Some(at))?
        }
    };
    d.wrap_s(s, n)
}

fn delete_row<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let t = table(d, s, this)?;
    delete_at(d, s, t, ROWS, a, "deleteRow", "HTMLTableElement")
}

/// `createTHead` (`FOOT` false) or `createTFoot`: the first such child, else a new one.
fn create_section<'s, const FOOT: bool, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let t = table(d, s, this)?;
    let tag = if FOOT { "tfoot" } else { "thead" };
    let (found, before) = {
        let doc = d.doc.borrow();
        let found = kids(&doc, t, &[tag]).first().copied();
        // A new `thead` goes before the first child element that is not a `caption` or a `colgroup`.
        let before = doc.children(t).find(|&c| matches!(doc.data(c), NodeData::Element { .. }) && !doc.is_html(c, "caption") && !doc.is_html(c, "colgroup"));
        (found, before)
    };
    let n = match found {
        Some(n) => n,
        None => add(d, s, t, tag, if FOOT { None } else { before })?,
    };
    d.wrap_s(s, n)
}

fn create_tbody<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let t = table(d, s, this)?;
    let before = {
        let doc = d.doc.borrow();
        kids(&doc, t, &["tbody"]).last().and_then(|&b| doc.next_sibling(b))
    };
    let n = add(d, s, t, "tbody", before)?;
    d.wrap_s(s, n)
}

fn create_caption<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let t = table(d, s, this)?;
    let (found, head) = {
        let doc = d.doc.borrow();
        (kids(&doc, t, &["caption"]).first().copied(), doc.children(t).next())
    };
    let n = match found {
        Some(n) => n,
        None => add(d, s, t, "caption", head)?,
    };
    d.wrap_s(s, n)
}

/// `deleteTHead`, `deleteTFoot`, `deleteCaption`: remove the first child `tag`.
fn delete_first<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, tag: &str) -> Res<'s, Local<'s>> {
    let t = table(d, s, this)?;
    let c = kids(&d.doc.borrow(), t, &[tag]).first().copied();
    if let Some(c) = c {
        d.doc.borrow_mut().detach(c);
    }
    Ok(s.undefined())
}

// ------------------------------------------------------------------------------------------ section, row, cell

fn section_insert_row<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let st = this_of(d, s, this, SECTIONS)?;
    insert_at(d, s, st, SECTION_ROWS, a, "tr", "insertRow", "HTMLTableSectionElement")
}

fn section_delete_row<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let st = this_of(d, s, this, SECTIONS)?;
    delete_at(d, s, st, SECTION_ROWS, a, "deleteRow", "HTMLTableSectionElement")
}

fn insert_cell<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let r = this_of(d, s, this, &["tr"])?;
    insert_at(d, s, r, CELLS, a, "td", "insertCell", "HTMLTableRowElement")
}

fn delete_cell<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let r = this_of(d, s, this, &["tr"])?;
    delete_at(d, s, r, CELLS, a, "deleteCell", "HTMLTableRowElement")
}

fn position(list: &[NodeId], n: NodeId) -> f64 {
    list.iter().position(|&x| x == n).map_or(-1.0, |i| i as f64)
}

/// `rowIndex` (`SECTION` false: in the rows of the table) or `sectionRowIndex` (in the rows of the parent).
fn row_index<'s, const SECTION: bool, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let r = this_of(d, s, this, &["tr"])?;
    let (p, gp) = {
        let doc = d.doc.borrow();
        let p = doc.parent(r);
        (p, p.and_then(|p| doc.parent(p)))
    };
    let Some(p) = p else { return Ok(s.number(-1.0)) };
    let (is_table, is_section, gp_table) = {
        let doc = d.doc.borrow();
        (doc.is_html(p, "table"), SECTIONS.iter().any(|t| doc.is_html(p, t)), gp.is_some_and(|g| doc.is_html(g, "table")))
    };
    let list = if is_table {
        ids(d, s, p, ROWS)?
    } else if is_section && SECTION {
        ids(d, s, p, SECTION_ROWS)?
    } else if is_section && gp_table {
        ids(d, s, gp.expect("checked"), ROWS)?
    } else {
        Vec::new()
    };
    Ok(s.number(position(&list, r)))
}

fn cell_index<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let c = this_of(d, s, this, &["td", "th"])?;
    let p = d.doc.borrow().parent(c).filter(|&p| d.doc.borrow().is_html(p, "tr"));
    let Some(p) = p else { return Ok(s.number(-1.0)) };
    let cells = ids(d, s, p, CELLS)?;
    Ok(s.number(position(&cells, c)))
}

// ------------------------------------------------------------------------------------------ install

/// Which prototype `members` fills.
pub(crate) enum Proto {
    Table,
    Section,
    Row,
    Cell,
}

pub(crate) fn members<E: Eng>(d: &Dom<E>, it: &mut E::Vm, o: E::Obj, which: Proto) -> R<E, ()> {
    match which {
        Proto::Table => {
            d.def_get_s(it, o, "rows", |d, s, t, _| { let n = table(d, s, t)?; old_v::<E>(s, |it| crate::browser_nodelist::of(d, it, n, ROWS)) }, None)?;
            d.def_get_s(it, o, "tBodies", |d, s, t, _| { let n = table(d, s, t)?; old_v::<E>(s, |it| crate::browser_nodelist::of(d, it, n, BODIES)) }, None)?;
            d.def_get_s(it, o, "tHead", |d, s, t, _| first(d, s, t, "thead"), None)?;
            d.def_get_s(it, o, "tFoot", |d, s, t, _| first(d, s, t, "tfoot"), None)?;
            d.def_get_s(it, o, "caption", |d, s, t, _| first(d, s, t, "caption"), None)?;
            d.def_method_s(it, o, "insertRow", 0, insert_row)?;
            d.def_method_s(it, o, "deleteRow", 1, delete_row)?;
            d.def_method_s(it, o, "createTHead", 0, create_section::<false, _>)?;
            d.def_method_s(it, o, "createTFoot", 0, create_section::<true, _>)?;
            d.def_method_s(it, o, "createTBody", 0, create_tbody)?;
            d.def_method_s(it, o, "createCaption", 0, create_caption)?;
            d.def_method_s(it, o, "deleteTHead", 0, |d, s, t, _| delete_first(d, s, t, "thead"))?;
            d.def_method_s(it, o, "deleteTFoot", 0, |d, s, t, _| delete_first(d, s, t, "tfoot"))?;
            d.def_method_s(it, o, "deleteCaption", 0, |d, s, t, _| delete_first(d, s, t, "caption"))?;
        }
        Proto::Section => {
            d.def_get_s(it, o, "rows", |d, s, t, _| { let n = this_of(d, s, t, SECTIONS)?; old_v::<E>(s, |it| crate::browser_nodelist::of(d, it, n, SECTION_ROWS)) }, None)?;
            d.def_method_s(it, o, "insertRow", 0, section_insert_row)?;
            d.def_method_s(it, o, "deleteRow", 1, section_delete_row)?;
        }
        Proto::Row => {
            d.def_get_s(it, o, "cells", |d, s, t, _| { let n = this_of(d, s, t, &["tr"])?; old_v::<E>(s, |it| crate::browser_nodelist::of(d, it, n, CELLS)) }, None)?;
            d.def_get_s(it, o, "rowIndex", row_index::<false, _>, None)?;
            d.def_get_s(it, o, "sectionRowIndex", row_index::<true, _>, None)?;
            d.def_method_s(it, o, "insertCell", 0, insert_cell)?;
            d.def_method_s(it, o, "deleteCell", 1, delete_cell)?;
        }
        Proto::Cell => {
            d.def_get_s(it, o, "cellIndex", cell_index, None)?;
            reflect!(d, it, o, &["td", "th"], {
                "colSpan" => "colspan": Clamp(1, 1, 1000),
                "rowSpan" => "rowspan": Clamp(1, 0, 65534),
                "headers" => "headers": Str,
                "abbr" => "abbr": Str,
                "scope" => "scope": Enum(&["row", "col", "rowgroup", "colgroup"], ""),
            });
        }
    }
    Ok(())
}
