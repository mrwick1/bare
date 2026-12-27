//! The points of a TrueType glyph that are in the font file and on the outline.
//!
//! `ab_glyph` gives the curves. It does not say if the end of a curve is a point of the file or the implied one, halfway between
//! two control points. Chrome rounds the two in different ways, so `glyphs::fill` asks here. Each read is checked: a broken
//! file gives fewer points.

fn u16_at(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(d.get(at..at + 2)?.try_into().ok()?))
}
fn i16_at(d: &[u8], at: usize) -> Option<i16> {
    u16_at(d, at).map(|v| v as i16)
}
fn u32_at(d: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_be_bytes(d.get(at..at + 4)?.try_into().ok()?) as usize)
}

/// A table of the face `face`. Its number counts only in a collection (`ttcf`).
fn table<'a>(d: &'a [u8], face: u32, tag: &[u8; 4]) -> Option<&'a [u8]> {
    let dir = if d.get(..4)? == b"ttcf" { u32_at(d, 12 + face as usize * 4)? } else { 0 };
    let at = d.get(dir + 12..)?.chunks_exact(16).take(u16_at(d, dir + 4)? as usize).find(|r| &r[..4] == tag)?;
    d.get(u32_at(at, 8)?..)
}

/// Where a part of a glyph is: in font units, and in 1/64 px. Chrome rounds each step on its own, and the points of the part before it moves them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Part {
    pub at: (i32, i32),
    pub moved: (f32, f32),
}

/// Add the points of the glyph `id` that are on the outline, in font units, each with the `part` that it is in. `k`: 1/64 px for a font unit.
pub fn real_points(font: &[u8], face: u32, id: u16, k: f32, part: Part, depth: u8, out: &mut Vec<((i32, i32), Part)>) -> Option<()> {
    let (loca, id) = (table(font, face, b"loca")?, id as usize);
    let (from, to) = if u16_at(table(font, face, b"head")?, 50)? == 0 {
        (u16_at(loca, id * 2)? as usize * 2, u16_at(loca, id * 2 + 2)? as usize * 2)
    } else {
        (u32_at(loca, id * 4)?, u32_at(loca, id * 4 + 4)?)
    };
    let g = table(font, face, b"glyf")?.get(from..to)?;
    let contours = i16_at(g, 0)?;
    let mut at = 10;
    if contours < 0 {
        loop {
            let (flags, glyph) = (u16_at(g, at)?, u16_at(g, at + 2)?);
            let words = flags & 1 != 0;
            let (x, y) = if words { (i16_at(g, at + 4)?, i16_at(g, at + 6)?) } else { (*g.get(at + 4)? as i8 as i16, *g.get(at + 5)? as i8 as i16) };
            // Not a part that is placed by point numbers (bit 1 is 0) or that is scaled (bits 3, 6 and 7).
            if flags & 2 != 0 && flags & 0xc8 == 0 && depth < 4 {
                let part = Part { at: (part.at.0 + x as i32, part.at.1 + y as i32), moved: (part.moved.0 + (x as f32 * k).round(), part.moved.1 + (y as f32 * k).round()) };
                real_points(font, face, glyph, k, part, depth + 1, out);
            }
            if flags & 0x20 == 0 {
                return Some(());
            }
            at += if words { 8 } else { 6 };
            at += if flags & 8 != 0 { 2 } else if flags & 0x40 != 0 { 4 } else if flags & 0x80 != 0 { 8 } else { 0 };
        }
    }
    at += contours as usize * 2;
    let count = u16_at(g, at.checked_sub(2).filter(|&a| a >= 10)?)? as usize + 1;
    at += 2 + u16_at(g, at)? as usize;
    let mut flags = Vec::with_capacity(count.min(g.len()));
    while flags.len() < count {
        let f = *g.get(at)?;
        at += 1;
        let mut n = 1;
        if f & 8 != 0 {
            n += *g.get(at)? as usize;
            at += 1;
        }
        flags.extend(std::iter::repeat_n(f, n.min(count - flags.len())));
    }
    // All x steps, then all y steps: a byte with its sign in the flags, or two bytes, or no step.
    let mut steps = |short: u8, same: u8, mut v: i32| {
        flags.iter().map(|&f| {
            if f & short != 0 {
                let d = *g.get(at)? as i32;
                at += 1;
                v += if f & same != 0 { d } else { -d };
            } else if f & same == 0 {
                v += i16_at(g, at)? as i32;
                at += 2;
            }
            Some(v)
        }).collect::<Option<Vec<_>>>()
    };
    let (xs, ys) = (steps(2, 16, part.at.0)?, steps(4, 32, part.at.1)?);
    out.extend(flags.iter().zip(xs.into_iter().zip(ys)).filter(|(f, _)| **f & 1 != 0).map(|(_, p)| (p, part)));
    Some(())
}
