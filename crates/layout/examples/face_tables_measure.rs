//! Cost of the web font shaper on a text: `face_tables_measure <font> <text> <setup|cold|warm> [wght]`.
//!
//! `base` reads the files, `setup` builds the instance and shapes one word, `cold` does that and lays out the text once, `warm` lays it out twice. Count the
//! instructions of each run with `perf stat -e instructions:u` and subtract: cold less setup is the first layout, warm less cold is
//! the repeat layout. Build with `RUSTFLAGS='--cfg count_alloc'` and the program also prints heap bytes (the counts then include the
//! counting allocator, so use another build for instructions).
#![allow(unexpected_cfgs)]

use bare_layout::face_tables::FaceTables;
use std::sync::Arc;

#[cfg(count_alloc)]
mod counting {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    pub static LIVE: AtomicUsize = AtomicUsize::new(0);
    pub static PEAK: AtomicUsize = AtomicUsize::new(0);
    pub struct Counting;
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, l: Layout) -> *mut u8 {
            let n = LIVE.fetch_add(l.size(), Relaxed) + l.size();
            PEAK.fetch_max(n, Relaxed);
            unsafe { System.alloc(l) }
        }
        unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
            LIVE.fetch_sub(l.size(), Relaxed);
            unsafe { System.dealloc(p, l) }
        }
        unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
            if n >= l.size() {
                let v = LIVE.fetch_add(n - l.size(), Relaxed) + n - l.size();
                PEAK.fetch_max(v, Relaxed);
            } else {
                LIVE.fetch_sub(l.size() - n, Relaxed);
            }
            unsafe { System.realloc(p, l, n) }
        }
    }
}
#[cfg(count_alloc)]
#[global_allocator]
static COUNTING: counting::Counting = counting::Counting;

fn live() -> usize {
    #[cfg(count_alloc)]
    return counting::LIVE.load(std::sync::atomic::Ordering::Relaxed);
    #[cfg(not(count_alloc))]
    0
}

/// The lines of the text and the byte range of each word. Made once, before the first run, so the runs count only the widths.
fn split(text: &str) -> Vec<(&str, Vec<(usize, usize)>)> {
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|line| {
            let base = line.as_ptr() as usize;
            (line, line.split_whitespace().map(|w| (w.as_ptr() as usize - base, w.as_ptr() as usize - base + w.len())).collect())
        })
        .collect()
}

/// One layout of the text: the width of every word, with the single spaces next to it, as `unit_width` takes them.
fn layout(f: &FaceTables, lines: &[(&str, Vec<(usize, usize)>)]) -> i64 {
    let mut total = 0;
    let space = f.units(f.shaped_width(" ")) as i64;
    for (line, spans) in lines {
        for (i, &(s, e)) in spans.iter().enumerate() {
            total += f.unit_width(line, s..e) as i64;
            if let Some(&(next, _)) = spans.get(i + 1) {
                total += space * line[e..next].chars().count() as i64;
            }
        }
    }
    total
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let bytes: Arc<[u8]> = std::fs::read(&a[1]).unwrap().into();
    let text = std::fs::read_to_string(&a[2]).unwrap();
    let coords: Vec<([u8; 4], f32)> = a.get(4).map(|w| vec![(*b"wght", w.parse().unwrap())]).unwrap_or_default();
    let lines = split(&text);
    let words: usize = lines.iter().map(|l| l.1.len()).sum();
    if a[3] == "base" {
        return;
    }
    let live0 = live();
    let f = FaceTables::new(bytes.clone(), &coords).unwrap();
    // The first word makes the lazy tables of the shaper, as a real first word does.
    f.shaped_width("Hello");
    let setup_heap = live() - live0 - bytes.len().min(live() - live0);
    let passes = match a[3].as_str() {
        "setup" => 0,
        "cold" => 1,
        _ => 2,
    };
    let mut total = 0;
    for _ in 0..passes {
        total += layout(&f, &lines);
    }
    eprintln!(
        "words={words} total={total} letters={} space_kern={} table_bytes={} heap_after_setup={setup_heap} heap_after_run={} font_bytes={}",
        f.table_letters(),
        f.space_kern(),
        f.heap_bytes(),
        live() - live0,
        bytes.len()
    );
}
