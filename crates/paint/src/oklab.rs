//! Gradients that mix their colors in Oklab or Oklch. Skia turns each pixel into sRGB after the mix, with fast functions that are not exact
//! (`SkRasterPipeline`: `css_hcl_to_lab`, `css_oklab_to_linear_srgb`, `parametric`). These are the same steps.

use crate::gradient::mad;
use bare_css::gradient::Mix;

/// Where the colors mix. The numbers are times the alpha, but not a hue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Space {
    /// Lightness, a, b.
    Oklab,
    /// Hue in degrees, chroma, lightness.
    Oklch,
}

impl Space {
    pub fn of(mix: Mix) -> Option<Space> {
        bare_css::gradient::is_oklab(mix).map(|hue| if hue { Space::Oklch } else { Space::Oklab })
    }

    /// The color `c` (sRGB and alpha, not times the alpha), and whether its hue counts.
    pub fn from_srgb(self, [r, g, b, a]: [f32; 4]) -> ([f32; 4], bool) {
        let [r, g, b] = [r, g, b].map(|v| curve::<false>(v, [2.4, (1.0 / 1.055f64) as f32, (0.055 / 1.055f64) as f32, (1.0 / 12.92f64) as f32, 0.04045, 0.0]));
        let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
        let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
        let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
        let light = 0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s;
        let x = 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s;
        let y = 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s;
        if self == Space::Oklab {
            return ([light, x, y, a], true);
        }
        let (hue, chroma) = (y.atan2(x).to_degrees(), (x * x + y * y).sqrt());
        ([if hue >= 0.0 { hue } else { hue + 360.0 }, chroma, light, a], chroma > 1e-6)
    }

    /// `c` times its alpha.
    pub fn times_alpha(self, [x, y, z, a]: [f32; 4]) -> [f32; 4] {
        [if self == Space::Oklch { x } else { x * a }, y * a, z * a, a]
    }

    /// The colors `c` of `N` pixels in sRGB, times their alpha.
    #[inline(always)]
    pub fn to_srgb<const WIDE: bool, const N: usize>(self, [x, y, z, a]: [[f32; N]; 4]) -> [[f32; N]; 4] {
        let rgb: [[f32; 3]; N] = std::array::from_fn(|i| {
            let k = if a[i] > 0.0 { 1.0 / a[i] } else { 0.0 };
            let lab = if self == Space::Oklch {
                let (h, c) = (x[i] * (std::f32::consts::PI / 180.0), y[i] * k);
                [z[i] * k, c * sine::<WIDE>(h * TURN), c * sine::<WIDE>(mad::<WIDE>(h, -TURN, 0.25))]
            } else {
                [x[i] * k, y[i] * k, z[i] * k]
            };
            linear::<WIDE>(lab)
        });
        // The curve of sRGB, turned around by `skcms_TransferFunction_invert`.
        let out = |c: usize| std::array::from_fn(|i| curve::<WIDE>(rgb[i][c], [0.416_666_66, 1.137_283_3, 0.0, 12.92, 0.003_130_805, -0.054_969_788]) * a[i]);
        [out(0), out(1), out(2), a]
    }
}

const TURN: f32 = 1.0 / (2.0 * std::f32::consts::PI);

/// The cosine of `x` turns.
#[inline(always)]
fn sine<const WIDE: bool>(x: f32) -> f32 {
    let x = 0.25 - (x - (x + 0.5).floor()).abs();
    let s = x * x;
    x * mad::<WIDE>(mad::<WIDE>(s, 74.438_89, -41.169_37), s, 6.282_308_6)
}

/// Oklab as linear sRGB.
#[inline(always)]
fn linear<const WIDE: bool>([l, a, b]: [f32; 3]) -> [f32; 3] {
    let cone = |x: f32, y: f32| {
        let v = mad::<WIDE>(y, b, mad::<WIDE>(x, a, l));
        v * v * v
    };
    let (l, m, s) = (cone(0.396_337_78, 0.215_803_76), cone(-0.105_561_346, -0.063_854_17), cone(-0.089_484_18, -1.291_485_5));
    let sum = |x: f32, y: f32, z: f32| mad::<WIDE>(z, s, mad::<WIDE>(x, l, y * m));
    [sum(4.076_741_7, -3.307_711_6, 0.230_969_94), sum(-1.268_438, 2.609_757_4, -0.341_319_38), sum(-0.004_196_086_3, -0.703_418_6, 1.707_614_7)]
}

/// The curve of a color space at `v`: a line, and from `d` on a power.
#[inline(always)]
fn curve<const WIDE: bool>(v: f32, [g, a, b, c, d, e]: [f32; 6]) -> f32 {
    let x = v.abs();
    let p = mad::<WIDE>(a, x, b);
    let y = if p == 0.0 || p == 1.0 { p } else { power::<WIDE>(p, g) } + e;
    let y = if x <= d { c * x } else { y };
    f32::from_bits(y.to_bits() | v.to_bits() & 1 << 31)
}

/// `x ^ y`, as `approx_powf` of Skia.
#[inline(always)]
fn power<const WIDE: bool>(x: f32, y: f32) -> f32 {
    let bits = x.to_bits();
    let m = f32::from_bits(bits & 0x007f_ffff | 0x3f00_0000);
    let log = mad::<WIDE>(-m, 1.498_030_3, bits as i32 as f32 * (1.0 / 8_388_608.0) - 124.225_52) - 1.725_88 / (0.352_088_7 + m);
    let x = log * y;
    let f = x - x.floor();
    let v = (mad::<WIDE>(-f, 1.490_129_1, x + 121.274_055) + 27.728_024 / (4.842_525_5 - f)) * 8_388_608.0;
    f32::from_bits(v.max(0.0).round_ties_even() as i32 as u32)
}
