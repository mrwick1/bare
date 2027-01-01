//! Portable compile results for classic scripts and modules on this thread.
//! The cache owns source bytes, atom units and compiler metadata. Each realm binds its own
//! atoms and code indexes before it installs the code.
use crate::atoms::SharedAtoms;
use crate::bytecode::Code;
use crate::compile::{Child, Exp, ExpSrc, Imp, Level, ModInfo, ScriptMode};
use crate::facts::Facts;
use crate::parse::Limits;
use crate::parse_ahead::Identity;
use crate::source_map::Src;
use crate::string::{Chars, Str};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

pub const MAX_BYTES: usize = 32 << 20;
const MIN_SOURCE: usize = 512;
const MAX_IDLE: u64 = 2;
/// The most identities that the cache keeps as seen once. At the cap the set starts again (about 40 bytes for each key).
const MAX_SEEN: usize = 1 << 14;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Mode {
    Script(ScriptMode),
    Module,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Counts {
    pub hits: u64,
    pub misses: u64,
    pub entries: usize,
    pub bytes: usize,
}

pub(crate) struct UnitCode<A = Str> {
    pub codes: Vec<Code<A>>,
    pub facts: Facts,
    pub pending: Vec<(usize, Child)>,
    pub info: Option<Rc<ModInfo>>,
}

#[derive(Debug)]
pub(crate) enum AtomUnits {
    One(Box<[u8]>),
    Two(Box<[u16]>),
}

impl AtomUnits {
    fn chars(&self) -> Chars<'_> {
        match self {
            Self::One(s) => Chars::One(s),
            Self::Two(s) => Chars::Two(s),
        }
    }
}

/// All indexes in `code` are local to this unit. There are no pointers into a realm.
pub(crate) struct PortableUnit {
    pub source: Src,
    pub atoms: Vec<AtomUnits>,
    pub code: UnitCode<u32>,
}

impl PortableUnit {
    /// `place`: the index in the unit of a child of a code.
    pub(crate) fn capture(source: Src, codes: impl Iterator<Item = Code>, place: impl Fn(u32) -> u32, facts: Facts, pending: Vec<(usize, Child)>, info: Option<Rc<ModInfo>>) -> Self {
        let mut atoms = Vec::new();
        let mut table = HashMap::new();
        let codes = codes
            .map(|mut c| {
                c.funcs.iter_mut().for_each(|f| *f = place(*f));
                c.map_atoms(|s| {
                    *table.entry(s.cell()).or_insert_with(|| {
                        let id = atoms.len() as u32;
                        atoms.push(match s.chars().expect("a source atom is flat") {
                            Chars::One(b) => AtomUnits::One(b.into()),
                            Chars::Two(u) => AtomUnits::Two(u.into()),
                        });
                        id
                    })
                })
            })
            .collect();
        Self {
            source,
            atoms,
            code: UnitCode { codes, facts, pending, info },
        }
    }

    pub(crate) fn bind(&self, atoms: &SharedAtoms) -> Result<UnitCode, String> {
        let names = self
            .atoms
            .iter()
            .map(|s| atoms.intern(s.chars()))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| "out of memory")?;
        let codes = self.code.codes.iter().map(|c| c.map_atoms(|i| names[i as usize])).collect();
        Ok(UnitCode {
            codes,
            facts: self.code.facts.clone(),
            pending: self.code.pending.clone(),
            info: self.code.info.clone(),
        })
    }

    fn bytes(&self) -> usize {
        let UnitCode { codes, facts, pending, info } = &self.code;
        let mut levels = HashSet::new();
        let child_names: usize = pending.iter().map(|(_, child)| child.name.as_ref().map_or(0, |s| s.len())).sum();
        let chains = pending.iter().filter_map(|(_, child)| child.chain.as_ref())
            .chain(codes.iter().flat_map(|code| code.eval_scopes.iter().flatten()))
            .map(|root| {
                let mut bytes = 0;
                let mut level = Some(root);
                while let Some(current) = level {
                    if !levels.insert(Rc::<Level>::as_ptr(current)) {
                        break;
                    }
                    bytes += current.cache_bytes();
                    level = current.parent.as_ref();
                }
                bytes
            })
            .sum::<usize>();
        let module = info.as_ref().map_or(0, |i| i.cache_bytes());
        size_of::<Self>()
            + self.source.len()
            + self.atoms.capacity() * size_of::<AtomUnits>()
            + self
                .atoms
                .iter()
                .map(|s| match s {
                    AtomUnits::One(b) => size_of_val(&**b),
                    AtomUnits::Two(u) => size_of_val(&**u),
                })
                .sum::<usize>()
            + codes.capacity() * size_of::<Code<u32>>()
            + codes.iter().map(Code::cache_bytes).sum::<usize>()
            + facts.fns.bytes()
            + facts.caps.bytes()
            + facts.by_start.bytes()
            + pending.capacity() * size_of::<(usize, Child)>()
            + child_names
            + chains
            + module
            + size_of::<(Key, Entry)>()
            + size_of::<(Age, Key)>()
    }
}

impl ModInfo {
    fn cache_bytes(&self) -> usize {
        self.requests.capacity() * size_of::<Box<str>>() + self.requests.iter().map(|s| s.len()).sum::<usize>()
            + self.imports.capacity() * size_of::<Imp>()
            + self.imports.iter().map(|i| i.name.as_ref().map_or(0, |s| s.len())).sum::<usize>()
            + self.exports.capacity() * size_of::<Exp>()
            + self.exports.iter().map(|e| {
                e.name.len() + match &e.src {
                    ExpSrc::Local(s) => s.len(),
                    ExpSrc::Indirect(_, s) => s.as_ref().map_or(0, |s| s.len()),
                }
            }).sum::<usize>()
            + self.stars.capacity() * size_of::<u32>()
            + self.env_props.capacity() * size_of::<(Box<str>, bool)>()
            + self.env_props.iter().map(|(s, _)| s.len()).sum::<usize>()
            + self.undef.capacity() * size_of::<u32>()
    }
}

pub(crate) type Key = (Identity, Mode);
type Age = (u64, u64);

struct Entry {
    unit: Rc<PortableUnit>,
    age: Age,
    bytes: usize,
}

#[derive(Default)]
struct Cache {
    entries: HashMap<Key, Entry>,
    order: BTreeMap<Age, Key>,
    /// Scripts compiled once and not kept. The second compile of one keeps its unit (admission on the second sight): most scripts
    /// load once, and a unit costs about 1.4 times its source (design-parse-cost.md, F1).
    seen: HashSet<Key>,
    /// The units of the page that ended last ([`keep`]). The next page takes each one out when it loads the text, so the two pages do not
    /// hold the code twice.
    kept: HashMap<Key, PortableUnit>,
    /// The page took a unit out of `kept`.
    kept_used: bool,
    counts: Counts,
    realm: u64,
    serial: u64,
}

impl Cache {
    /// True when `key` was compiled before and its unit must be kept now. Else `key` is marked as seen.
    fn admit(&mut self, key: Key) -> bool {
        if self.seen.remove(&key) {
            return true;
        }
        if self.seen.len() >= MAX_SEEN {
            self.seen.clear();
        }
        self.seen.insert(key);
        false
    }

    fn age(&mut self) -> Age {
        self.serial += 1;
        (self.realm, self.serial)
    }

    fn get(&mut self, key: Key, source: &str) -> Option<Rc<PortableUnit>> {
        if !self.entries.get(&key).is_some_and(|e| &*e.unit.source == source) {
            self.counts.misses += 1;
            return None;
        }
        let age = self.age();
        let entry = self.entries.get_mut(&key).expect("a cache hit");
        self.order.remove(&entry.age);
        self.order.insert(age, key);
        entry.age = age;
        self.counts.hits += 1;
        Some(entry.unit.clone())
    }

    fn take_kept(&mut self, key: Key, source: &str) -> Option<PortableUnit> {
        if !self.kept.get(&key).is_some_and(|u| &*u.source == source) {
            return None;
        }
        self.counts.hits += 1;
        self.kept_used = true;
        self.kept.remove(&key)
    }

    fn remove(&mut self, key: Key) {
        if let Some(e) = self.entries.remove(&key) {
            self.order.remove(&e.age);
            self.counts.bytes -= e.bytes;
        }
    }

    fn insert(&mut self, key: Key, unit: Rc<PortableUnit>, bytes: usize, cap: usize) {
        if bytes > cap {
            return;
        }
        self.remove(key);
        while self.counts.bytes > cap - bytes {
            let (_, &oldest) = self.order.first_key_value().expect("the cache has bytes");
            self.remove(oldest);
        }
        let age = self.age();
        self.order.insert(age, key);
        self.entries.insert(key, Entry { unit, age, bytes });
        self.counts.bytes += bytes;
    }

    fn new_realm(&mut self) {
        self.realm += 1;
        while let Some((&(last, _), &key)) = self.order.first_key_value() {
            if self.realm - last <= MAX_IDLE {
                break;
            }
            self.remove(key);
        }
    }
}

thread_local! {
    static CACHE: RefCell<Cache> = RefCell::default();
}

/// The counts of this thread.
pub fn counts() -> Counts {
    CACHE.with_borrow(|c| Counts {
        entries: c.entries.len(),
        ..c.counts
    })
}

pub(crate) fn new_realm() {
    CACHE.with_borrow_mut(Cache::new_realm);
}

/// Clear entries and counts on this thread.
pub fn clear() {
    CACHE.with_borrow_mut(|c| *c = Cache::default());
}

pub(crate) fn get_or_compile(
    source: &str,
    mode: Mode,
    limits: Limits,
    atoms: &SharedAtoms,
    compile: impl FnOnce() -> Result<UnitCode, String>,
) -> Result<(Src, UnitCode, Option<Key>), String> {
    if source.len() < MIN_SOURCE || limits != Limits::default() {
        let code = compile()?;
        return Ok((Src::new(source), code, None));
    }
    let key = (Identity::of(source), mode);
    if let Some(unit) = CACHE.with_borrow_mut(|c| c.take_kept(key, source)) {
        unit.source.give_back();
        return Ok((unit.source.clone(), unit.bind(atoms)?, Some(key)));
    }
    if let Some(unit) = CACHE.with_borrow_mut(|c| c.get(key, source)) {
        // The compare of the texts read the mapped pages: give them back.
        unit.source.give_back();
        return Ok((unit.source.clone(), unit.bind(atoms)?, Some(key)));
    }
    compile_on_miss(key, source, compile).map(|(source, code)| (source, code, Some(key)))
}

/// Keep the units of a page that ends, for the next page on this thread: the key of each text, and its unit as the page leaves it. They
/// stay under [`MAX_BYTES`] together, and the first texts of the page go first. The units that the last page left are gone: the page that
/// ends did not use them.
pub(crate) fn keep(units: impl Iterator<Item = (Key, PortableUnit)>) {
    forget_kept();
    let mut kept = HashMap::new();
    let mut room = MAX_BYTES;
    for (key, unit) in units {
        let Some(left) = room.checked_sub(unit.bytes()) else { continue };
        room = left;
        kept.entry(key).or_insert(unit);
    }
    CACHE.with_borrow_mut(|c| (c.kept, c.kept_used) = (kept, false));
}

/// A page on this thread fired `load`. When it used no unit of the last page, the two have no script in common: drop the units. Else the
/// scripts that the page adds after `load` probably are there too.
pub fn page_loaded() {
    if !CACHE.with_borrow(|c| c.kept_used) {
        forget_kept();
    }
}

/// Drop the units of [`keep`] that the page did not use. The host calls this when the page is at rest.
pub(crate) fn forget_kept() {
    drop(CACHE.with_borrow_mut(|c| std::mem::take(&mut c.kept)));
}

/// A disk cache can look here before compile, and store the same portable unit after compile.
fn compile_on_miss(key: Key, source: &str, compile: impl FnOnce() -> Result<UnitCode, String>) -> Result<(Src, UnitCode), String> {
    let code = compile()?;
    // The copy is made after the compile: the compile read the caller's text, so the pages of a mapped copy are not touched.
    let source = Src::new(source);
    if !CACHE.with_borrow_mut(|c| c.admit(key)) {
        return Ok((source, code));
    }
    let unit = Rc::new(PortableUnit::capture(source.clone(), code.codes.iter().map(|c| c.map_atoms(|a| a)), |f| f, code.facts.clone(), code.pending.clone(), code.info.clone()));
    let bytes = unit.bytes();
    CACHE.with_borrow_mut(|c| c.insert(key, unit, bytes, MAX_BYTES));
    Ok((source, code))
}

#[cfg(test)]
#[path = "code_cache_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "code_cache_admit_tests.rs"]
mod admit_tests;

#[cfg(test)]
#[path = "code_cache_keep_tests.rs"]
mod keep_tests;
