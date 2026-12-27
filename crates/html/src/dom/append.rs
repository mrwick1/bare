//! A text node that grows by appends (`appendData`, a stream of tokens into one node). The text buffer holds the text of a node as one span.
//! A new span for each append would copy the whole text each time, and leave the old copies in the buffer. So:
//!
//! - A node whose text ends at the end of the buffer grows in place: the new bytes go after it.
//! - Another node moves once to the end of the buffer, with as much room after it as its text (`NUL` bytes, which count as dead). Later appends
//!   fill the room. When it is full, the node moves again with twice the room. So the copies cost the sum of a geometric series, also when
//!   several nodes grow in turns, and the room and the old copies are less than four times the live text. A text under `NO_ROOM` bytes
//!   moves with no room: the copy is cheaper than the room.
//! - `Grow` keeps the UTF-16 length of the node, so an offset does not scan the text. It describes one span only (`start`, `len`): a span
//!   that a `set_text` or an edit replaced does not match, and the entry is made again. `rebuild_lists` clears the table.
//!
//! The bytes of a span never change after the span was made, except for the room after it, which only its node uses. So an old span (the
//! `old` of a `Change::Text`) still reads its old text after an append.

use super::*;

/// Texts shorter than this move with no room.
const NO_ROOM: usize = 64;

/// What is known of one growing text node: the span it describes, the UTF-16 length of that span, and the end of its room in the buffer.
#[derive(Clone, Copy)]
pub(super) struct Grow {
    start: u32,
    len: u32,
    units: u32,
    cap_end: u32,
}

impl Document {
    /// The span of the text of a Text node or a Comment.
    fn grow_span(&self, node: NodeId) -> Option<Span> {
        match self.nodes[node.index()].data {
            NodeData::Text(s) | NodeData::Comment(s) => Some(s),
            _ => None,
        }
    }

    /// The length of the text of a Text node or a Comment in UTF-16 units (0 for another node). The first call scans the text, and the next
    /// calls read the table until the text is replaced.
    pub fn text_units(&mut self, node: NodeId) -> u32 {
        let Some(sp) = self.grow_span(node) else { return 0 };
        let key = node.index() as u32;
        if let Some(g) = self.grow.get(&key)
            && g.start == sp.start
            && g.len == sp.len
        {
            return g.units;
        }
        let units = self.text(sp).encode_utf16().count().min(u32::MAX as usize) as u32;
        self.grow.insert(key, Grow { start: sp.start, len: sp.len, units, cap_end: sp.end() as u32 });
        units
    }

    /// `appendData`: add `data` (`data_units` UTF-16 units) to the text of a Text node or a Comment. The same as `set_text` of the joined
    /// text (the revision, the change and the old span), but it copies no more than the new bytes. The caller checks its text cap first.
    pub fn append_text_data(&mut self, node: NodeId, data: &str, data_units: u32) {
        let Some(sp) = self.grow_span(node) else { return };
        let units = self.text_units(node);
        self.text_revision += 1;
        if self.watcher.is_some() {
            self.notify(Change::Text { node, old: sp });
        }
        let key = node.index() as u32;
        let (end, n) = (sp.end(), data.len());
        if n == 0 {
            return;
        }
        let cap = self.grow[&key].cap_end as usize;
        let (new_span, cap_end) = if end + n <= cap {
            // SAFETY: the bytes `end..cap` are `NUL` room that only this node uses, and the text ends at a character boundary, so the buffer
            // stays UTF-8 when `data` (UTF-8) replaces the first `n` of them.
            unsafe { self.text.as_bytes_mut()[end..end + n].copy_from_slice(data.as_bytes()) };
            self.dead_text -= n;
            (Span { start: sp.start, len: sp.len + to_u32(n) }, cap)
        } else if end == self.text.len() {
            self.text.push_str(data);
            let span = Span { start: sp.start, len: sp.len + to_u32(n) };
            (span, span.end())
        } else {
            let start = self.text.len();
            let total = sp.len as usize + n;
            let room = if total >= NO_ROOM && start + 2 * total <= u32::MAX as usize { total } else { 0 };
            self.text.reserve(total + room);
            self.text.extend_from_within(sp.start as usize..end);
            self.text.push_str(data);
            // SAFETY: `NUL` is one byte of UTF-8.
            unsafe { self.text.as_mut_vec().resize(start + total + room, 0) };
            self.dead_text += sp.len as usize + room;
            (Span { start: to_u32(start), len: to_u32(total) }, start + total + room)
        };
        match &mut self.nodes[node.index()].data {
            NodeData::Text(s) | NodeData::Comment(s) => *s = new_span,
            _ => unreachable!(),
        }
        self.grow.insert(key, Grow { start: new_span.start, len: new_span.len, units: units.saturating_add(data_units), cap_end: to_u32(cap_end) });
    }
}

#[cfg(test)]
#[path = "append_tests.rs"]
mod tests;
