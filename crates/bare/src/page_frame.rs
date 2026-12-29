//! Frames for a driver: the child page of an iframe is read and acted on through a `Page` that wraps it for the length of one call.
//!
//! `in_frame` lends the running `Browser` of the child (`Kids::lend`) to a new `Page`, runs the driver's closure on it, and gives the
//! `Browser` back. So every call of `Page` (`inspect`, `click`, `fill_text`, `query_all`) works on the child, with its own layout and
//! its own viewport (the border box of the iframe), and the driver needs no second set of calls. Between two
//! calls the page keeps the frame of the child (`View`: styles and layout), and the next wrapper updates it for what changed. A ref of the child is tied to
//! the number of its document (`Kids::gen`), not to the wrapper.
//! The wrapper does not run the child's tasks: the tasks of a child run in the turns of the parent (`Browser::kids_turn`), so a driver
//! ticks the top page. A frame is named `f1` for the first child page of a page (the slot number plus one, so the number 0 is free for the top page), and the path of a child of that child is `f1>f2`.

use crate::browser_any::AnyBrowser;
use crate::page::{Page, Source};
use bare_html::dom::NodeId;

/// The frame of a child page between two calls of `in_frame`.
pub(crate) struct View {
    id: u32,
    /// The number of the document in the child page.
    doc: u64,
    /// `None`: a driver looked at the child pages of the child only.
    frame: Option<crate::browser_ui::Frame>,
    key: (usize, [u64; 8]),
    /// The views of the child pages of the child.
    views: Vec<View>,
}

/// The most child pages of one page that keep a frame: a frame is as big as the layout of its page.
const VIEWS: usize = 4;

impl Page {
    /// The frame of an iframe element of this document: its slot number, its state (`loading`, `loaded`, `failed`) and its path. `None`:
    /// the iframe has no child page.
    pub fn frame_of(&mut self, n: NodeId) -> Option<(u32, &'static str, String)> {
        let at = &self.kid.1;
        let (id, state) = self.source.browser()?.dom.kids.frame_state(n)?;
        Some((id, state, if at.is_empty() { format!("f{}", id + 1) } else { format!("{at}>f{}", id + 1) }))
    }

    /// The iframe element of the child page `id`, as a handle of this document. `None`: no such frame.
    pub fn frame_handle(&mut self, id: u32) -> Option<crate::control::Handle> {
        let node = self.source.browser()?.dom.kids.node_of(id)?;
        Some(crate::control::Handle { doc: self.doc_id(), node })
    }

    /// The frame path of this page: `""` for the top page.
    pub fn frame_path(&self) -> &str {
        &self.kid.1
    }

    /// Run `f` on a page that wraps the child page `id` of this page. `None`: no page runs there (it loads, it failed, or it left).
    pub fn in_frame<R>(&mut self, id: u32, f: impl FnOnce(&mut Page) -> R) -> Option<R> {
        let (b, doc_no) = self.source.browser()?.dom.kids.lend(id)?;
        let (w, h) = b.dom.plat.s.borrow().viewport;
        let path = if self.kid.1.is_empty() { format!("f{}", id + 1) } else { format!("{}>f{}", self.kid.1, id + 1) };
        let mut inner = Page::new(Source::Browser(Box::new(AnyBrowser::New(*b))), (w as u32, h as u32));
        inner.kid = (doc_no as usize, path);
        inner.quiet = true;
        if let Some(i) = self.views.iter().position(|v| v.id == id) {
            let v = self.views.remove(i);
            if v.doc == doc_no {
                // The tasks of the child ran since: its next frame looks at the key.
                (inner.frame, inner.key, inner.views, inner.stale) = (v.frame, v.key, v.views, true);
            }
        }
        let r = f(&mut inner);
        let (frame, views) = (inner.frame.take(), std::mem::take(&mut inner.views));
        if frame.is_some() || !views.is_empty() {
            if self.views.len() == VIEWS {
                self.views.remove(0);
            }
            self.views.push(View { id, doc: doc_no, frame, key: inner.key, views });
        }
        if let Source::Browser(b) = inner.source
            && let AnyBrowser::New(b) = *b
            && let Some(parent) = self.source.browser()
        {
            parent.dom.kids.repay(id, Box::new(b));
        }
        Some(r)
    }
}
