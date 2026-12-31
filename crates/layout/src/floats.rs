//! Floats: boxes with `float: left` or `float: right` (CSS 2.1, section 9.5). A float leaves the normal flow: it goes to
//! the left or the right edge of its containing block, and the lines next to it get shorter, so text flows around it.
//! Blocks do not move for a float: only their lines do. A block that makes its own block formatting context (BFC), like
//! an inline-block or a float, does not let floats from outside in: its content has its own floats.
//!
//! `Floats` is the "exclusion space" of one BFC: the margin boxes of the floats that are placed so far, in the
//! coordinates of the BFC (from the top-left of its root's border box). Layout asks it two questions:
//! - `band`: how much room is left between the floats, at this height? A line or a BFC root goes there.
//! - `place`: where does a new float go?
//!
//! The rules of `place` (CSS 2.1, 9.5.1), for a left float (a right float is the mirror):
//! - It is as high as it can go, but not higher than the line or block where it is in the source, and not higher than
//!   a float placed before it.
//! - It is as far left as it can go: against the containing block's edge, or against a left float before it.
//! - If it does not fit next to the floats at that height, it goes down, to the bottom of the next float that ends.
//!
//! How the real engines keep floats: Firefox keeps a list of the floats of a BFC (`nsFloatManager`) and walks it for each
//! question. That costs the number of floats for each line: 20,000 floats with a paragraph each took 840 ms here, and
//! 200,000 took more than 20 s. Chrome (LayoutNG) keeps an `NGExclusionSpace`: "shelves" that it updates when a float
//! is added, so that a question costs about the number of shelves.
//!
//! Our choice is close to Chrome's. A question never needs the floats themselves, only the free room at each height:
//! a step function of `y`. `Floats` keeps it as a sorted list of `Step`s: from its `y` down to the next step, the room
//! is `l..r`. A question is a binary search and a look at the steps that the box covers. A new float splits at most
//! two steps and narrows the steps that it covers. A float never goes higher than the one before it, so the splits are
//! near the end of the list, and the copy that an insert in a `Vec` makes is short. 200,000 floats with a paragraph each:
//! 213 ms (`docs/internal/resources.md`).
//!
//! Comments compare Rust with JavaScript, because you know JS.

/// A rounding margin: sums of `f32` are not exact.
const EPS: f32 = 0.01;

/// The free room from `y` down to the next step: `l` is the right edge of the left floats there, `r` is the left edge
/// of the right floats. With no float, they are -infinity and +infinity.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Step {
    y: f32,
    l: f32,
    r: f32,
}

/// The floats of one block formatting context. `Default` is empty: a new BFC starts with no floats.
#[derive(Debug)]
pub struct Floats {
    /// Sorted by `y`. The first step starts at -infinity, so every `y` is in one step.
    steps: Vec<Step>,
    /// The top of the last float. A new float may not go higher (rule 6 of CSS 2.1, 9.5.1).
    last_top: f32,
    /// The bottom of the lowest left float and right float, for `clear`.
    bottom_left: Option<f32>,
    bottom_right: Option<f32>,
    /// The same as `steps`, but for lines, once a float has a `shape-outside`.
    lines: Option<Box<Vec<Step>>>,
    /// How many floats there are, and how many questions were about a place above the bottom of the lowest one (`mark`).
    count: u32,
    met: std::cell::Cell<u32>,
}

impl Default for Floats {
    fn default() -> Floats {
        Floats { steps: Vec::new(), last_top: f32::NEG_INFINITY, bottom_left: None, bottom_right: None, lines: None, count: 0, met: std::cell::Cell::new(0) }
    }
}

/// The index of the step that holds `y`.
fn at(steps: &[Step], y: f32) -> usize {
    // `partition_point`: the number of steps that start at or above `y` (a binary search). The last of them holds `y`.
    steps.partition_point(|s| s.y <= y).saturating_sub(1)
}

/// The room inside `left..right` in the steps that a box from `y` to `y + h` covers. A box with no height still meets a float that starts at its `y`.
fn band(steps: &[Step], y: f32, h: f32, left: f32, right: f32) -> (f32, f32) {
    let end = y + h.max(EPS);
    let (mut l, mut r) = (left, right);
    for s in steps[at(steps, y)..].iter().take_while(|s| s.y < end) {
        l = l.max(s.l);
        r = r.min(s.r);
    }
    (l, r.max(l))
}

/// Make a step start at `y`, and give its index.
fn split(steps: &mut Vec<Step>, y: f32) -> usize {
    let i = at(steps, y);
    if steps[i].y == y {
        return i;
    }
    let step = Step { y, ..steps[i] };
    steps.insert(i + 1, step);
    i + 1
}

/// A float takes the room up to `x` (a left one) or from `x` (a right one), between `from` and `to`.
fn narrow(steps: &mut Vec<Step>, is_left: bool, from: f32, to: f32, x: f32) {
    let (from, to) = (split(steps, from), split(steps, to));
    for s in &mut steps[from..to] {
        if is_left {
            s.l = s.l.max(x);
        } else {
            s.r = s.r.min(x);
        }
    }
}

impl Floats {
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    /// Are all floats above `y`? Then a box from `y` down is laid out as with no float.
    #[inline]
    pub fn past(&self, y: f32) -> bool {
        self.steps.is_empty() || self.past_all(y)
    }

    fn past_all(&self, y: f32) -> bool {
        let past = self.bottom().is_none_or(|b| b <= y);
        if !past {
            self.met.set(self.met.get().wrapping_add(1));
        }
        past
    }

    /// The same mark before and after the layout of a block: it placed no float, and no float was next to it.
    pub fn mark(&self) -> (u32, u32) {
        (self.count, self.met.get())
    }

    /// `band` for a line: it goes around the shapes of the floats, and not around their boxes.
    pub fn line_band(&self, y: f32, h: f32, left: f32, right: f32) -> (f32, f32) {
        band(self.lines.as_deref().unwrap_or(&self.steps), y, h, left, right)
    }

    /// `next_bottom` for a line.
    pub fn next_line(&self, y: f32) -> Option<f32> {
        let steps = self.lines.as_deref().unwrap_or(&self.steps);
        steps.get(at(steps, y) + 1).map(|s| s.y)
    }

    /// The room between the floats for a box from `y` to `y + h`, inside the edges `left..right`: (left, right) of the
    /// free part. With no float there, it is `(left, right)`.
    pub fn band(&self, y: f32, h: f32, left: f32, right: f32) -> (f32, f32) {
        band(&self.steps, y, h, left, right)
    }

    /// The first place below `y` where the room for a box from `y` to `y + h` can get wider: the end of the first step it
    /// covers. (It can be the top of a float, where the room gets narrower. The caller asks again from there, and finds
    /// the same place as if it went to the next bottom of a float at once: no float that covers the box ends before it.)
    /// `None` if no step ends below `y`.
    pub fn next_bottom(&self, y: f32, _h: f32) -> Option<f32> {
        self.steps.get(at(&self.steps, y) + 1).map(|s| s.y)
    }

    /// The bottom of the lowest float on the given sides: where a box with `clear` starts. `None` if there is none.
    pub fn clear(&self, left: bool, right: bool) -> Option<f32> {
        let l = self.bottom_left.filter(|_| left);
        let r = self.bottom_right.filter(|_| right);
        l.into_iter().chain(r).reduce(f32::max)
    }

    /// Place a float with a margin box of `w` by `h`, not higher than `y`, inside the edges `left..right`. Gives the
    /// top-left corner of its margin box.
    pub fn place(&mut self, is_left: bool, w: f32, h: f32, y: f32, left: f32, right: f32) -> (f32, f32) {
        self.place_shaped(is_left, w, h, y, left, right, None)
    }

    /// `place` for a float with a `shape-outside`.
    #[allow(clippy::too_many_arguments)]
    pub fn place_shaped(&mut self, is_left: bool, w: f32, h: f32, y: f32, left: f32, right: f32, shape: Option<&crate::shape_outside::Rows>) -> (f32, f32) {
        let mut y = y.max(self.last_top);
        let (l, r) = loop {
            let (l, r) = self.band(y, h, left, right);
            if r - l >= w - EPS || (l, r) == (left, right) {
                // It fits, or no float is in the way: a float wider than its containing block sticks out.
                break (l, r);
            }
            match self.next_bottom(y, h) {
                Some(next) => y = next,
                None => break (l, r),
            }
        };
        let x = if is_left { l } else { r - w };
        if self.steps.is_empty() {
            self.steps.push(Step { y: f32::NEG_INFINITY, l: f32::NEG_INFINITY, r: f32::INFINITY });
        }
        // A margin box can have a negative height (negative margins): then it takes no room.
        if shape.is_some() && self.lines.is_none() {
            self.lines = Some(Box::new(self.steps.clone()));
        }
        narrow(&mut self.steps, is_left, y, y + h.max(0.0), if is_left { x + w } else { x });
        if let Some(lines) = &mut self.lines {
            match shape {
                None => narrow(lines, is_left, y, y + h.max(0.0), if is_left { x + w } else { x }),
                Some(rows) => {
                    for (k, &(a, b)) in rows.ends.iter().enumerate().filter(|(_, e)| e.0 < e.1) {
                        let top = y + k as f32 * rows.step;
                        narrow(lines, is_left, top, (top + rows.step).min(y + h.max(0.0)), if is_left { x + b } else { x + a });
                    }
                }
            }
        }
        self.count = self.count.wrapping_add(1);
        let side = if is_left { &mut self.bottom_left } else { &mut self.bottom_right };
        *side = Some(side.map_or(y + h, |b| b.max(y + h)));
        self.last_top = y;
        (x, y)
    }

    /// The bottom of the lowest float. A BFC root with `height: auto` grows to contain its floats (CSS 2.1, 10.6.7).
    pub fn bottom(&self) -> Option<f32> {
        self.clear(true, true)
    }
}

#[cfg(test)]
mod tests {
    use super::Floats;

    #[test]
    fn floats_go_to_the_edges_and_stack() {
        let mut f = Floats::default();
        assert_eq!(f.place(true, 100.0, 50.0, 0.0, 0.0, 500.0), (0.0, 0.0));
        assert_eq!(f.place(true, 100.0, 20.0, 0.0, 0.0, 500.0), (100.0, 0.0));
        assert_eq!(f.place(false, 100.0, 80.0, 0.0, 0.0, 500.0), (400.0, 0.0));
        // The room left at the top: 200 to 400. Below the second float (20), 100 to 400. Below all, everything.
        assert_eq!(f.band(0.0, 10.0, 0.0, 500.0), (200.0, 400.0));
        assert_eq!(f.band(30.0, 10.0, 0.0, 500.0), (100.0, 400.0));
        assert_eq!(f.band(80.0, 10.0, 0.0, 500.0), (0.0, 500.0));
        assert_eq!(f.clear(true, false), Some(50.0));
        assert_eq!(f.clear(false, true), Some(80.0));
        assert_eq!(f.bottom(), Some(80.0));
    }

    #[test]
    fn a_float_that_does_not_fit_goes_down() {
        let mut f = Floats::default();
        f.place(true, 300.0, 50.0, 0.0, 0.0, 500.0);
        f.place(true, 100.0, 30.0, 0.0, 0.0, 500.0);
        // 150 does not fit next to 400 at the top. At 30 the second float ends, and there are 200 next to the first.
        assert_eq!(f.place(true, 150.0, 10.0, 0.0, 0.0, 500.0), (300.0, 30.0));
        // Not higher than the float before it, even if there is room above.
        assert_eq!(f.place(false, 10.0, 10.0, 0.0, 0.0, 500.0), (490.0, 30.0));
        // 400 fits nowhere next to them: it goes below all of them.
        assert_eq!(f.place(true, 400.0, 10.0, 0.0, 0.0, 500.0), (0.0, 50.0));
    }

    #[test]
    fn a_float_wider_than_its_block_sticks_out() {
        let mut f = Floats::default();
        // A right float keeps its right edge on the right edge of the block, and sticks out on the left (as in Chrome).
        assert_eq!(f.place(false, 600.0, 10.0, 5.0, 0.0, 500.0), (-100.0, 5.0));
    }

    #[test]
    fn a_float_with_a_negative_height_takes_no_room() {
        // Found by the fuzzer: `margin-bottom: -50px` on a float 20 tall makes its margin box -30 tall.
        let mut f = Floats::default();
        // A step already starts at -30, where this float ends: the end of its range came before its start.
        f.place(false, 10.0, 10.0, -40.0, 0.0, 500.0);
        f.place(true, 10.0, -30.0, 0.0, 0.0, 500.0);
        assert_eq!(f.band(0.0, 10.0, 0.0, 500.0), (0.0, 500.0));
        assert_eq!(f.clear(true, false), Some(-30.0));
    }

    #[test]
    fn a_float_may_go_above_zero() {
        // Negative margins can put content, and so a float, above the top of the BFC.
        let mut f = Floats::default();
        assert_eq!(f.place(true, 10.0, 10.0, -20.0, 0.0, 500.0), (0.0, -20.0));
        assert_eq!(f.band(-15.0, 1.0, 0.0, 500.0), (10.0, 500.0));
        assert_eq!(f.band(-10.0, 1.0, 0.0, 500.0), (0.0, 500.0));
    }
}
