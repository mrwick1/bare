//! The color profile of a picture (ICC, or `gAMA` and `cHRM` of a PNG): its colors go to sRGB, with the numbers of Chrome (Skia).
//!
//! A profile here has a curve for each channel and a matrix to XYZ, as almost all pictures of the web. A profile with a table of colors
//! (`A2B0`) changes nothing, as in Chrome. Most profiles are sRGB: those cost a test of a few colors and no work for each pixel.

#![allow(clippy::excessive_precision, reason = "the digits of Skia")]

use std::sync::OnceLock;

/// The 3 by 3 matrix of a gamut: `[row][column]`, from linear red, green and blue to XYZ of the white D50.
type Matrix = [[f32; 3]; 3];

/// sRGB to XYZ D50, as the fixed-point numbers of its ICC profile.
const SRGB: Matrix = [[0.436065674, 0.385147095, 0.143066406], [0.222488403, 0.716873169, 0.060607910], [0.013916016, 0.097076416, 0.714096069]];

/// `y = (a x + b)^g + e`, and `c x + f` below `d`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Curve {
    g: f32,
    a: f32,
    b: f32,
    c: f32,
    d: f32,
    e: f32,
    f: f32,
}

/// The light of the 256 values of a channel.
type Light = [f32; 256];

const BINS: usize = 4096;

/// What the 256 values of a channel add to the light of red, green and blue. The fourth number is 0: four numbers are one step for the machine.
type Adds = [[f64; 4]; 256];

/// How to change the colors of a picture.
pub struct Profile {
    adds: Box<[Adds; 3]>,
    levels: &'static Levels,
}

/// From light to the 256 values of sRGB.
pub(crate) struct Levels {
    /// The least light of each of the 255 values above 0, then a number that no light has.
    pub(crate) steps: [f32; 256],
    /// The value of the least light that `bin` puts in each bin. The values are more than a bin apart, so the value of a light is this one or
    /// the next one. Only the first `BINS + 1` are in use: with this size, no index needs a check.
    start: [u8; 2 * BINS],
}

fn fma(a: f32, b: f32, c: f32) -> f32 {
    (f64::from(a) * f64::from(b) + f64::from(c)) as f32
}

/// `x^y` as the raster pipeline of Skia makes it (`approx_powf`): close, and the same on each machine.
fn pow(x: f32, y: f32) -> f32 {
    if x == 0.0 || x == 1.0 {
        return x;
    }
    let bits = x.to_bits();
    let e = bits as f32 * (1.0 / 8_388_608.0);
    let m = f32::from_bits(bits & 0x007f_ffff | 0x3f00_0000);
    let log = fma(-m, 1.498030302, e - 124.225514990) - 1.725879990 / (0.3520887068 + m);
    let x = log * y;
    let f = x - x.floor();
    let v = fma(-f, 1.490129070, x + 121.274057500) + 27.728023300 / (4.84252568 - f);
    f32::from_bits((v * 8_388_608.0).clamp(0.0, 2_139_095_040.0).round_ties_even() as u32)
}

impl Curve {
    const SRGB: Curve = Curve { g: 2.4, a: 1.0 / 1.055, b: 0.055 / 1.055, c: 1.0 / 12.92, d: 0.04045, e: 0.0, f: 0.0 };
    /// From light to a value of sRGB: `skcms_sRGB_Inverse_TransferFunction`.
    const ENCODE: Curve = Curve { g: 0.416666657, a: 1.137282610, b: 0.0, c: 12.920000076, d: 0.003130805, e: -0.0549697876, f: 0.0 };
    const GAMMA: Curve = Curve { g: 1.0, a: 1.0, b: 0.0, c: 0.0, d: 0.0, e: 0.0, f: 0.0 };

    /// The curve that is meant: a file rounds the numbers of sRGB, of no gamma and of the gamma 2.2.
    fn meant(self) -> Curve {
        let list = |c: &Curve| [c.g, c.a, c.b, c.c, c.d, c.e, c.f];
        let own = list(&self);
        [Curve::SRGB, Curve::GAMMA, Curve { g: 2.2, ..Curve::GAMMA }].into_iter().find(|c| list(c).iter().zip(own).all(|(x, y)| (x - y).abs() < 0.001)).unwrap_or(self)
    }

    fn at(&self, x: f32) -> f32 {
        if *self == Curve::GAMMA {
            return x;
        }
        if x <= self.d { fma(self.c, x, self.f) } else { pow(fma(self.a, x, self.b), self.g) + self.e }
    }
}

fn times(a: &Matrix, b: &Matrix) -> Matrix {
    std::array::from_fn(|r| std::array::from_fn(|c| (0..3).map(|k| f64::from(a[r][k]) * f64::from(b[k][c])).sum::<f64>() as f32))
}

fn inverse(m: &Matrix) -> Option<Matrix> {
    let m = m.map(|r| r.map(f64::from));
    let minor = |r: usize, c: usize| {
        let (r1, r2, c1, c2) = ((r + 1) % 3, (r + 2) % 3, (c + 1) % 3, (c + 2) % 3);
        m[r1][c1] * m[r2][c2] - m[r1][c2] * m[r2][c1]
    };
    let det: f64 = (0..3).map(|c| m[0][c] * minor(0, c)).sum();
    let out: Matrix = std::array::from_fn(|r| std::array::from_fn(|c| (minor(c, r) / det) as f32));
    out.iter().flatten().all(|v| v.is_finite()).then_some(out)
}

/// The curves and the gamut of a picture.
struct Space {
    light: [Light; 3],
    gamut: Matrix,
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn fixed(b: &[u8], at: usize) -> Option<f32> {
    be32(b, at).map(|v| v as i32 as f32 * (1.0 / 65536.0))
}

/// The light of each value of a `curv` or a `para` tag.
fn curve(b: &[u8]) -> Option<Light> {
    let of = |c: Curve| -> Light {
        let c = c.meant();
        std::array::from_fn(|i| c.at(i as f32 * (1.0 / 255.0)))
    };
    match b.get(..4)? {
        b"para" => {
            let kind = u16::from_be_bytes([*b.get(8)?, *b.get(9)?]);
            let p = |i: usize| fixed(b, 12 + 4 * i);
            let mut c = Curve { g: p(0)?, ..Curve::GAMMA };
            if kind > 0 {
                (c.a, c.b) = (p(1)?, p(2)?);
            }
            match kind {
                0 => {}
                1 => c.d = -c.b / c.a,
                2 => (c.d, c.e, c.f) = (-c.b / c.a, p(3)?, p(3)?),
                3 => (c.c, c.d) = (p(3)?, p(4)?),
                4 => (c.c, c.d, c.e, c.f) = (p(3)?, p(4)?, p(5)?, p(6)?),
                _ => return None,
            }
            let sane = [c.g, c.a, c.b, c.c, c.d, c.e, c.f].iter().all(|v| v.is_finite()) && c.a >= 0.0 && c.c >= 0.0 && c.d >= 0.0 && c.g >= 0.0 && c.a * c.d + c.b >= 0.0;
            sane.then(|| of(c))
        }
        b"curv" => {
            let n = be32(b, 8)? as usize;
            let table = b.get(12..12usize.checked_add(n.checked_mul(2)?)?)?;
            let v = |i: usize| f32::from(u16::from_be_bytes([table[2 * i], table[2 * i + 1]]));
            match n {
                0 => Some(of(Curve::GAMMA)),
                1 => Some(of(Curve { g: v(0) * (1.0 / 256.0), ..Curve::GAMMA })),
                _ => Some(std::array::from_fn(|i| {
                    let x = i as f32 * (1.0 / 255.0) * (n - 1) as f32;
                    let (lo, hi) = (x as usize, (x.ceil() as usize).min(n - 1));
                    let (l, h) = (v(lo) * (1.0 / 65535.0), v(hi) * (1.0 / 65535.0));
                    l + (h - l) * (x - lo as f32)
                })),
            }
        }
        _ => None,
    }
}

impl Space {
    /// From an ICC profile.
    fn icc(b: &[u8]) -> Option<Space> {
        if b.get(36..40)? != b"acsp" || b.get(20..24)? != b"XYZ " {
            return None;
        }
        let tag = |name: &[u8; 4]| {
            let n = be32(b, 128)?.min(1000) as usize;
            let entry = b.get(132..)?.chunks_exact(12).take(n).find(|t| &t[..4] == name)?;
            let (at, len) = (be32(entry, 4)? as usize, be32(entry, 8)? as usize);
            b.get(at..at.checked_add(len)?)
        };
        // The tables win over the curves.
        if tag(b"A2B0").is_some() || tag(b"A2B1").is_some() {
            return None;
        }
        match b.get(16..20)? {
            b"GRAY" => {
                let light = curve(tag(b"kTRC")?)?;
                Some(Space { light: [light; 3], gamut: SRGB })
            }
            b"RGB " => {
                let xyz = |name| {
                    let t = tag(name).filter(|t| t.starts_with(b"XYZ "))?;
                    Some([fixed(t, 8)?, fixed(t, 12)?, fixed(t, 16)?])
                };
                let (r, g, b) = (xyz(b"rXYZ")?, xyz(b"gXYZ")?, xyz(b"bXYZ")?);
                let light = [curve(tag(b"rTRC")?)?, curve(tag(b"gTRC")?)?, curve(tag(b"bTRC")?)?];
                Some(Space { light, gamut: std::array::from_fn(|i| [r[i], g[i], b[i]]) })
            }
            _ => None,
        }
    }

    /// From the `gAMA` and `cHRM` of a PNG. `points`: the x and y of the white, the red, the green and the blue.
    fn png(gamma: f32, points: Option<[(f32, f32); 4]>) -> Option<Space> {
        if gamma <= 0.0 {
            return None;
        }
        let c = Curve { g: 1.0 / gamma, ..Curve::GAMMA }.meant();
        let gamut = points.map_or(Some(SRGB), Space::gamut)?;
        Some(Space { light: [std::array::from_fn(|i| c.at(i as f32 * (1.0 / 255.0))); 3], gamut })
    }

    /// The matrix of a white, a red, a green and a blue.
    fn gamut(points: [(f32, f32); 4]) -> Option<Matrix> {
        if points.iter().any(|p| p.1 <= 0.0) {
            return None;
        }
        let xyz = |(x, y): (f32, f32)| [x / y, 1.0, (1.0 - x - y) / y];
        let [w, r, g, b] = points.map(xyz);
        let own: Matrix = std::array::from_fn(|i| [r[i], g[i], b[i]]);
        let by = |m: &Matrix, v: [f32; 3]| -> [f32; 3] { std::array::from_fn(|i| m[i][0] * v[0] + m[i][1] * v[1] + m[i][2] * v[2]) };
        let k = by(&inverse(&own)?, w);
        let own: Matrix = std::array::from_fn(|i| std::array::from_fn(|c| own[i][c] * k[c]));
        // From the white of the picture to D50 (Bradford).
        let cone: Matrix = [[0.8951, 0.2664, -0.1614], [-0.7502, 1.7135, 0.0367], [0.0389, -0.0685, 1.0296]];
        let (from, to) = (by(&cone, w), by(&cone, [0.96422, 1.0, 0.82521]));
        let scale: Matrix = std::array::from_fn(|i| std::array::from_fn(|c| if i == c { to[i] / from[i] } else { 0.0 }));
        let adapt = times(&inverse(&cone)?, &times(&scale, &cone));
        Some(times(&adapt, &own))
    }
}

static LEVELS: OnceLock<Levels> = OnceLock::new();

impl Levels {
    #[cold]
    pub(crate) fn new() -> Levels {
        let level = |v: f32| (Curve::ENCODE.at(v.max(0.0)).clamp(0.0, 1.0) * 255.0).round_ties_even() as usize;
        let mut from = 0u32;
        let steps: [f32; 256] = std::array::from_fn(|i| {
            if i == 255 {
                return f32::INFINITY;
            }
            // The least number that gives `i + 1`: the numbers from 0 to 1 are in the order of their bits.
            let (mut lo, mut hi) = (from, 1.0f32.to_bits());
            while lo < hi {
                let mid = lo + (hi - lo) / 2;
                if level(f32::from_bits(mid)) > i { hi = mid } else { lo = mid + 1 }
            }
            from = lo;
            f32::from_bits(lo)
        });
        let start = std::array::from_fn(|i| steps.partition_point(|&s| s <= (i as f32 - 0.5) / BINS as f32) as u8);
        Levels { steps, start }
    }

    /// The number `light * BINS`, to the nearest one, for a light from 0 to 1. A cast from `f32` costs more: it tests for all other numbers.
    fn bin(light: f32) -> usize {
        // From 2048 to 4096, the last bit of an `f32` is `1 / 4096`.
        (light + 2048.0).to_bits() as usize % (2 * BINS)
    }

    /// The values of sRGB for lights.
    pub(crate) fn of(&self, light: [f32; 4]) -> [u32; 4] {
        let light = light.map(|v| v.clamp(0.0, 1.0));
        let low = light.map(Levels::bin).map(|i| self.start[i]);
        std::array::from_fn(|k| u32::from(low[k]) + u32::from(self.steps[usize::from(low[k])] <= light[k]))
    }
}

impl Profile {
    fn new(s: &Space) -> Option<Profile> {
        // Most profiles are sRGB with other digits: no color moves by half a level.
        let near = |a: f32, b: f32, by: f32| (a - b).abs() < by;
        let own = |light: &Light| light.iter().enumerate().all(|(i, &v)| near(v, Curve::SRGB.at(i as f32 * (1.0 / 255.0)), 1.0e-4));
        if s.gamut.iter().flatten().zip(SRGB.iter().flatten()).all(|(&a, &b)| near(a, b, 5.0e-4)) && s.light.iter().all(own) {
            return None;
        }
        let matrix = times(&inverse(&SRGB)?, &s.gamut);
        // The sum of Skia is `fma(r, m0, fma(g, m1, b * m2))`: the last product is cut to an `f32` first.
        let mut adds = Box::new([[[0.0; 4]; 256]; 3]);
        for (c, table) in adds.iter_mut().enumerate() {
            for (add, &light) in table.iter_mut().zip(&s.light[c]) {
                for (to, m) in add.iter_mut().zip(&matrix) {
                    *to = if c == 2 { f64::from(light * m[2]) } else { f64::from(light) * f64::from(m[c]) };
                }
            }
        }
        let p = Profile { adds, levels: LEVELS.get_or_init(Levels::new) };
        // sRGB itself, or so close that nobody sees it: the picture stays as it is.
        let test = (0..252u32).map(|i| (i * 7 + 13) % 256 << 16 | (i * 31 + 5) % 256 << 8 | (i * 101 + 89) % 256);
        let far = test.chain((0..256).map(|i| i * 0x01_0101)).any(|c| {
            let d = p.of(c);
            [16, 8, 0].iter().any(|&k| (d >> k & 255).abs_diff(c >> k & 255) > 1)
        });
        far.then_some(p)
    }

    pub fn icc(b: &[u8]) -> Option<Profile> {
        Profile::new(&Space::icc(b)?)
    }

    pub fn png(gamma: f32, points: Option<[(f32, f32); 4]>) -> Option<Profile> {
        Profile::new(&Space::png(gamma, points)?)
    }

    /// One color. The alpha stays.
    fn of(&self, p: u32) -> u32 {
        let [r, g, b] = [16, 8, 0].map(|k| (p >> k & 255) as usize);
        let (r, g, b) = (&self.adds[0][r], &self.adds[1][g], &self.adds[2][b]);
        let low: [f32; 4] = std::array::from_fn(|i| (g[i] + b[i]) as f32);
        let sum: [f32; 4] = std::array::from_fn(|i| (r[i] + f64::from(low[i])) as f32);
        let [r, g, b, _] = self.levels.of(sum);
        p & 0xff00_0000 | r << 16 | g << 8 | b
    }

    pub fn apply(&self, pixels: &mut [u32]) {
        // Pictures have runs of one color.
        let mut last = (0, self.of(0));
        for p in pixels {
            if *p != last.0 {
                last = (*p, self.of(*p));
            }
            *p = last.1;
        }
    }
}

/// The ICC profile of a JPEG: the parts in its `APP2` segments, in their order.
pub fn of_jpeg(b: &[u8]) -> Option<Vec<u8>> {
    let mut parts: Vec<(u8, &[u8])> = Vec::new();
    let mut at = 2;
    while let Some(&[0xff, kind]) = b.get(at..at + 2) {
        if kind == 0xff {
            at += 1;
            continue;
        }
        if kind == 0xda || kind == 0xd9 {
            break;
        }
        let len = usize::from(u16::from_be_bytes([*b.get(at + 2)?, *b.get(at + 3)?]));
        let s = b.get(at + 4..at + 2 + len.max(2))?;
        if kind == 0xe2 && let Some([n, _, data @ ..]) = s.strip_prefix(b"ICC_PROFILE\0") {
            parts.push((*n, data));
        }
        at += 2 + len.max(2);
    }
    parts.sort_by_key(|p| p.0);
    (!parts.is_empty()).then(|| parts.iter().flat_map(|p| p.1).copied().collect())
}
