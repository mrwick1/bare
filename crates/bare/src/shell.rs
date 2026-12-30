//! The shell of the window: a list of pages in one window, driven by keys, with no browser chrome (no address bar, no tab strip, no
//! toolbar). The model is vimb: modes, a `:` command line, link hints and find.
//!
//! # Keys (NORMAL mode; the page does not see them)
//!
//! | Key | Action |
//! |---|---|
//! | `j` `k` | scroll down and up by 60 px |
//! | `d` `u` | scroll half a window down and up |
//! | `gg` `G` | top, bottom |
//! | `H` `L` | back, forward in the history |
//! | `r` | reload |
//! | `o` `O` | command line with `open `, and with `open <current URL>` |
//! | `t` | command line with `tabopen ` |
//! | `gt` `gT` | next page, previous page |
//! | `x` | close the page (the last one closes the window) |
//! | `y` `p` | copy the URL; open the URL on the clipboard |
//! | `f` `F` | hints: click the element; open the link in a new page |
//! | `i` | focus the first text field (INSERT) |
//! | `/` `n` `N` | find; next match; previous match |
//! | `:` | command line |
//!
//! In NORMAL and INSERT, the keys of other browsers act too: Ctrl+L (address bar), Ctrl+T (new page and address bar), Ctrl+W (close),
//! Ctrl+Tab and Ctrl+PageDown (next page), Ctrl+PageUp (previous page), Ctrl+R and F5 (reload).
//!
//! Any other key, and any other key with Ctrl, Alt or Meta, goes to the page (Alt+Left still goes back).
//!
//! INSERT starts by itself when an editable element has the focus, and ends when the focus leaves. Every key goes to the page there.
//! Escape goes to the page, then takes the focus off the element and returns to NORMAL.
//!
//! COMMAND line: type; Backspace, Delete, Left, Right, Home, End; Ctrl+U clears; Ctrl+W deletes a word; Ctrl+V pastes; Up and Down walk
//! the commands of this run; Tab completes a command name; Enter runs; Escape cancels. Commands: `open|o URL`, `tabopen|t URL`,
//! `buffers|ls`, `buffer|b N`, `bdelete|bd [N]`, `reload|r`, `back`, `forward`, `quit|q`. Pages are numbered from 1, as in the title.
//! URL rule: a scheme stays; `localhost` and an IP address get `http://`; text with a dot and no space gets `https://`; the rest is a
//! search (`shell_keys::SEARCH`).
//!
//! HINT: type the letters of a label (home row); a complete label acts. Escape cancels. FIND: type the text, Enter; `[k/n]` shows
//! for 3 seconds, the match is selected and boxed until Escape.
//!
//! # Pages
//!
//! `Shell` is the `bare_window::App` of `bare --window URL`. It owns the pages and shows the current one. The window size goes to every
//! page, the input and the frame go to the current page, and the tick goes to every page: a page in the background keeps its timers,
//! its fetches and its WebSockets alive.
//!
//! A page opened by the shell (`open`) shares the `localStorage`, the cookies, the `indexedDB` stores and the permissions of the first
//! page, and has its own `sessionStorage` (`WebStorage::new_session`): a new tab of one browser. It shares the network client too.
//! One `Saver` writes the profile for all the pages. The shell owns it, so closing a page never stops the saves, and the drop of the
//! shell writes the last changes.
//!
//! `window.open(url)` and a link with `target=_blank` open a page and switch to it. The shell does it with the `agent` policy: the
//! policy records `Event::Tab`, and the shell reads the events after each input event and tick. The policy answers the dialogs as a
//! window with no policy does (`alert` does nothing, `confirm` gives false, `prompt` gives null); the shell drops the dialog events.
//!
//! The title of the window is `[i/n] <document.title or URL> — bare`. It changes when the page, its title or the count changes.
//!
//! The keys, the status line and the hints are in `shell_keys.rs` (the logic), `shell_page.rs` (what the keys do to a page) and
//! `shell_draw.rs` (the overlay).
//!
//! Gaps: `window.open` still gives `null` (the page gets no window object, so it cannot script the new page). A page has no
//! `window.opener`. There is no config file, no bookmark, no history file, no download list and no tab strip.

use crate::browser_navigation::WebStorage;
use crate::page::Page;
use bare_net::http::Client;
use crate::shell_chrome;
use crate::shell_draw::{self, Label, Overlay};
use crate::shell_keys::{self, Act, Cmd, Key, Keys, Mode};
use crate::shell_page::{self, Cand, Found, Move};
use bare_window::{App, Control, Event};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long a message stays in the status line.
const MESSAGE: Duration = Duration::from_secs(3);

/// What the next answer of the clipboard is for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Paste {
    Open,
    Line,
}

/// The text that `/` searched, and the match that is boxed now.
struct Search {
    needle: String,
    cur: usize,
    mark: Option<Found>,
    /// The document that the match belongs to (`Page::doc_key`).
    doc: usize,
}

/// One page of the list, with the URL that it was asked to load (the page has no document yet while it loads).
struct Slot {
    /// `None`: a restored tab that has not been shown yet. The current slot always has its page.
    page: Option<Page>,
    asked: String,
    /// The name of its tab: the title, or the URL. `names` sets it again when the document key moved from `named`.
    name: String,
    named: (usize, u64, u64),
}

impl Slot {
    fn new(page: Option<Page>, url: &str, name: &str) -> Slot {
        Slot { page, asked: url.to_string(), name: name.to_string(), named: (usize::MAX, 0, 0) }
    }

    fn url(&mut self) -> String {
        self.page.as_mut().and_then(|p| p.url()).unwrap_or_else(|| self.asked.clone())
    }
}

/// The writes of the tabs: the key of what is on disk, and when the last write was.
#[derive(Default)]
struct Session {
    saved: u64,
    last: Option<Instant>,
    /// The revision of the HSTS hosts that is in the profile.
    hsts: u64,
}

pub struct Shell {
    pages: Vec<Slot>,
    cur: usize,
    net: Client,
    root: WebStorage,
    saver: Option<crate::profile::Saver>,
    /// The window buffer in device pixels, and the device pixels for each CSS pixel.
    size: (u32, u32),
    scale: f32,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
    /// The title that the window shows, and what it was made from (the page, the count, the document key).
    shown: String,
    made: (usize, usize, (usize, u64, u64)),
    keys: Keys,
    /// The message of the status line, and when it goes.
    message: Option<(String, Instant)>,
    /// The elements that have a label in HINT mode.
    cands: Vec<Cand>,
    search: Option<Search>,
    /// Is the list of pages (`:buffers`) shown?
    listing: bool,
    want: Option<Paste>,
    painter: bare_paint::Painter,
    /// The profile that keeps the tabs (`session.bin`), and what was written there.
    profile: Option<crate::profile::Profile>,
    session: Session,
    /// The visits of all tabs (`visit_log.rs`).
    history: crate::visit_log::History,
    /// The suggestions of the address bar: the text they are for, the URL and the title of each, and the pick.
    suggest: (String, Vec<(String, String)>, Option<usize>),
    /// The file dialog (`bare_os::portal`), and the answer that the window waits for: the tab, the document and the input.
    picker: Picker,
    /// The bookmarks (`bookmarks.bin`): URL and title, in the order they were added.
    bookmarks: Vec<(String, String)>,
    /// Is the chrome band shown, and the load state that it shows?
    chrome: bool,
    load: shell_chrome::Load,
    /// What the shell asked of the window (a `Control` cannot be read outside its crate): for the tests.
    #[cfg(test)]
    pub(crate) sent: Vec<String>,
}

impl Shell {
    /// A shell over its first page. The shell takes the saver of the page, and opens the next pages in `net`.
    pub fn new(mut first: Page, url: &str, net: Client, size: (u32, u32)) -> Shell {
        first.show_load_errors();
        let saver = first.saver.take();
        let root = first.storage().unwrap_or_default();
        // The pages ask for tabs, and answer the dialogs as with no policy.
        crate::agent::set_policy(false, None);
        let profile = saver.as_ref().map(|s| s.profile().clone());
        let history = profile.as_ref().map_or_else(crate::visit_log::History::in_memory, crate::visit_log::History::open);
        let bookmarks = profile.as_ref().map(crate::profile::Profile::load_bookmarks).unwrap_or_default();
        let mut s = Shell { pages: vec![Slot::new(Some(first), url, url)], cur: 0, net, root, saver, profile, session: Session::default(), history, suggest: Default::default(), picker: Picker { open: bare_os::portal::open_files, wait: None }, bookmarks, size, scale: 1.0, wake: None, shown: String::new(), made: (usize::MAX, 0, (0, 0, 0)), keys: Keys::new(), message: None, cands: Vec::new(), search: None, listing: false, want: None, painter: bare_paint::Painter::new(), chrome: false, load: shell_chrome::Load::Done, #[cfg(test)] sent: Vec::new() };
        if let Some(p) = s.profile.clone() {
            s.load_hsts(&p);
        }
        s
    }

    /// Every page calls `wake` when a job ends, so the window loop sleeps until then (`Page::wake_on_done`).
    pub fn wake_on_done(&mut self, wake: impl Fn() + Send + Sync + 'static) {
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(wake);
        for p in self.pages.iter_mut().filter_map(|s| s.page.as_mut()) {
            Shell::hook(p, &wake);
        }
        self.wake = Some(wake);
    }

    fn hook(page: &mut Page, wake: &Arc<dyn Fn() + Send + Sync>) {
        let wake = wake.clone();
        page.moving = true;
        page.wake_on_done(move || wake());
    }

    /// Show the chrome band above the page.
    pub fn set_chrome(&mut self, on: bool) {
        self.chrome = on;
        self.resize(self.size.0, self.size.1);
    }

    /// The rows of the band in buffer pixels.
    fn band(&self) -> u32 {
        if self.chrome { (shell_chrome::TOP as f32 * self.scale).round() as u32 } else { 0 }
    }

    /// The size of a page in buffer pixels: the window less the band.
    fn page_size(&self) -> (u32, u32) {
        (self.size.0, self.size.1.saturating_sub(self.band()).max(1))
    }

    /// What the loading bar shows now.
    #[cfg(test)]
    pub(crate) fn loading_bar(&self) -> shell_chrome::Load {
        self.load
    }

    /// The load state of the current page, for the loading bar.
    fn load_now(&mut self) -> shell_chrome::Load {
        let page = self.page();
        if page.loading() {
            return shell_chrome::Load::Doc;
        }
        match page.browser() {
            // As in other browsers, the bar ends at the load event: a fetch after it does not count.
            Some(b) if b.loaded() => shell_chrome::Load::Done,
            Some(_) => shell_chrome::Load::Rest,
            None => shell_chrome::Load::Doc,
        }
    }

    /// Draw the band into the first rows of `out`.
    fn draw_band(&mut self, out: &mut [u32]) {
        let tabs = self.tab_names();
        let url = self.pages[self.cur].url();
        let edit = (self.keys.bar && self.keys.mode == Mode::Command).then_some((self.keys.caret, self.keys.fresh));
        let url = if edit.is_some() { self.keys.line.clone() } else { url };
        let marked = self.is_bookmark();
        let bar = shell_chrome::Bar { tabs: &tabs, cur: self.cur, url: &url, marked, load: self.load, edit };
        let canvas = &mut bare_paint::canvas::Canvas::over(self.size.0, self.band(), out);
        shell_chrome::draw(&mut shell_draw::Out { canvas, scale: self.scale }, &mut self.painter.glyphs, &bar);
    }

    /// The index of the current page.
    pub fn current(&self) -> usize {
        self.cur
    }

    /// The current page.
    pub fn page(&mut self) -> &mut Page {
        self.pages[self.cur].page.as_mut().expect("the current tab has its page")
    }

    /// Page `i`.
    #[cfg(test)]
    pub(crate) fn page_at(&mut self, i: usize) -> &mut Page {
        self.pages[i].page.as_mut().expect("tab i has its page")
    }

    /// Has tab `i` its page (it is not a restored tab that waits)?
    #[cfg(test)]
    pub(crate) fn loaded(&self, i: usize) -> bool {
        self.pages[i].page.is_some()
    }

    /// Keep the tabs in `profile` (the shell takes the profile of the saver of its first page; a test gives one).
    #[cfg(test)]
    pub(crate) fn use_profile(&mut self, profile: crate::profile::Profile) {
        self.bookmarks = profile.load_bookmarks();
        self.load_hsts(&profile);
        self.profile = Some(profile);
    }

    /// Ask `open` for files in place of the file dialog of the desktop.
    #[cfg(test)]
    pub(crate) fn set_picker(&mut self, open: fn(&bare_os::portal::Pick) -> Result<Vec<std::path::PathBuf>, String>) {
        self.picker.open = open;
    }

    /// Show the file dialog for a file input that asked, on a thread: the dialog can stay open for minutes. One at a time.
    fn ask_files(&mut self, ask: crate::agent::FileAsk) {
        if self.picker.wait.is_some() {
            return;
        }
        let pick = bare_os::portal::Pick { title: if ask.multiple { "Open files" } else { "Open file" }.into(), multiple: ask.multiple, filters: filters(&ask.accept) };
        let (tx, rx) = std::sync::mpsc::channel();
        let (open, wake) = (self.picker.open, self.wake.clone());
        std::thread::spawn(move || {
            let _ = tx.send(open(&pick));
            if let Some(w) = wake {
                w();
            }
        });
        let doc = self.page().doc_id();
        self.picker.wait = Some((self.cur, doc, ask.node, rx));
    }

    /// Give the chosen files to the input that asked. True when the page may have changed.
    fn take_files(&mut self) -> bool {
        let Some((tab, doc, node, rx)) = &self.picker.wait else { return false };
        let (tab, doc, node) = (*tab, *doc, *node);
        let answer = match rx.try_recv() {
            Err(std::sync::mpsc::TryRecvError::Empty) => return false,
            Ok(a) => a,
            Err(_) => Ok(Vec::new()),
        };
        self.picker.wait = None;
        let paths: Vec<String> = match answer {
            Ok(p) => p.iter().map(|p| p.to_string_lossy().into_owned()).collect(),
            Err(e) => return (self.say(e), true).1,
        };
        let Some(page) = self.pages.get_mut(tab).and_then(|s| s.page.as_mut()) else { return false };
        if paths.is_empty() || page.doc_id() != doc {
            return false;
        }
        if let Err(e) = page.upload(crate::control::Handle { doc, node }, &paths) {
            self.say(format!("upload: {e:?}"));
        }
        true
    }

    /// Add the HSTS hosts of the profile to the client.
    fn load_hsts(&mut self, profile: &crate::profile::Profile) {
        let mut h = self.net.hsts();
        h.import(profile.load_hsts());
        self.session.hsts = h.rev();
    }

    /// Write the HSTS hosts when they changed.
    fn save_hsts(&mut self) {
        let Some(p) = &self.profile else { return };
        let (rev, list) = {
            let h = self.net.hsts();
            (h.rev(), (h.rev() != self.session.hsts).then(|| h.export(bare_net::hsts::now())))
        };
        let Some(list) = list else { return };
        if let Err(e) = p.save_hsts(&list) {
            eprintln!("bare: {e}");
        }
        self.session.hsts = rev;
    }

    /// The current page is a bookmark.
    pub(crate) fn is_bookmark(&mut self) -> bool {
        let url = self.pages[self.cur].url();
        self.bookmarks.iter().any(|b| b.0 == url)
    }

    /// Add the current page to the bookmarks, or remove it, and write the file.
    fn toggle_bookmark(&mut self) {
        let url = self.pages[self.cur].url();
        if !url.starts_with("http") {
            return self.say("only web pages can be bookmarks".to_string());
        }
        let n = self.bookmarks.len();
        self.bookmarks.retain(|b| b.0 != url);
        if self.bookmarks.len() == n {
            let title = self.page().title();
            self.bookmarks.push((url, title));
        }
        if let Some(p) = &self.profile
            && let Err(e) = p.save_bookmarks(&self.bookmarks)
        {
            self.say(e);
        }
    }

    /// The visits of all tabs.
    pub fn history(&self) -> &crate::visit_log::History {
        &self.history
    }

    /// Search the history again when the text of the address bar changed. The URL that the bar starts with lists nothing.
    fn update_suggest(&mut self) {
        let open = self.chrome && self.keys.bar && self.keys.mode == Mode::Command && !self.keys.fresh;
        let line = if open { self.keys.line.as_str() } else { "" };
        if line != self.suggest.0 {
            // Bookmarks first, then the history without them.
            let words: Vec<String> = line.split_whitespace().map(str::to_lowercase).collect();
            let hit = |b: &&(String, String)| !words.is_empty() && words.iter().all(|w| b.0.to_lowercase().contains(w) || b.1.to_lowercase().contains(w));
            let mut list: Vec<(String, String)> = self.bookmarks.iter().filter(hit).take(8).cloned().collect();
            let rest: Vec<_> = self.history.search(line, 8).into_iter().filter(|e| !list.iter().any(|b| b.0 == e.url)).map(|e| (e.url.clone(), e.title.clone())).collect();
            list.extend(rest);
            list.truncate(8);
            self.suggest = (line.to_string(), list, None);
        }
    }

    /// The URLs that the address bar suggests now.
    #[cfg(test)]
    pub(crate) fn suggestions(&mut self) -> Vec<String> {
        self.update_suggest();
        self.suggest.1.iter().map(|s| s.0.clone()).collect()
    }

    /// The place of suggestion `i` in the window, in CSS pixels.
    pub(crate) fn suggestion_rect(&mut self, i: usize) -> Option<bare_paint::canvas::IRect> {
        self.update_suggest();
        let field = shell_chrome::places((self.size.0 as f32 / self.scale).round() as i32, self.pages.len()).field;
        (i < self.suggest.1.len()).then(|| shell_chrome::suggest_rect(field, i))
    }

    /// Open suggestion `i` in the current tab and end the bar.
    fn take_suggestion(&mut self, i: usize) {
        let url = self.suggest.1[i].0.clone();
        self.keys.reset();
        self.keys.bar = false;
        self.update_suggest();
        self.navigate(Some(&url));
    }

    /// Start the address bar, empty (a window that opens on a blank page).
    pub fn ask_address(&mut self) {
        self.keys.address("");
    }

    /// Put restored tabs around the current one, which goes to index `at`. A restored tab loads when it is shown.
    pub fn restore(&mut self, tabs: Vec<(String, String)>, at: usize) {
        let at = at.min(tabs.len());
        let mut tabs: Vec<Slot> = tabs.iter().map(|(u, n)| Slot::new(None, u, if n.is_empty() { u } else { n })).collect();
        let after = tabs.split_off(at);
        let cur = self.pages.remove(self.cur);
        self.pages = tabs.into_iter().chain([cur]).chain(after).collect();
        self.cur = at;
    }

    /// A page at the size of the window, with the wake of the shell.
    fn new_page(&self, url: &str) -> Result<Page, String> {
        let css = |v: u32| ((v as f32 / self.scale).round() as u32).max(1);
        let (w, h) = self.page_size();
        let mut page = Page::open_shared(url, (css(w), css(h)), &self.net, &self.root)?;
        page.show_load_errors();
        if self.scale != 1.0 {
            page.scale(self.scale);
            page.resize(w, h);
        }
        if let Some(w) = &self.wake {
            Shell::hook(&mut page, w);
        }
        Ok(page)
    }

    /// Load tab `i` if it waits. A URL that does not open gives a blank page, so the tab can show.
    fn wake_tab(&mut self, i: usize) {
        if self.pages[i].page.is_some() {
            return;
        }
        let url = self.pages[i].asked.clone();
        let page = self.new_page(&url).or_else(|e| {
            self.say(e);
            self.new_page("about:blank")
        });
        match page {
            Ok(p) => self.pages[i].page = Some(p),
            Err(e) => panic!("about:blank did not open: {e}"),
        }
    }

    /// The key of the tabs: the current tab, and the URL or the document of each. Cheap: no URL is built.
    fn tabs_key(&mut self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.cur.hash(&mut h);
        for s in &mut self.pages {
            match &mut s.page {
                Some(p) => p.doc_key().hash(&mut h),
                None => s.asked.hash(&mut h),
            }
        }
        h.finish()
    }

    /// Write the tabs to the profile when they changed, at most once per second (`force`: now). Gives when to call again.
    fn save_tabs(&mut self, now: Instant, force: bool) -> Option<Instant> {
        self.profile.as_ref()?;
        let key = self.tabs_key();
        if key == self.session.saved {
            return None;
        }
        if let Some(due) = self.session.last.map(|t| t + Duration::from_secs(1)).filter(|&due| now < due && !force) {
            return Some(due);
        }
        self.names();
        let tabs = self.pages.iter_mut().map(|s| (s.url(), s.name.clone())).collect();
        let t = crate::profile::Tabs { cur: self.cur, tabs };
        if let Some(Err(e)) = self.profile.as_ref().map(|p| p.save_tabs(&t)) {
            eprintln!("bare: {e}");
        }
        self.session = Session { saved: key, last: Some(now), ..self.session };
        None
    }

    /// How many pages there are.
    pub fn len(&self) -> usize {
        self.pages.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pages.is_empty()
    }

    /// Open `url` in a new page and switch to it (`new_page`), or in the current page. A new page has its own `sessionStorage`; the
    /// current page that loads another URL ends its document (its history and its `sessionStorage` go with it).
    pub fn open(&mut self, url: &str, new_page: bool) -> Result<(), String> {
        let slot = Slot::new(Some(self.new_page(url)?), url, url);
        if new_page {
            self.pages.push(slot);
            self.cur = self.pages.len() - 1;
        } else {
            self.pages[self.cur] = slot;
        }
        Ok(())
    }

    /// Show page `i` (an index that is out of range does nothing). Gives whether the current page changed.
    pub fn switch(&mut self, i: usize) -> bool {
        let moved = i < self.pages.len() && i != self.cur;
        if moved {
            self.wake_tab(i);
            self.cur = i;
        }
        moved
    }

    /// Show the next page, and the first after the last.
    pub fn next(&mut self) -> bool {
        self.switch((self.cur + 1) % self.pages.len())
    }

    /// Show the previous page, and the last before the first.
    pub fn prev(&mut self) -> bool {
        self.switch((self.cur + self.pages.len() - 1) % self.pages.len())
    }

    /// Close page `i`. The current page goes to the neighbor that takes its place (the one before it, when it was the last). Gives
    /// `true` when it was the last page: the window must close.
    pub fn close(&mut self, i: usize) -> bool {
        if i >= self.pages.len() {
            return false;
        }
        if self.pages.len() == 1 {
            return true;
        }
        self.pages.remove(i);
        if i < self.cur || self.cur == self.pages.len() {
            self.cur -= 1;
        }
        self.wake_tab(self.cur);
        false
    }

    /// The index, the title and the URL of each page.
    pub fn list(&mut self) -> Vec<(usize, String, String)> {
        self.pages.iter_mut().enumerate().map(|(i, s)| (i, s.page.as_mut().map_or_else(|| s.name.clone(), |p| p.title()), s.url())).collect()
    }

    /// The title for the window: `[i/n] <document.title or URL> — bare`.
    pub fn title(&mut self) -> String {
        let (i, n) = (self.cur + 1, self.pages.len());
        self.names();
        format!("[{i}/{n}] {} — bare", self.pages[self.cur].name)
    }

    /// Name each tab again whose document changed. The key is cheap; the title walks the tree.
    fn names(&mut self) -> bool {
        let mut changed = false;
        for s in &mut self.pages {
            let Some(page) = s.page.as_mut() else { continue };
            let key = page.doc_key();
            if key != s.named {
                let title = page.title();
                // A new document is a visit; a new title of the same document renames the visit. The page has no URL until its
                // first document is in.
                if let Some(url) = page.url() {
                    if key.0 != s.named.0 {
                        self.history.visit(&url, &title, crate::visit_log::now());
                    } else {
                        self.history.retitle(&url, &title);
                    }
                }
                s.named = key;
                let name = Some(title).filter(|t| !t.is_empty()).or_else(|| page.url()).unwrap_or_else(|| s.asked.clone());
                changed |= name != s.name;
                s.name = name;
            }
        }
        changed
    }

    /// The names of the tabs.
    pub(crate) fn tab_names(&mut self) -> Vec<String> {
        self.names();
        self.pages.iter().map(|s| s.name.clone()).collect()
    }

    /// Open a page for each tab that a page asked for, and switch to the last one. The policy ends with the read: set it again.
    fn tabs(&mut self) -> bool {
        let mut opened = false;
        for e in crate::agent::take() {
            if let crate::agent::Event::Tab(url, _) = e {
                match self.open(&url, true) {
                    Ok(()) => opened = true,
                    Err(e) => self.page().errors.push(format!("tab {url}: {e}")),
                }
            }
        }
        crate::agent::set_policy(false, None);
        if let Some(ask) = crate::agent::take_files() {
            self.ask_files(ask);
        }
        opened
    }

    /// Tell the window what changed: the title, and a new frame when the current page changed.
    fn sync(&mut self, ctl: &mut Control, changed: bool) {
        if changed {
            ctl.redraw();
        }
        let key = (self.cur, self.pages.len(), self.page().doc_key());
        // Each tick names the tabs again whose document changed: the history sees each document, also in a background tab.
        if self.names() && self.chrome {
            ctl.redraw();
        }
        if key == self.made {
            return;
        }
        if self.chrome {
            ctl.redraw();
        }
        self.made = key;
        let t = self.title();
        if t != self.shown {
            ctl.set_title(t.clone());
            self.shown = t;
        }
    }
}

impl Shell {
    /// The mode of the keys.
    pub fn mode(&self) -> Mode {
        self.keys.mode
    }

    /// The message of the status line, while it shows.
    pub fn message(&self) -> Option<&str> {
        self.message.as_ref().map(|m| m.0.as_str())
    }

    fn sent(&mut self, _what: String) {
        #[cfg(test)]
        self.sent.push(_what);
    }

    fn quit(&mut self, ctl: &mut Control) {
        self.sent("close".into());
        ctl.close();
    }

    fn say(&mut self, text: impl Into<String>) {
        self.message = Some((text.into(), Instant::now() + MESSAGE));
    }

    /// The page may have given or taken the focus of an editable element: NORMAL and INSERT follow it. `script`: a script moved
    /// the focus, not the user. When a script moves it from a field to another element (a dialog that focuses its button),
    /// INSERT stays, so the letters the user types go to the page and do not run as shell keys. Only the body ends INSERT then.
    fn follow_focus(&mut self, script: bool) {
        let editable = shell_page::editable_focus(self.page());
        if script && !editable && self.keys.mode == Mode::Insert && shell_page::focused(self.page()).is_some() {
            return;
        }
        self.keys.focus(editable);
    }

    /// The text of the clipboard answer: the first text type.
    fn text_of(items: &[(String, Vec<u8>)]) -> Option<String> {
        items.iter().find(|(m, _)| m.starts_with("text/")).map(|(_, b)| String::from_utf8_lossy(b).into_owned())
    }

    fn navigate(&mut self, url: Option<&str>) {
        if let Err(e) = self.page().navigate(url) {
            self.say(e);
        }
    }

    fn run(&mut self, line: &str, ctl: &mut Control) {
        match shell_keys::parse(line) {
            Err(e) => self.say(e),
            Ok(Cmd::Open(url)) => self.navigate(Some(&url)),
            Ok(Cmd::TabOpen(url)) => {
                if let Err(e) = self.open(&url, true) {
                    self.say(e);
                }
            }
            Ok(Cmd::Buffers) => self.listing = true,
            Ok(Cmd::Buffer(n)) => {
                if n > self.pages.len() {
                    self.say(format!("no page {n}"));
                } else {
                    self.switch(n - 1);
                }
            }
            Ok(Cmd::Bdelete(n)) => {
                let i = n.map_or(self.cur, |n| n - 1);
                if i >= self.pages.len() {
                    self.say(format!("no page {}", i + 1));
                } else if self.close(i) {
                    self.quit(ctl);
                }
            }
            Ok(Cmd::Reload) => self.navigate(None),
            Ok(Cmd::Back) => {
                self.page().history_go(-1);
            }
            Ok(Cmd::Forward) => {
                self.page().history_go(1);
            }
            Ok(Cmd::Quit) => self.quit(ctl),
        }
    }

    /// `/text`: select the first match after the top of the window.
    fn find(&mut self, needle: &str) {
        let found = shell_page::find_all(self.page(), needle);
        if found.is_empty() {
            self.search = Some(Search { needle: needle.to_string(), cur: 0, mark: None, doc: 0 });
            return self.say(format!("not found: {needle}"));
        }
        let cur = shell_page::first_after_top(self.page(), &found);
        self.show_match(needle, found, cur);
    }

    /// `n` and `N`: the search again (the page may have changed), and the next or previous match of it.
    fn step(&mut self, delta: i32) {
        let Some(needle) = self.search.as_ref().map(|s| s.needle.clone()).filter(|n| !n.is_empty()) else { return self.say("no search") };
        let found = shell_page::find_all(self.page(), &needle);
        if found.is_empty() {
            return self.say(format!("not found: {needle}"));
        }
        let last = self.search.as_ref().map_or(0, |s| s.cur) as i32;
        let cur = (last + delta).rem_euclid(found.len() as i32) as usize;
        self.show_match(&needle, found, cur);
    }

    fn show_match(&mut self, needle: &str, found: Vec<Found>, cur: usize) {
        shell_page::select(self.page(), &found[cur]);
        let n = found.len();
        let doc = self.page().doc_key().0;
        self.search = Some(Search { needle: needle.to_string(), cur, mark: Some(found[cur].clone()), doc });
        self.say(format!("[{}/{n}]", cur + 1));
    }

    /// Do what a key asked for.
    fn act(&mut self, act: Act, ctl: &mut Control) {
        match act {
            Act::Scroll(dy) => drop(shell_page::scroll(self.page(), Move::By(dy as f32))),
            Act::Half(d) => drop(shell_page::scroll(self.page(), Move::Half(d))),
            Act::Top => drop(shell_page::scroll(self.page(), Move::Top)),
            Act::Bottom => drop(shell_page::scroll(self.page(), Move::Bottom)),
            Act::Back => drop(self.page().history_go(-1)),
            Act::Forward => drop(self.page().history_go(1)),
            Act::Reload => self.navigate(None),
            Act::NextPage => drop(self.next()),
            Act::PrevPage => drop(self.prev()),
            Act::ClosePage => {
                if self.close(self.cur) {
                    self.quit(ctl);
                }
            }
            Act::CopyUrl => match self.page().url() {
                Some(url) => {
                    self.sent(format!("copy {url}"));
                    ctl.set_clipboard(vec![("text/plain".to_string(), Arc::from(url.as_bytes()))]);
                    self.say(format!("copied {url}"));
                }
                None => self.say("no URL yet"),
            },
            Act::PasteOpen | Act::PasteLine => {
                self.want = Some(if act == Act::PasteOpen { Paste::Open } else { Paste::Line });
                self.sent("paste".into());
                ctl.read_clipboard(&[bare_window::clipboard::TEXT]);
            }
            Act::OpenCurrent => {
                let url = self.page().url().unwrap_or_default();
                self.keys.command_line(&format!("open {url}"));
            }
            Act::Hints(_) => {
                self.cands = shell_page::candidates(self.page(), false);
                self.keys.set_labels(shell_keys::hint_labels(self.cands.len()));
                if self.cands.is_empty() {
                    self.say("nothing to click");
                }
            }
            Act::Pick(i, new_page) => {
                let Some(c) = self.cands.get(i).cloned() else { return };
                self.cands.clear();
                let link = c.href.as_deref().filter(|_| new_page && !c.field).and_then(|h| shell_page::resolve(self.page(), h));
                match link {
                    Some(url) => {
                        if let Err(e) = self.open(&url, true) {
                            self.say(e);
                        }
                    }
                    None => drop(shell_page::click(self.page(), c.rect)),
                }
            }
            Act::FocusField => match shell_page::candidates(self.page(), true).first() {
                Some(c) => drop(shell_page::click(self.page(), c.rect)),
                None => self.say("no text field"),
            },
            Act::Blur => {
                if let Some(b) = self.page().browser() {
                    let _ = b.blur();
                }
                self.page().touched();
            }
            Act::Run(line) => self.run(&line, ctl),
            Act::Go(_) if self.suggest.2.is_some() => {
                let i = self.suggest.2.unwrap_or(0);
                self.take_suggestion(i);
            }
            Act::Suggest(d) => {
                self.update_suggest();
                let n = self.suggest.1.len() as i32;
                // The pick walks the rows and the typed text (none), around.
                let at = self.suggest.2.map_or(n, |i| i as i32);
                let next = (at + d).rem_euclid(n + 1);
                self.suggest.2 = (next < n).then_some(next as usize);
            }
            Act::Go(text) if text.trim().is_empty() => {}
            Act::Go(text) => self.navigate(Some(&shell_keys::url_of(&text))),
            Act::Address => {
                let url = self.page().url().unwrap_or_else(|| self.pages[self.cur].asked.clone());
                self.keys.address(if url == "about:blank" { "" } else { &url });
            }
            Act::Bookmark => self.toggle_bookmark(),
            Act::NewTab => match self.open("about:blank", true) {
                Ok(()) => self.keys.address(""),
                Err(e) => self.say(e),
            },
            Act::Find(text) => self.find(&text),
            Act::FindStep(d) => self.step(d),
            Act::Cancel => self.cands.clear(),
            Act::Redraw => {}
        }
    }

    /// A press on the band: left acts on the part, middle closes a tab.
    fn band_click(&mut self, x: f64, y: f64, button: u8, ctl: &mut Control) {
        use shell_chrome::Hit;
        let w = (self.size.0 as f32 / self.scale).round() as i32;
        let Some(hit) = shell_chrome::places(w, self.pages.len()).hit(x, y) else { return };
        match (hit, button) {
            (Hit::Tab(i) | Hit::Close(i), 1) | (Hit::Close(i), 0) => {
                if self.close(i) {
                    return self.quit(ctl);
                }
            }
            (_, 1..) => return,
            (Hit::Tab(i), _) => drop(self.switch(i)),
            (Hit::NewTab, _) => self.act(Act::NewTab, ctl),
            (Hit::Back, _) => self.act(Act::Back, ctl),
            (Hit::Forward, _) => self.act(Act::Forward, ctl),
            (Hit::Reload, _) => self.act(Act::Reload, ctl),
            (Hit::Field, _) => self.act(Act::Address, ctl),
            (Hit::Star, _) => self.act(Act::Bookmark, ctl),
        }
        self.sync(ctl, true);
    }

    /// The overlay for the frame now.
    fn overlay(&mut self) -> Overlay {
        let mut o = Overlay { insert: self.keys.mode == Mode::Insert, ..Overlay::default() };
        o.line = match self.keys.mode {
            Mode::Command if self.keys.bar => None,
            Mode::Command | Mode::Find => Some((format!("{}{}", self.keys.prompt, self.keys.line), Some(1 + self.keys.caret))),
            Mode::Hint => Some((format!("-- HINT -- {}", self.keys.typed), None)),
            _ => self.message.as_ref().map(|m| (m.0.clone(), None)),
        };
        if self.keys.mode == Mode::Hint {
            let typed = self.keys.typed.len();
            o.labels = self.keys.live().filter_map(|(i, l)| self.cands.get(i).map(|c| Label { text: l[typed..].to_string(), x: c.rect[0], y: c.rect[1] })).collect();
        }
        if let Some(m) = self.search.as_ref().and_then(|s| s.mark.clone()) {
            o.find = shell_page::found_rect(self.page(), &m);
        }
        if self.listing {
            let cur = self.cur;
            o.pages = self.list().into_iter().map(|(i, t, u)| format!("{} {}  {}  {}", if i == cur { '*' } else { ' ' }, i + 1, if t.is_empty() { "(no title)" } else { &t }, u)).collect();
        }
        o
    }
}

impl App for Shell {
    fn scale(&mut self, scale: f32) {
        self.scale = scale;
        for p in self.pages.iter_mut().filter_map(|s| s.page.as_mut()) {
            p.scale(scale);
        }
    }

    fn resize(&mut self, width: u32, height: u32) {
        self.size = (width, height);
        let (w, h) = self.page_size();
        for p in self.pages.iter_mut().filter_map(|s| s.page.as_mut()) {
            p.resize(w, h);
        }
    }

    fn frame(&mut self, ctl: &mut Control, out: &mut [u32]) -> bool {
        let (w, h) = self.page_size();
        let (band, rest) = out.split_at_mut(self.band() as usize * w as usize);
        let rest = &mut rest[..w as usize * h as usize];
        let mut drew = self.page().frame(ctl, rest);
        if self.chrome {
            // The band changes while the next document is on its way: show it over a blank page.
            if !drew {
                rest.fill(0xFFFF_FFFF);
                drew = true;
            }
            self.draw_band(band);
            self.update_suggest();
            if !self.suggest.1.is_empty() {
                let field = shell_chrome::places((w as f32 / self.scale).round() as i32, self.pages.len()).field;
                let mut out = shell_draw::Out { canvas: &mut bare_paint::canvas::Canvas::over(w, h, rest), scale: self.scale };
                shell_chrome::draw_suggest(&mut out, &mut self.painter.glyphs, field, &self.suggest.1, self.suggest.2);
            }
        }
        if drew && (self.keys.mode != Mode::Normal || self.message.is_some() || self.search.as_ref().is_some_and(|s| s.mark.is_some()) || self.listing) {
            let o = self.overlay();
            if !o.is_empty() {
                shell_draw::draw(&mut bare_paint::canvas::Canvas::over(w, h, rest), &mut self.painter.glyphs, &o, self.scale);
            }
        }
        drew
    }

    fn event(&mut self, mut event: Event, ctl: &mut Control) {
        // The page sees the pointer in its own place, below the band. The band takes the events over it.
        if self.chrome {
            let top = shell_chrome::TOP as f64;
            match &mut event {
                Event::PointerButton { x, y, button, pressed: true, .. } if *y < top => return self.band_click(*x, *y, *button, ctl),
                Event::PointerButton { x, y, pressed, .. } if !self.suggest.1.is_empty() => {
                    let (x, y) = (*x as i32, *y as i32);
                    let hit = (0..self.suggest.1.len()).find(|&i| self.suggestion_rect(i).is_some_and(|r| x >= r.x0 && x < r.x1 && y >= r.y0 && y < r.y1));
                    if let Some(i) = hit {
                        if *pressed {
                            self.take_suggestion(i);
                            self.sync(ctl, true);
                        }
                        return;
                    }
                    if let Event::PointerButton { y, .. } = &mut event {
                        *y -= top;
                    }
                }
                Event::PointerMove { y, .. } | Event::PointerButton { y, .. } | Event::Wheel { y, .. } if *y < top => return,
                Event::PointerMove { y, .. } | Event::PointerButton { y, .. } | Event::Wheel { y, .. } => *y -= top,
                _ => {}
            }
        }
        let before = self.keys.mode;
        let mut ui = false;
        let mut focus = false;
        match event {
            Event::Key { ref key, pressed, ref mods, .. } => {
                if pressed && std::mem::take(&mut self.listing) {
                    ui = true;
                }
                if pressed && key == "Escape" && self.keys.mode == Mode::Normal && self.search.as_mut().is_some_and(|s| s.mark.take().is_some()) {
                    ui = true;
                }
                let was = shell_page::focused(self.page());
                // The shell takes the Mac shortcuts as the ones it knows. A release has the name of the press, so that both are eaten.
                let (name, m) = cfg!(target_os = "macos").then(|| bare_window::mac::shortcut(key, *mods)).flatten().unwrap_or((key, *mods));
                let out = self.keys.key(Key { key: name, ctrl: m.ctrl, alt: m.alt, meta: m.meta }, pressed, Instant::now());
                ui |= !out.acts.is_empty() || (out.eat && self.keys.mode != Mode::Normal);
                if !out.eat {
                    self.page().event(event, ctl);
                }
                for act in out.acts {
                    self.act(act, ctl);
                }
                // Follow the focus only when the key moved it (Tab, Escape, `i`). A key that leaves it on a button keeps INSERT.
                focus = pressed && shell_page::focused(self.page()) != was;
            }
            Event::Clipboard { ref items } if self.want.is_some() => {
                let text = Shell::text_of(items).unwrap_or_default();
                match self.want.take() {
                    Some(Paste::Line) => self.keys.insert_text(&text),
                    _ if text.trim().is_empty() => self.say("the clipboard has no text"),
                    _ => self.navigate(Some(&shell_keys::url_of(&text))),
                }
                ui = true;
            }
            // A click or the wheel moves the page under the labels.
            Event::PointerButton { .. } | Event::Wheel { .. } => {
                if self.keys.mode == Mode::Hint || (self.keys.bar && matches!(event, Event::PointerButton { .. })) {
                    self.keys.reset();
                    self.cands.clear();
                    ui = true;
                }
                focus = matches!(event, Event::PointerButton { .. });
                self.page().event(event, ctl);
            }
            _ => self.page().event(event, ctl),
        }
        if focus {
            self.follow_focus(false);
        }
        ui |= before != self.keys.mode;
        let changed = self.tabs();
        self.sync(ctl, changed || ui);
    }

    fn tick(&mut self, ctl: &mut Control) -> Option<Instant> {
        let mut next: Option<Instant> = None;
        let mut ran_here = false;
        for (i, s) in self.pages.iter_mut().enumerate() {
            let Some(page) = s.page.as_mut() else { continue };
            let (ran, due) = page.tick();
            ran_here |= ran && i == self.cur;
            next = [next, due, page.idle_wake()].into_iter().flatten().min();
        }
        self.save_hsts();
        if let Some(due) = self.save_tabs(Instant::now(), false) {
            next = Some(next.map_or(due, |n| n.min(due)));
        }
        // A task that ran asks for a frame only when it changed what the window draws: the mode (`follow_focus`) or the page.
        let mut redraw = false;
        if ran_here {
            let mode = self.keys.mode;
            self.follow_focus(true);
            redraw = mode != self.keys.mode || self.page().changed();
        }
        if let Some(due) = self.saver.as_mut().and_then(|s| s.tick(bare_net::vclock::instant())) {
            next = Some(next.map_or(due, |n| n.min(due)));
        }
        // The message goes, and the box of a match goes with the document it belonged to.
        match self.message {
            Some((_, until)) if until <= Instant::now() => {
                self.message = None;
                redraw = true;
            }
            Some((_, until)) => next = Some(next.map_or(until, |n| n.min(until))),
            None => {}
        }
        if self.chrome {
            let load = self.load_now();
            if load != self.load {
                self.load = load;
                redraw = true;
            }
        }
        let doc = self.page().doc_key().0;
        if self.search.as_ref().is_some_and(|s| s.mark.is_some() && s.doc != doc) {
            self.search = self.search.take().map(|s| Search { mark: None, ..s });
            redraw = true;
        }
        redraw |= self.take_files();
        let changed = self.tabs();
        // A new page is due now: it starts to load at its first tick.
        if changed {
            next = Some(bare_net::vclock::instant());
        }
        self.sync(ctl, redraw || changed);
        next
    }
}

impl Drop for Shell {
    /// The last tabs go to the profile before the saver and its lock go.
    fn drop(&mut self) {
        self.save_tabs(Instant::now(), true);
        self.save_hsts();
    }
}

/// The file dialog and the answer that the window waits for.
struct Picker {
    open: fn(&bare_os::portal::Pick) -> Result<Vec<std::path::PathBuf>, String>,
    wait: Option<(usize, usize, bare_html::dom::NodeId, std::sync::mpsc::Receiver<Result<Vec<std::path::PathBuf>, String>>)>,
}

/// The portal filters of an `accept` attribute: MIME types (`image/*`) and extensions (`.pdf` as `*.pdf`). Empty: any file.
pub(crate) fn filters(accept: &str) -> Vec<(String, Vec<(u32, String)>)> {
    let parts: Vec<(u32, String)> = accept.split(',').map(str::trim).filter(|p| !p.is_empty()).map(|p| match p.strip_prefix('.') {
        Some(ext) => (0, format!("*.{ext}")),
        None => (1, p.to_ascii_lowercase()),
    }).collect();
    if parts.is_empty() { Vec::new() } else { vec![("Accepted files".into(), parts)] }
}
