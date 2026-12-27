//! The link between the loader of a page (`fonts.rs`, on `Page`) and the script API of fonts (`browser_fonts.rs`, in the `Dom`).
//!
//! One `Link` for each document. The `Dom` makes it, the `Page` takes it (`Browser::font_link`). It holds the face set that layout reads
//! (the `Registry` of `bare-layout`), so a script and the loader change the same set and no copy goes stale. This matters for one call:
//! `document.fonts.add(face)` must change the set inside the script call, because the next `offsetWidth` of the same script measures with
//! the face. A mailbox that the page empties once a tick would be one tick late.
//!
//! What stays apart: the downloads, the queue and the limits are on `Page` (`Fonts`). The promises, the events and the objects are in the
//! script source of `browser_fonts.rs`. The link holds only state that both sides read:
//! - the face set, the tables of the loaded faces, and the rule set that the rule faces came from (`sync_rules`),
//! - the faces that a script made (`Scripts`): their numbers in the set, and the order of those that are members,
//! - the faces that started to load since a script looked (`began`) and that the loader has not taken yet (`asked`),
//! - flags: a script uses the API (`watch`), a page runs the loader (`attached`), the version of the set that a layout has seen (`laid`).
//!
//! A face has a *key* for the script: the number of a rule face in the set, or `!id` (a negative number) for a face that a script made. The
//! number of a script face in the set moves when the rule set changes, its id does not.

use bare_css::cascade::RuleSet;
use bare_css::font_face;
use bare_css::font_set::{query, FontSet, State};
use bare_layout::face_tables::FaceTables;
use bare_layout::web::Registry;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::Arc;

/// The slot of a script face that did not fit in the set.
const DEAD: u16 = u16::MAX;

/// The status of a face, as numbers for the script (`FontFace.status`).
pub(crate) const LOADING: u8 = 1;
pub(crate) const LOADED: u8 = 2;
pub(crate) const ERROR: u8 = 3;

fn status_of(s: &State) -> u8 {
    match s {
        State::Unloaded => 0,
        State::Loading => LOADING,
        State::Loaded(_) | State::Installed(..) => LOADED,
        State::Failed => ERROR,
    }
}

/// What a script gives as the source of a face.
pub(crate) enum Src<'a> {
    Text(&'a str),
    Bytes(&'a [u8]),
}

#[derive(Default)]
struct Scripts {
    /// The place in the set of each face that a script made, by id.
    slots: Vec<u16>,
    /// The ids of the members, in the order of `add()`.
    members: Vec<u32>,
    /// Decoded bytes that scripts gave, against `fonts::BUDGET`.
    bytes: usize,
}

#[derive(Default)]
pub struct Link {
    pub(crate) registry: Rc<Registry>,
    rules: RefCell<Weak<RuleSet>>,
    /// The tables of the loaded faces, by number in the set. They go to the registry again when the numbers move.
    pub(crate) tables: RefCell<HashMap<u16, Arc<FaceTables>>>,
    script: RefCell<Scripts>,
    /// Goes up when the rule faces are not the ones of before: the numbers moved.
    pub(crate) epoch: Cell<u32>,
    /// Faces that started to load since a script looked, as keys.
    began: RefCell<Vec<i32>>,
    /// Faces that wait for the loader to queue them, by number in the set.
    asked: RefCell<Vec<u16>>,
    /// A script reads the font API: the page wakes it when a face moves, and makes the frames that `ready` needs.
    pub(crate) watch: Cell<bool>,
    /// A page runs the loader for this document. Without one a face with a URL cannot load.
    pub(crate) attached: Cell<bool>,
    /// The version of the set at the end of the last frame whose requests were all taken.
    pub(crate) laid: Cell<u32>,
    pub(crate) wake_queued: Cell<bool>,
}

fn key_of_id(id: usize) -> i32 {
    !(id as i32)
}

impl Link {
    pub(crate) fn version(&self) -> u32 {
        self.registry.faces().version
    }

    /// Make the set match `rules`. A script face keeps its file and its place among the members. Gives true when the numbers of the faces
    /// moved (the loader starts again what was on its way, and the text is laid out again). Rules with the same faces change nothing.
    pub(crate) fn sync_rules(&self, rules: &Rc<RuleSet>) -> bool {
        let at = Rc::downgrade(rules);
        if self.rules.borrow().ptr_eq(&at) {
            return false;
        }
        let old = self.registry.faces();
        let mut set = FontSet::new(rules.font_faces());
        set.name_shapes(rules.font_shapes());
        // Most new rule sets have the faces of the last one, or none: the files, the jobs and the layout stay.
        if set.faces().iter().map(|f| &f.face).eq(old.faces()[..old.rules()].iter().map(|f| &f.face)) && set.shapes() == old.shapes() {
            *self.rules.borrow_mut() = at;
            return false;
        }
        let old_tables = std::mem::take(&mut *self.tables.borrow_mut());
        let mut tables = HashMap::new();
        // A face that is the same keeps its file, and one that was on its way goes on (the loader starts it again).
        for i in 0..set.rules() as u16 {
            let new = &set.face(i).expect("in range").face;
            if let Some((j, o)) = old.faces()[..old.rules()].iter().enumerate().find(|(_, o)| o.face == *new && matches!(o.state, State::Loaded(_) | State::Loading)) {
                set.set_state(i, o.state.clone());
                tables.extend(old_tables.get(&(j as u16)).map(|t| (i, t.clone())));
            }
        }
        let mut sc = self.script.borrow_mut();
        let was = sc.slots.clone();
        for (slot, &from) in sc.slots.iter_mut().zip(&was) {
            let Some(w) = old.face(from) else {
                *slot = DEAD;
                continue;
            };
            *slot = set.push_script(w.face.clone(), w.state.clone()).unwrap_or(DEAD);
            if let (Some(t), true) = (old_tables.get(&from), *slot != DEAD) {
                tables.insert(*slot, t.clone());
            }
        }
        for &id in &sc.members {
            if sc.slots[id as usize] != DEAD {
                set.set_member(sc.slots[id as usize], true);
            }
        }
        drop(sc);
        set.version = old.version.wrapping_add(1);
        self.registry.set_faces(Rc::new(set), true);
        for (&f, t) in &tables {
            self.registry.set_base(f, t.clone());
        }
        *self.tables.borrow_mut() = tables;
        self.epoch.set(self.epoch.get().wrapping_add(1));
        self.asked.borrow_mut().clear();
        self.began.borrow_mut().clear();
        *self.rules.borrow_mut() = at;
        true
    }

    /// The place in the set of the face with `key`.
    fn slot(&self, key: i32) -> Option<u16> {
        let s = if key >= 0 { u16::try_from(key).ok()? } else { *self.script.borrow().slots.get(!key as usize)? };
        (s != DEAD).then_some(s)
    }

    /// The key of the face at `slot`.
    fn key_of(&self, slot: u16) -> i32 {
        if (slot as usize) < self.registry.faces().rules() {
            slot as i32
        } else {
            self.script.borrow().slots.iter().position(|&s| s == slot).map_or(-1, key_of_id)
        }
    }

    pub(crate) fn status(&self, key: i32) -> u8 {
        self.slot(key).and_then(|s| self.registry.faces().face(s).map(|w| status_of(&w.state))).unwrap_or(ERROR)
    }

    /// The faces of the rules, with their descriptors, as the script lists them (`document.fonts`).
    pub(crate) fn rule_faces(&self) -> Vec<bare_css::font_face::FontFace> {
        let set = self.registry.faces();
        set.faces()[..set.rules()].iter().map(|f| f.face.clone()).collect()
    }

    pub(crate) fn describe(&self, key: i32, name: &str) -> String {
        let set = self.registry.faces();
        match self.slot(key).and_then(|s| set.face(s)) {
            Some(w) if name == "family" => w.face.family.to_string(),
            Some(w) => font_face::describe(&w.face, name),
            None => String::new(),
        }
    }

    /// Make a face for a script. It is not a member yet. A source that is not good, or bytes that are not a font, give a face in error.
    pub(crate) fn make(&self, family: &str, src: Src<'_>) -> i32 {
        let mut f = font_face::blank();
        f.family = font_face::script_family(family);
        let (mut state, mut tables) = (State::Unloaded, None);
        match src {
            Src::Text(t) => {
                if !font_face::set(&mut f, "src", t) {
                    state = State::Failed;
                }
            }
            Src::Bytes(b) => {
                let font = crate::fonts::decode(b).filter(|font| self.script.borrow().bytes + font.len() <= crate::fonts::BUDGET);
                match font.and_then(|font| crate::fonts::tables_of(&font).map(|t| (font, t))) {
                    Some((font, t)) => {
                        self.script.borrow_mut().bytes += font.len();
                        (state, tables) = (State::Loaded(font), Some(t));
                    }
                    None => state = State::Failed,
                }
            }
        }
        let slot = self.registry.edit(|s| s.push_script(f, state)).unwrap_or(DEAD);
        let mut sc = self.script.borrow_mut();
        sc.slots.push(slot);
        if let (Some(t), true) = (tables, slot != DEAD) {
            self.tables.borrow_mut().insert(slot, t.clone());
            self.registry.set_base(slot, t);
        }
        key_of_id(sc.slots.len() - 1)
    }

    /// A descriptor of a face of a script, from text. Gives false when the value is not good. A rule face keeps its rule: the value is checked and
    /// nothing changes.
    pub(crate) fn set_descriptor(&self, key: i32, name: &str, value: &str) -> bool {
        let Some(slot) = self.slot(key) else { return false };
        let mut f = match self.registry.faces().face(slot) {
            Some(w) => w.face.clone(),
            None => return false,
        };
        if name == "font-family" {
            f.family = font_face::script_family(value);
        } else if !font_face::set(&mut f, name, value) {
            return false;
        }
        self.registry.edit(|s| s.replace(slot, f));
        true
    }

    /// Put the face in error: a descriptor or a source of the constructor was not good.
    pub(crate) fn fail(&self, key: i32) {
        if let Some(slot) = self.slot(key) {
            self.registry.edit(|s| s.set_state(slot, State::Failed));
        }
    }

    /// `document.fonts.add()` and `delete()` of the face of a script.
    pub(crate) fn member(&self, key: i32, on: bool) {
        let (Some(slot), true) = (self.slot(key), key < 0) else { return };
        let id = !key as u32;
        let mut sc = self.script.borrow_mut();
        sc.members.retain(|&m| m != id);
        if on {
            sc.members.push(id);
        }
        drop(sc);
        // An add moves a face to the end of the order of its family, so it leaves first.
        self.registry.edit(|s| {
            s.set_member(slot, false);
            s.set_member(slot, on);
        });
    }

    /// The face starts to load: its state is `Loading` now, and the loader queues it (`take_asked`). Does nothing for a face that is not `Unloaded`.
    pub(crate) fn begin(&self, slot: u16) -> bool {
        let start = self.registry.edit(|s| {
            let on = matches!(s.face(slot).map(|w| &w.state), Some(State::Unloaded));
            if on {
                s.set_state(slot, State::Loading);
            }
            on
        });
        if start {
            let key = self.key_of(slot);
            self.began.borrow_mut().push(key);
            self.asked.borrow_mut().push(slot);
        }
        start
    }

    /// `FontFace.load()`. Without a loader a face with a URL fails at once.
    pub(crate) fn load(&self, key: i32) {
        let Some(slot) = self.slot(key) else { return };
        if self.attached.get() {
            self.begin(slot);
        } else if self.status(key) == 0 {
            self.registry.edit(|s| s.set_state(slot, State::Failed));
        }
    }

    /// The faces that text asked for in a layout of a script (`offsetWidth` and others). Gives whether one started.
    pub(crate) fn ask(&self, slots: &[u16]) -> bool {
        slots.iter().fold(false, |a, &s| self.begin(s) | a)
    }

    pub(crate) fn take_asked(&self) -> Vec<u16> {
        std::mem::take(&mut *self.asked.borrow_mut())
    }

    pub(crate) fn has_asked(&self) -> bool {
        !self.asked.borrow().is_empty()
    }

    /// Faces that a script's `check()` and `load()` name: the keys of the best faces of each family of `font` that hold a letter of `text`.
    /// `None` when `font` is not a good `font` value.
    pub(crate) fn matching(&self, font: &str, text: &str) -> Option<Vec<i32>> {
        let (req, names) = query(font)?;
        let set = self.registry.faces();
        Some(set.matching(&names, &req, text).into_iter().map(|s| self.key_of(s)).collect())
    }

    /// The keys of the members that load now.
    pub(crate) fn loading(&self) -> Vec<i32> {
        let set = self.registry.faces();
        (0..set.len() as u16).filter(|&i| set.face(i).is_some_and(|w| w.member && matches!(w.state, State::Loading))).map(|i| self.key_of(i)).collect()
    }

    /// The keys of the faces that started to load since the last call.
    pub(crate) fn take_began(&self) -> Vec<i32> {
        std::mem::take(&mut *self.began.borrow_mut())
    }

    /// No member loads, and a layout has seen the faces that are there: `ready` may resolve. Without a page there is no layout to wait for.
    pub(crate) fn settled(&self) -> bool {
        self.loading().is_empty() && (!self.attached.get() || self.laid.get() == self.version())
    }

    /// Does the page owe a frame to a script that waits for the fonts?
    pub(crate) fn owes_frame(&self) -> bool {
        self.watch.get() && self.attached.get() && self.laid.get() != self.version()
    }
}
