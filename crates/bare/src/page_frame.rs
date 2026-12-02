//! Frames for a driver: the child page of an iframe is read and acted on through a `Page` that wraps it for the length of one call.
//!
//! `in_frame` lends the running `Browser` of the child (`Kids::lend`) to a new `Page`, runs the driver's closure on it, and gives the
//! `Browser` back. So every call of `Page` (`inspect`, `click`, `fill_text`, `query_all`) works on the child, with its own layout and
//! its own viewport (the border box of the iframe), and the driver needs no second set of calls. The wrapper keeps nothing between two
//! calls: the layout is made again, and a ref of the child is tied to the number of its document (`Kids::gen`), not to the wrapper.
//! The wrapper does not run the child's tasks: the tasks of a child run in the turns of the parent (`Browser::kids_turn`), so a driver
//! ticks the top page. A frame is named `f1` for the first child page of a page (the slot number plus one, so the number 0 is free for the top page), and the path of a child of that child is `f1>f2`.

use crate::browser_any::AnyBrowser;
use crate::page::{Page, Source};
use bare_html::dom::NodeId;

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
        let r = f(&mut inner);
        if let Source::Browser(b) = inner.source
            && let AnyBrowser::New(b) = *b
            && let Some(parent) = self.source.browser()
        {
            parent.dom.kids.repay(id, Box::new(b));
        }
        Some(r)
    }
}
