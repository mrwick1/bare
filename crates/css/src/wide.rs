//! Colors out of sRGB, like `lab(63 -18 -51)`. `Color` has whole bytes. Chrome draws such a color in another way (`wide.rs` of paint), and mixes and
//! gradients take the numbers that are not cut. So the numbers stay here, and the `Color` is a key: a color very close to the real bytes.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{PoisonError, RwLock};

use color::{ColorSpaceTag as Space, DynamicColor};

use crate::color::Color;

/// More colors than this are cut to bytes.
const MOST: usize = 4096;

/// A color out of sRGB.
#[derive(Clone, Copy)]
pub struct Wide {
    /// Red, green, blue and alpha: 0 to 1 is in sRGB.
    pub fine: [f32; 4],
    /// The same, cut to bytes.
    pub bytes: Color,
}

/// The colors and the red, green and blue of their keys.
static COLORS: RwLock<Vec<([u8; 3], Wide)>> = RwLock::new(Vec::new());
static ANY: AtomicBool = AtomicBool::new(false);

/// Does a page have a color out of sRGB?
#[inline]
pub fn any() -> bool {
    ANY.load(Relaxed)
}

/// The key of the color `fine`, or `bytes` when it is in sRGB.
pub(crate) fn keep(fine: [f32; 4], bytes: Color) -> Color {
    // `oklch(1 0 0)` is a bit more than 1, and Chrome draws that white as a color out of sRGB too.
    if fine[..3].iter().all(|v| (0.0..=1.0).contains(v)) {
        return bytes;
    }
    let mut all = COLORS.write().unwrap_or_else(PoisonError::into_inner);
    let Color { r, g, b, a } = bytes;
    let old = all.iter().find(|w| w.1.fine == fine).map(|w| w.0);
    // One or two more or less in some of the channels: no other color here has that.
    let mut keys = (1..27).map(|n| [r ^ n / 3 % 3, g ^ n / 9, b ^ n % 3]);
    let new = || keys.find(|k| all.iter().all(|w| w.0 != *k)).filter(|_| all.len() < MOST);
    let Some(key @ [r, g, b]) = old.or_else(new) else { return bytes };
    if old.is_none() {
        all.push((key, Wide { fine, bytes }));
        ANY.store(true, Relaxed);
    }
    Color { r, g, b, a }
}

/// The color that has this key, with the alpha of the key. None: `key` is a color in sRGB.
#[inline]
pub fn find(key: Color) -> Option<Wide> {
    if any() { look(key) } else { None }
}

#[inline(never)]
fn look(key: Color) -> Option<Wide> {
    let all = COLORS.read().unwrap_or_else(PoisonError::into_inner);
    let mut w = all.iter().find(|w| w.0 == [key.r, key.g, key.b])?.1;
    if w.bytes.a != key.a {
        w.fine[3] = f32::from(key.a) / 255.0;
        w.bytes.a = key.a;
    }
    Some(w)
}

/// `c`, or the bytes of the color that it is the key of.
pub fn plain(c: Color) -> Color {
    find(c).map_or(c, |w| w.bytes)
}

type Matrix = [[f32; 3]; 3];

const OKLAB_TO_LMS: Matrix = [[1.0, 0.396_337_8, 0.215_803_76], [1.0, -0.105_561_346, -0.063_854_17], [1.0, -0.089_484_18, -1.291_485_5]];
const LMS_TO_D65: Matrix = [[1.22688, -0.557815, 0.281_391_05], [-0.040_575_765, 1.1122868, -0.071_711_06], [-0.076_372_95, -0.4214933, 1.586924]];
const D65_TO_D50: Matrix = [[1.0478573, 0.022_907_324, -0.050_162_22], [0.029_570_447, 0.990_475_65, -0.017_061_513], [-0.009_240_473, 0.015_052_922, 0.751_970_95]];
const D50_TO_SRGB: Matrix = [[3.1341121, -1.6173924, -0.4906334], [-0.9787873, 1.9162796, 0.033_454_712], [0.071_983_05, -0.228_985_85, 1.4053851]];
const P3_TO_D50: Matrix = [[0.515102, 0.291965, 0.157153], [0.241182, 0.692236, 0.0665819], [-0.00104941, 0.0418818, 0.784378]];

const SRGB_TO_D50: Matrix = [[0.43606567, 0.3851471, 0.1430664], [0.2224884, 0.71687317, 0.06060791], [0.013916016, 0.097076416, 0.71409607]];
const D50_TO_D65: Matrix = [[0.95553666, -0.023060042, 0.0632184], [-0.028315326, 1.0099512, 0.021025995], [0.012308772, -0.02050053, 1.3301946]];
const D65_TO_LMS: Matrix = [[0.8190224, 0.36190626, -0.12887378], [0.03298367, 0.92928684, 0.036144666], [0.0481772, 0.26423952, 0.63354784]];
const LMS_TO_OKLAB: Matrix = [[0.21045427, 0.7936178, -0.004072043], [1.9779985, -2.4285922, 0.4505937], [0.025904031, 0.7827717, -0.80867577]];

/// `c` in sRGB, not cut, with the steps and the matrices of Chrome in 32 bits (`ui/gfx/color_conversions.cc`).
pub(crate) fn srgb(c: DynamicColor) -> [f32; 4] {
    let [x, y, z, a] = c.components;
    let v = [x, y, z];
    let polar = |[l, c, h]: [f32; 3]| {
        let h = h * std::f32::consts::PI / 180.0;
        [l, c * h.cos(), c * h.sin()]
    };
    let xyz = match c.cs {
        Space::Lab => from_lab(v),
        Space::Lch => from_lab(polar(v)),
        Space::Oklab => from_oklab(v),
        Space::Oklch => from_oklab(polar(v)),
        Space::DisplayP3 => times(&P3_TO_D50, v.map(|v| if v.abs() < 0.04045 { v / 12.92 } else { ((v.abs() + 0.055) / 1.055).powf(2.4).copysign(v) })),
        Space::XyzD65 => times(&D65_TO_D50, v),
        Space::XyzD50 => v,
        _ => return c.convert(Space::Srgb).components,
    };
    let [r, g, b] = encoded(xyz);
    [r, g, b, a]
}

/// The bytes `c` of a stop after a way to Oklab and back: Chrome does that with the stops of a gradient that mixes there.
pub fn there_and_back([r, g, b, a]: [f32; 4]) -> [f32; 4] {
    let light = [r, g, b].map(|v| if v < 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) });
    let lms = times(&D65_TO_LMS, times(&D50_TO_D65, times(&SRGB_TO_D50, light))).map(|v| v.powf(1.0 / 3.0));
    let [r, g, b] = encoded(from_oklab(times(&LMS_TO_OKLAB, lms)));
    [r, g, b, a]
}

/// XYZ (D50) in sRGB.
fn encoded(xyz: [f32; 3]) -> [f32; 3] {
    times(&D50_TO_SRGB, xyz).map(|v| {
        let x = v.abs();
        (if x < 0.003_130_805 { 12.92 * x } else { (1.137119 * x).powf(0.416_666_66) - 0.055_000_067 }).copysign(v)
    })
}

fn times(m: &Matrix, v: [f32; 3]) -> [f32; 3] {
    m.map(|r| r[0] * v[0] + r[1] * v[1] + r[2] * v[2])
}

fn from_lab([l, a, b]: [f32; 3]) -> [f32; 3] {
    let y = (l + 16.0) / 116.0;
    let line = |t: f32| if t <= 24.0 / 116.0 { 108.0 / 841.0 * (t - 16.0 / 116.0) } else { t * t * t };
    [line(y + a / 500.0) * 0.9642, line(y), line(y - b / 200.0) * 0.8251]
}

fn from_oklab(v: [f32; 3]) -> [f32; 3] {
    times(&D65_TO_D50, times(&LMS_TO_D65, times(&OKLAB_TO_LMS, v).map(|v| v * v * v)))
}
