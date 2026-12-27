//! The collector (`docs/internal/design-engine-rewrite.md` 6.9 item 3 and 6.11 item 3, plan step S1.5): a non-moving mark phase over the
//! heap of `heap.rs`, then the weak tables, then the lazy sweep of the heap.
//!
//! One walk. [`collect`] runs these steps, in this order:
//!
//! 1. [`Heap::start_mark`].
//! 2. The roots, walked in place: [`Roots::walk`] calls [`Marker::value`] for each root where it lives. There is no copy of the
//!    roots into a list.
//! 3. The mark loop: pop a cell, trace it by its layout, and mark each cell it names. A cell is marked **before** it is pushed, so
//!    it is pushed once, and a graph with cycles ends. A cell with no edge (a flat string) is marked and never pushed. A shared atom
//!    (`FLAG_SHARED`) is in no heap of a realm and is skipped.
//! 4. Ephemerons, in the same loop (below).
//! 4b. Owners ([`Roots::owners`]): the marking has no test for them. After the mark loop `collect` asks the roots, in rounds, for the
//!    edges of each owner that is marked and not traced yet, marks them, and drains the work list, until a round finds no owner. A
//!    round looks at the owners that are not traced yet, so the cost is owners times rounds (the depth of a chain of owners), never
//!    the heap, and the marking of an object costs nothing for it.
//! 5. [`Shapes::finish_marks`]: free the shapes and tables that no marked object used, and mark the key atoms of the others. The
//!    one cell that a shape names, its prototype, is marked in step 3: the first marked object of a shape gets it from
//!    [`Shapes::note_live`], and the marker marks it and pushes it on the work list. So no shape is traced after the loop, and
//!    the keys are atoms (leaves), so step 5 needs no second loop. It runs before step 6 because the atom sweep must see the keys.
//! 6. [`Atoms::sweep`], the clear of dead entries in marked weak tables, and [`Roots::weak`] for the weak tables of the host.
//! 7. [`Heap::finish_mark`]. The sweep itself is lazy (`heap.rs`).
//!
//! Scratch memory (measured by [`Stats`]): the mark bits are in the block headers (512 bytes for each 64 KiB block). The work
//! list is a stack of chunks of [`CHUNK`] entries. A chunk is allocated when the last one is full and is freed when it is empty,
//! except one spare that stops allocation at a chunk boundary. The list never rescans the heap, and it is dropped at the end of
//! the collection. Its peak is the number of cells that were found and not traced yet, so a long chain needs one entry and a cell
//! with many edges needs one entry for each edge.
//!
//! The typed trace: [`Marker::trace`] reads the layout from the header (`cell.rs`) and calls the code of that layout. S1.9 adds its
//! layouts as arms of that one `match`.
//!
//! - `OneByte`, `TwoByte`, `Blob`: no edge.
//! - `Rope`, `Indirect`: the children that [`Str::children`] names.
//! - `Object`, `Indexed`: the header, then value words (`object.rs`): the inline slots, and for an `Indexed` object the elements
//!   word first. The pointer to the overflow record and the elements word are values like the others, so the records are marked and
//!   pushed as ordinary cells. The marker also marks the prototype of the shape, once for each shape in a collection.
//! - `Slots`, `Elements`: a record of values; the header holds the capacity, and the marker scans all of it (the unused room holds
//!   holes and `undefined`). A long record is scanned in slices of [`SLICE`] values: after a slice the rest of the range waits in a
//!   small stack, and the marker takes the next slice only when the work list is empty. So an array of a million objects puts at most
//!   [`SLICE`] cells on the work list at a time, not a million.
//! - `WeakTable`: the stub of an ephemeron table (below).
//!
//! Ephemerons (a `WeakMap` entry): the value of an entry is alive only when its key is. The table cell is marked and traced like any
//! cell, but its keys are not edges. When the marker traces a table, for each entry
//! - whose key is marked already, it marks the value;
//! - whose key is not marked, it puts the value in `waiting`, under the address of the key. A value that is not a pointer waits
//!   for nothing and is not stored.
//!
//! When the marker pops any cell and `waiting` is not empty, it looks the cell up there and marks the values that wait for it.
//! (Only a cell with a traced layout can be a key, an object or a symbol, so a leaf string is never looked up.) An entry is
//! looked at once when its table is traced and released at most once, so the work is linear in the entries of the reachable tables,
//! in any marking order, and a chain of tables ends when the work list is empty. After the loop, the entries of each marked table
//! whose key is not marked are cleared (the key and the value become `undefined`), and `waiting` is dropped.
//! A cell that is a key and its own value (or is only reached through its value) is dead, as the spec says.
//!
//! Stub layout of `WeakTable` (S1.9 may build its own): the header, `len: u32`, 4 bytes of padding, and then `len` entries of two
//! values, the key and the value. An entry whose key is not a pointer is empty.
//!
//! Collection runs when the caller decides to: between tasks when [`Heap::due`], and inside a task through `roots::alloc_in_task`
//! (S1.6), which collects when the allocation slow path refuses. It never allocates in the heap.
use crate::atoms::Atoms;
use crate::cell::{CellHeader, Layout, Shapes};
use crate::heap::Heap;
use crate::object;
use crate::shapes::ShapeId;
use crate::string::{FLAG_SHARED, Str};
use crate::value::Value;
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::ptr::NonNull;

/// Entries of one chunk of the work list (2 KiB).
pub const CHUNK: usize = 256;
/// Values of a record that the marker scans before it goes back to the work list: a record of a million elements puts at most this
/// many cells on the list at a time.
pub const SLICE: usize = 1024;
/// The offset of the first entry of a `WeakTable` stub, and the offset of its length.
const TABLE_ENTRIES: usize = 16;
const TABLE_LEN: usize = CellHeader::SIZE;

/// What a collection counted. Scratch bytes are the peak of memory that the collection allocated outside the heap.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Cells of the realm heap that the mark phase marked (the shared atoms and the shapes are not counted).
    pub marked: u64,
    /// Bytes of the cells that are alive after the collection (`Heap::marked_bytes`).
    pub live_bytes: usize,
    /// Peak bytes of the chunks of the work list (a spare chunk counts).
    pub work_bytes: usize,
    /// Peak bytes of the waiting entries of ephemerons, and of the list of marked weak tables.
    pub weak_bytes: usize,
    /// Entries of weak tables that waited for a key, and how many of them a key released.
    pub waited: u64,
    pub released: u64,
    /// Entries of weak tables that the collection cleared.
    pub cleared: u64,
    /// Entries that the runtime atom table dropped.
    pub atoms_dropped: usize,
    /// Owners that the rounds of `Roots::owners` traced.
    pub owners: u64,
}

/// The roots of a collection. The owner of the roots (a realm and the host) implements it.
pub trait Roots {
    /// Call [`Marker::value`] for each root, where it is stored.
    fn walk(&mut self, m: &mut Marker);

    /// Round `round` (0, 1, ...) of the owners: for each owner that `live` says is marked and that no earlier round traced, push the
    /// values that the host keeps for it on `out`, and count it. The collector marks the values and calls again with the next round
    /// until the count is 0. Round 0 starts the list of owners that wait. It runs no script and allocates nothing in the heap.
    fn owners(&mut self, _live: &Live, _round: u32, _out: &mut Vec<Value>) -> usize {
        0
    }

    /// After the marking and before the sweep: clear the weak references that the host keeps (a `WeakRef` target, a table of DOM
    /// wrappers). [`Live::value`] says whether a cell survives.
    fn weak(&mut self, _live: &Live) {}
}

impl<F: FnMut(&mut Marker)> Roots for F {
    fn walk(&mut self, m: &mut Marker) {
        self(m)
    }
}

/// Whether a value survives this collection. Valid between the end of the marking and [`Heap::finish_mark`].
/// The second field is the source of the pins that [`Live::value`] makes (`heap::PIN_*`).
pub struct Live<'a>(&'a Heap, std::cell::Cell<u8>);

impl Live<'_> {
    /// The source of the pins that the next [`Live::value`] calls make.
    pub(crate) fn set_src(&self, src: u8) {
        self.1.set(src);
    }

    pub(crate) fn visit_dead(&self, visit: impl FnMut(crate::cell::CellHeader)) {
        self.0.visit_dead(visit);
    }

    /// True for a value that is not a pointer, a shared atom, or a marked cell.
    ///
    /// # Safety
    /// A pointer in `v` is a cell of the heap that is being collected and that no earlier collection freed.
    pub unsafe fn value(&self, v: Value) -> bool {
        match v.as_pointer() {
            None => true,
            // SAFETY: by the contract of this function. The mark bit first: the bytes of a marked cell, as of each live cell of a cold
            // block (`Heap::arm`), are not read.
            Some((_, p)) => {
                let live = (unsafe { self.0.is_marked(p) }) || is_shared(p);
                // A weak holder outside the heap keeps the address of a live cell: it must not move (`Heap::evacuate`).
                if live && self.0.pinning {
                    // SAFETY: a live cell or a shared atom.
                    unsafe { crate::heap::pin(p, self.1.get()) };
                }
                live
            }
        }
    }
}

/// A shared atom: a flat string of the table that all realms share. It is in no heap that this collector walks.
#[inline]
fn is_shared(p: NonNull<u8>) -> bool {
    // SAFETY: `p` is a cell, and the first 8 bytes of a cell are its header.
    let h = unsafe { p.cast::<CellHeader>().read() };
    matches!(h.layout(), Layout::OneByte | Layout::TwoByte) && h.flags() & FLAG_SHARED == FLAG_SHARED
}

/// The work list: a stack in chunks that are allocated on demand.
#[derive(Default)]
struct Work {
    /// Every chunk but the last is full. The last is not empty, unless it is the only one.
    chunks: Vec<Vec<NonNull<u8>>>,
    /// An emptied chunk, kept for the next push.
    spare: Option<Vec<NonNull<u8>>>,
    /// The most chunks that lived at once.
    peak: usize,
}

impl Work {
    #[inline]
    fn push(&mut self, p: NonNull<u8>) {
        match self.chunks.last_mut() {
            Some(c) if c.len() < CHUNK => c.push(p),
            _ => self.push_slow(p),
        }
    }

    #[cold]
    fn push_slow(&mut self, p: NonNull<u8>) {
        let mut c = self.spare.take().unwrap_or_else(|| Vec::with_capacity(CHUNK));
        c.push(p);
        self.chunks.push(c);
        self.peak = self.peak.max(self.chunks.len() + self.spare.is_some() as usize);
    }

    #[inline]
    fn pop(&mut self) -> Option<NonNull<u8>> {
        let c = self.chunks.last_mut()?;
        let p = c.pop();
        if c.is_empty() && self.chunks.len() > 1 {
            self.spare = self.chunks.pop();
        }
        p
    }
}

/// A hash of an address: the cells are 16-aligned, so drop 4 bits and multiply.
#[derive(Default)]
pub(crate) struct AddrHasher(u64);

impl Hasher for AddrHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, _: &[u8]) {
        unreachable!("only usize keys")
    }

    fn write_usize(&mut self, n: usize) {
        self.0 = ((n >> 4) as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        self.0 ^= self.0 >> 32;
    }
}

const NONE: u32 = u32::MAX;

/// Values of ephemeron entries that wait for a key: `head` maps the address of a key to the first of a chain in `nodes`.
#[derive(Default)]
struct Waiting {
    head: HashMap<usize, u32, BuildHasherDefault<AddrHasher>>,
    nodes: Vec<(Value, u32)>,
}

impl Waiting {
    fn add(&mut self, key: NonNull<u8>, v: Value) {
        let next = self.head.insert(key.as_ptr().addr(), self.nodes.len() as u32).unwrap_or(NONE);
        self.nodes.push((v, next));
    }

    fn bytes(&self) -> usize {
        self.head.capacity() * (std::mem::size_of::<(usize, u32)>() + 1) + self.nodes.capacity() * std::mem::size_of::<(Value, u32)>()
    }
}

/// The state of one mark phase. Roots reach it through [`Roots::walk`].
pub struct Marker<'a> {
    heap: &'a mut Heap,
    shapes: &'a mut Shapes,
    work: Work,
    waiting: Waiting,
    /// Marked weak tables: after the marking, the entries with a dead key are cleared.
    tables: Vec<NonNull<u8>>,
    /// The ranges of long records that wait for their next slice: the first value, the next index and the end.
    big: Vec<(*mut Value, usize, usize)>,
    big_peak: usize,
    marked: u64,
    waited: u64,
    released: u64,
    weak_peak: usize,
    /// The source of the pins that [`Marker::value`] makes (`heap::PIN_*`).
    pub(crate) src: u8,
}

impl Marker<'_> {
    /// Mark a root, or an edge of a cell. A value that is not a pointer is ignored.
    ///
    /// The pointer of `v` is a cell of the heap, or a shared atom. This holds for each value that a cell or a root keeps (the type
    /// invariant of `Value` in a heap that the collector walks); a stale value is a bug of the owner of the root.
    ///
    /// A root holds the address of its cell outside the heap: when a [`Heap::evacuate`] follows, the cell's block is pinned.
    #[inline]
    pub fn value(&mut self, v: Value) {
        if let Some((_, p)) = v.as_pointer() {
            if self.heap.pinning {
                // SAFETY: as for `cell` below.
                unsafe { crate::heap::pin(p, self.src) };
            }
            self.cell(p);
        }
    }

    /// An edge of a cell: as [`Marker::value`], never pinned.
    #[inline]
    fn edge(&mut self, v: Value) {
        if let Some((_, p)) = v.as_pointer() {
            self.cell(p);
        }
    }

    /// Mark the prototype of a shape. The table of shapes holds its address, so it is pinned when a [`Heap::evacuate`] follows.
    #[inline]
    fn proto(&mut self, proto: NonNull<u8>) {
        if self.heap.pinning {
            // SAFETY: a prototype of a live shape is a live cell.
            unsafe { crate::heap::pin(proto, crate::heap::PIN_PROTO) };
        }
        self.cell(proto);
    }

    /// A register can hold a for-in shape root in place of a script value.
    pub(crate) fn register(&mut self, v: Value) {
        if let Some(id) = v.as_for_in_shape() {
            self.shape(id);
        } else {
            self.value(v);
        }
    }

    /// Keep a shape that no marked object may use yet: a shape that code or a native function holds before it makes the first object.
    /// Its prototype is marked, as for the first object of the shape. Another shape is freed by `Shapes::finish_marks`.
    pub fn shape(&mut self, id: ShapeId) {
        let h = self.shapes.header(id);
        if let Some(proto) = self.shapes.note_live(self.heap, h) {
            self.proto(proto);
        }
    }

    /// Mark each value of a slice.
    pub fn values(&mut self, vs: &[Value]) {
        for &v in vs {
            self.value(v);
        }
    }

    #[inline]
    fn cell(&mut self, p: NonNull<u8>) {
        // The mark bit first: a cell that is marked already is not read. So the bytes of a cell of a cold block are never read: its bit
        // stays set, and its edges are in the summary of the block (`Heap::arm`). A shared atom has a clear bit in a heap that no
        // collector writes, and its header says that it is shared.
        // SAFETY: `p` is a cell of this heap that is not free, or a shared atom (see `value`).
        let (w, bit) = unsafe { crate::heap::mark_word(p) };
        // SAFETY: the word is in the header of the block of `p`.
        if unsafe { *w } & bit != 0 {
            return;
        }
        // SAFETY: `p` is a cell: its first 8 bytes are its header.
        let h = unsafe { p.cast::<CellHeader>().read() };
        let leaf = matches!(h.layout(), Layout::OneByte | Layout::TwoByte | Layout::Blob);
        if leaf && h.flags() & FLAG_SHARED == FLAG_SHARED {
            return;
        }
        // SAFETY: as above; `p` is not a shared atom.
        unsafe { *w |= bit };
        self.marked += 1;
        if !leaf {
            self.work.push(p);
        }
    }

    /// Mark each cell that the work list holds, and what those cells name, until it is empty.
    fn drain(&mut self) {
        loop {
            while let Some(p) = self.work.pop() {
                self.trace(p);
            }
            // The work list is empty: scan one more slice of the last long record that waits.
            match self.big.pop() {
                Some((base, from, end)) => self.scan(base, from, end),
                None => break,
            }
        }
    }

    /// The typed trace of one cell: its layout says where its edges are ([`trace_cell`]).
    fn trace(&mut self, p: NonNull<u8>) {
        if !self.waiting.head.is_empty() {
            self.release(p);
        }
        // SAFETY: as in `cell`.
        let h = unsafe { p.cast::<CellHeader>().read() };
        trace_cell(self, p, h);
    }

    /// The edges of the cold blocks (`heap.rs`): their cells are marked already, and they are never read. Their summaries name what
    /// those cells point to outside the block.
    #[cold]
    fn cold_edges(&mut self) {
        let cold = self.heap.take_cold();
        for c in &cold {
            // The summary holds the addresses of these cells, so `value` pins them for an evacuation.
            self.src = crate::heap::PIN_COLD;
            c.cells.iter().for_each(|&p| self.value(Value::pointer(crate::value::Kind::Object, p)));
            c.shapes.iter().for_each(|&s| self.shape(s));
        }
        self.heap.put_cold(cold);
    }

    /// Mark the values `from..end` after `base`, at most [`SLICE`] of them, and keep the rest of the range for later. Each value that
    /// is a new cell goes on the work list, so a slice adds at most [`SLICE`] entries however long the record is.
    fn scan(&mut self, base: *mut Value, from: usize, end: usize) {
        let stop = end.min(from + SLICE);
        for i in from..stop {
            // SAFETY: the record has `end` values from `base`, and each is initialized.
            let v = unsafe { base.add(i).read() };
            self.edge(v);
        }
        if stop < end {
            self.big.push((base, stop, end));
            self.big_peak = self.big_peak.max(self.big.len());
        }
    }

    /// The stub weak table: the keys are not edges. Mark the value of each entry whose key is marked, and make the others wait.
    fn weak_table(&mut self, p: NonNull<u8>) {
        self.tables.push(p);
        let (len, entries) = table(p);
        for i in 0..len {
            // SAFETY: the table has `len` entries after its header, and each holds two values.
            let (k, v) = unsafe { (entries.add(2 * i).read(), entries.add(2 * i + 1).read()) };
            let Some((_, key)) = k.as_pointer() else { continue };
            // SAFETY: a key is a cell of this heap that is not free.
            if unsafe { self.heap.is_marked(key) } {
                self.edge(v);
            } else if v.as_pointer().is_some() {
                self.waiting.add(key, v);
                self.waited += 1;
            }
        }
        self.weak_peak = self.weak_peak.max(self.waiting.bytes() + self.tables.capacity() * 8);
    }

    /// `p` is traced: mark the values that waited for it as a key.
    fn release(&mut self, p: NonNull<u8>) {
        let Some(mut i) = self.waiting.head.remove(&p.as_ptr().addr()) else { return };
        while i != NONE {
            let (v, next) = self.waiting.nodes[i as usize];
            self.released += 1;
            self.edge(v);
            i = next;
        }
    }
}

/// Where the typed trace of one cell ([`trace_cell`]) sends what it finds. The marker marks it; the summary of a cold block records it
/// (`heap.rs`, [`Heap::arm`]). Both use the one trace, so a summary names the same edges that the marker follows.
pub(crate) trait Edges {
    fn shapes(&self) -> &Shapes;
    /// A cell that the traced cell names.
    fn cell(&mut self, p: NonNull<u8>);
    /// The traced object has header `h`: it uses its shape, and the shape's prototype.
    fn uses_shape(&mut self, h: CellHeader);
    /// A for-in shape root that a saved frame holds.
    fn shape(&mut self, id: ShapeId);
    /// The values `0..end` after `base`.
    fn values(&mut self, base: *mut Value, end: usize);
    /// A weak table: its keys are not edges.
    fn weak_table(&mut self, p: NonNull<u8>);
}

impl Edges for Marker<'_> {
    #[inline]
    fn shapes(&self) -> &Shapes {
        self.shapes
    }

    #[inline]
    fn cell(&mut self, p: NonNull<u8>) {
        Marker::cell(self, p);
    }

    #[inline]
    fn uses_shape(&mut self, h: CellHeader) {
        if let Some(proto) = self.shapes.note_live(self.heap, h) {
            self.proto(proto);
        }
    }

    #[inline]
    fn shape(&mut self, id: ShapeId) {
        Marker::shape(self, id);
    }

    #[inline]
    fn values(&mut self, base: *mut Value, end: usize) {
        self.scan(base, 0, end);
    }

    #[inline]
    fn weak_table(&mut self, p: NonNull<u8>) {
        Marker::weak_table(self, p);
    }
}

/// The typed trace of cell `p` with header `h`, by its layout (the module comment lists the layouts).
#[inline]
pub(crate) fn trace_cell<E: Edges>(e: &mut E, p: NonNull<u8>, h: CellHeader) {
    match h.layout() {
        // A leaf is marked and never pushed.
        Layout::OneByte | Layout::TwoByte | Layout::Blob => {}
        Layout::Rope | Layout::Indirect | Layout::View => {
            for c in Str::from_cell(p).children().into_iter().flatten() {
                e.cell(c.cell());
            }
        }
        // An object (`object.rs`): the words after its header are values, including the elements word and the pointer to the overflow
        // record, so those two are ordinary edges. Its shape keeps the prototype of the shape: a prototype that only a shape names
        // must live.
        Layout::Object | Layout::Indexed => {
            e.uses_shape(h);
            let n = object::words(h.layout(), e.shapes().of(h).inline());
            let words = p.as_ptr().wrapping_add(CellHeader::SIZE).cast::<Value>();
            for i in 0..n {
                // SAFETY: the cell has `n` value words after its header, and each holds a value (`Obj::new` fills them).
                let v = unsafe { words.add(i).read() };
                if let Some((_, c)) = v.as_pointer() {
                    e.cell(c);
                }
            }
        }
        // A record of values (`Slots` or `Elements`): its whole capacity.
        Layout::Slots | Layout::Elements => {
            let cap = h.cap() as usize;
            if h.layout() == Layout::Elements {
                e.values(p.as_ptr().wrapping_add(object::ELEMS_AT).cast(), cap);
            } else {
                let base = p.as_ptr().wrapping_add(object::SLOTS_AT).cast();
                if h.flags() & object::F_SAVED_REGS != 0 {
                    saved_shapes(e, base, cap);
                }
                e.values(base, cap);
            }
        }
        Layout::WeakTable => e.weak_table(p),
    }
}

#[cold]
fn saved_shapes<E: Edges>(e: &mut E, base: *mut Value, cap: usize) {
    for i in 0..cap {
        // SAFETY: the saved frame has `cap` initialized values.
        let v = unsafe { base.add(i).read() };
        if let Some(id) = v.as_for_in_shape() {
            e.shape(id);
        }
    }
}

/// Rewrite each pointer of the live cell `p` with header `h` to `fwd` of it ([`Heap::evacuate`]). The layouts are those of
/// [`trace_cell`]; the keys of a weak table are rewritten too.
pub(crate) fn fix_cell(shapes: &Shapes, p: NonNull<u8>, h: CellHeader, fwd: impl Fn(NonNull<u8>) -> NonNull<u8>) {
    let fix = |w: *mut Value| {
        // SAFETY: `w` is a value word of the cell (below).
        let v = unsafe { w.read() };
        if let Some((k, c)) = v.as_pointer() {
            let n = fwd(c);
            if n != c {
                // SAFETY: as above.
                unsafe { w.write(Value::pointer(k, n)) };
            }
        }
    };
    let (base, n): (*mut Value, usize) = match h.layout() {
        Layout::OneByte | Layout::TwoByte | Layout::Blob => return,
        Layout::Rope | Layout::Indirect | Layout::View => return Str::from_cell(p).fix_children(fwd),
        Layout::Object | Layout::Indexed => (p.as_ptr().wrapping_add(CellHeader::SIZE).cast(), object::words(h.layout(), shapes.of(h).inline())),
        Layout::Elements => (p.as_ptr().wrapping_add(object::ELEMS_AT).cast(), h.cap() as usize),
        Layout::Slots => (p.as_ptr().wrapping_add(object::SLOTS_AT).cast(), h.cap() as usize),
        Layout::WeakTable => {
            let (len, entries) = table(p);
            (entries, 2 * len)
        }
    };
    for i in 0..n {
        fix(base.wrapping_add(i));
    }
}

/// What [`Heap::arm`] keeps of a block: the cells and shapes that its live cells name outside it.
pub(crate) struct Summary {
    pub(crate) cells: Vec<NonNull<u8>>,
    pub(crate) shapes: Vec<ShapeId>,
}

struct Summarize<'a> {
    shapes: &'a Shapes,
    block: usize,
    out: Summary,
    weak: bool,
}

impl Edges for Summarize<'_> {
    fn shapes(&self) -> &Shapes {
        self.shapes
    }

    fn cell(&mut self, p: NonNull<u8>) {
        // A cell of the same block is live with it, and a shared atom is in no realm heap. The header of a cell of another cold block
        // is not read.
        if p.as_ptr().addr() & !(crate::heap::BLOCK - 1) == self.block || !crate::heap::in_cold_block(p) && is_shared(p) {
            return;
        }
        self.out.cells.push(p);
    }

    fn uses_shape(&mut self, h: CellHeader) {
        self.out.shapes.push(self.shapes.id_of(h));
    }

    fn shape(&mut self, id: ShapeId) {
        self.out.shapes.push(id);
    }

    fn values(&mut self, base: *mut Value, end: usize) {
        for i in 0..end {
            // SAFETY: the record has `end` values from `base`, and each is initialized.
            if let Some((_, p)) = unsafe { base.add(i).read() }.as_pointer() {
                self.cell(p);
            }
        }
    }

    fn weak_table(&mut self, _p: NonNull<u8>) {
        self.weak = true;
    }
}

/// True when a cell with header `h` may leave RAM ([`summarize`] refuses a block with a cell that may not): not a weak table (its keys
/// are weak edges), an atom or a symbol (tables outside the heap read them at each collection), a `WeakRef` or a `FinalizationRegistry`.
pub(crate) fn leaves_ram(h: CellHeader) -> bool {
    !match h.layout() {
        Layout::WeakTable => true,
        Layout::OneByte | Layout::TwoByte => h.flags() & (crate::string::FLAG_ATOM | crate::string::FLAG_SYMBOL) != 0,
        Layout::Object | Layout::Indexed => matches!((h.flags() & object::F_KIND) >> object::KIND_SHIFT, object::K_WEAKREF | object::K_FINREG),
        _ => false,
    }
}

/// The summary of the live cells `cells` of the block at `block`, with the trace of the marker ([`trace_cell`]). `None` when a cell may
/// not leave RAM: a weak table (its keys are weak edges), an atom or a symbol (tables outside the heap read them at each collection),
/// or a `WeakRef` or `FinalizationRegistry`.
pub(crate) fn summarize(shapes: &Shapes, block: NonNull<u8>, cells: impl Iterator<Item = NonNull<u8>>) -> Option<Summary> {
    let mut s = Summarize { shapes, block: block.as_ptr().addr(), out: Summary { cells: Vec::new(), shapes: Vec::new() }, weak: false };
    for p in cells {
        // SAFETY: `p` is a live cell: its first 8 bytes are its header.
        let h = unsafe { p.cast::<CellHeader>().read() };
        if !leaves_ram(h) {
            return None;
        }
        trace_cell(&mut s, p, h);
        if s.weak {
            return None;
        }
    }
    let Summary { cells, shapes } = &mut s.out;
    cells.sort_unstable();
    cells.dedup();
    cells.shrink_to_fit();
    shapes.sort_unstable_by_key(|s| s.raw());
    shapes.dedup();
    shapes.shrink_to_fit();
    Some(s.out)
}

/// The length and the first entry of a weak table.
fn table(p: NonNull<u8>) -> (usize, *mut Value) {
    // SAFETY: a weak table has its length after the header, and its entries after the length.
    let len = unsafe { p.as_ptr().wrapping_add(TABLE_LEN).cast::<u32>().read() } as usize;
    (len, p.as_ptr().wrapping_add(TABLE_ENTRIES).cast())
}

/// Collect the heap. `roots` marks every root; `atoms` and `shapes` are the tables of the same realm as `heap`. Nothing may
/// allocate in `heap` during the call. Cells that nothing marked are free afterwards (their sweep is lazy).
///
/// The caller keeps the invariant of the roots: each pointer in a root or a cell is a live cell of `heap` or a shared atom.
pub fn collect(heap: &mut Heap, shapes: &mut Shapes, atoms: &mut Atoms, roots: &mut impl Roots) -> Stats {
    heap.start_mark();
    let mut m = Marker { heap, shapes, work: Work::default(), waiting: Waiting::default(), tables: Vec::new(), big: Vec::new(), big_peak: 0, marked: 0, waited: 0, released: 0, weak_peak: 0, src: crate::heap::PIN_REALM };
    roots.walk(&mut m);
    if m.heap.has_cold() {
        m.cold_edges();
    }
    m.drain();
    let (mut traced, mut out) = (0, Vec::new());
    for round in 0.. {
        let n = roots.owners(&Live(m.heap, crate::heap::PIN_OWNER.into()), round, &mut out);
        if n == 0 {
            break;
        }
        traced += n as u64;
        m.src = crate::heap::PIN_HOST_TRACE;
        m.values(&out);
        out.clear();
        m.drain();
    }
    m.shapes.finish_marks(m.heap);
    let mut cleared = 0;
    for &t in &m.tables {
        let (len, entries) = table(t);
        for i in 0..len {
            // SAFETY: as in `weak_table`; the key of an entry that is a pointer is a cell that is not free yet.
            unsafe {
                if let Some((_, key)) = entries.add(2 * i).read().as_pointer() {
                    if !m.heap.is_marked(key) {
                        entries.add(2 * i).write(Value::UNDEFINED);
                        entries.add(2 * i + 1).write(Value::UNDEFINED);
                        cleared += 1;
                    } else if m.heap.pinning {
                        // A weak table hashes its keys by address (`weaktab.rs`).
                        crate::heap::pin(key, crate::heap::PIN_WEAK_KEY);
                    }
                }
            }
        }
    }
    let atoms_dropped = atoms.sweep(m.heap);
    roots.weak(&Live(m.heap, crate::heap::PIN_WEAK_HOLDER.into()));
    let Marker { heap, work, big_peak, marked, waited, released, weak_peak, .. } = m;
    heap.finish_mark();
    Stats { marked, live_bytes: heap.marked_bytes(), work_bytes: work.peak * CHUNK * std::mem::size_of::<NonNull<u8>>() + big_peak * std::mem::size_of::<(*mut Value, usize, usize)>(), weak_bytes: weak_peak, waited, released, cleared, atoms_dropped, owners: traced }
}

#[cfg(test)]
#[path = "gc_tests.rs"]
mod tests;
