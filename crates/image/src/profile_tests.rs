//! The colors of pictures with a color profile, against Chrome 159.
use crate::profile::Profile;

const FROM: [u32; 9] = [0x0000ff, 0xc81437, 0x5a50a5, 0xff7e00, 0x808080, 0x14eb1e, 0xb44b00, 0xff006c, 0x3cc3bc];

fn fixed(v: f64) -> [u8; 4] {
    ((v * 65536.0).round() as i32).to_be_bytes()
}

fn para(kind: u16, v: &[f64]) -> Vec<u8> {
    [b"para\0\0\0\0".as_slice(), &kind.to_be_bytes(), &[0, 0], &v.iter().flat_map(|&v| fixed(v)).collect::<Vec<_>>()].concat()
}

fn curv(v: &[u16]) -> Vec<u8> {
    [b"curv\0\0\0\0".as_slice(), &(v.len() as u32).to_be_bytes(), &v.iter().flat_map(|v| v.to_be_bytes()).collect::<Vec<_>>()].concat()
}

/// An ICC profile with these colors and one curve.
fn icc(gamut: [[f64; 3]; 3], curve: &[u8]) -> Vec<u8> {
    let mut tags: Vec<([u8; 4], Vec<u8>)> = Vec::new();
    for (name, v) in [b"rXYZ", b"gXYZ", b"bXYZ"].into_iter().zip(gamut) {
        tags.push((*name, [b"XYZ \0\0\0\0".as_slice(), &v.map(fixed).concat()].concat()));
    }
    for name in [b"rTRC", b"gTRC", b"bTRC"] {
        tags.push((*name, curve.to_vec()));
    }
    let mut out = vec![0; 128];
    out[16..24].copy_from_slice(b"RGB XYZ ");
    out[36..40].copy_from_slice(b"acsp");
    out.extend((tags.len() as u32).to_be_bytes());
    let mut at = 132 + 12 * tags.len();
    for (name, data) in &tags {
        out.extend(name);
        out.extend((at as u32).to_be_bytes());
        out.extend((data.len() as u32).to_be_bytes());
        at += data.len();
    }
    tags.iter().for_each(|t| out.extend(&t.1));
    out
}

const P3: [[f64; 3]; 3] = [[0.5151, 0.2412, -0.0011], [0.2920, 0.6922, 0.0419], [0.1571, 0.0666, 0.7841]];
const ADOBE: [[f64; 3]; 3] = [[0.60974, 0.31111, 0.01947], [0.20528, 0.62567, 0.06087], [0.14919, 0.06322, 0.74457]];

fn srgb() -> Vec<u8> {
    para(3, &[2.4, 1.0 / 1.055, 0.055 / 1.055, 1.0 / 12.92, 0.04045])
}

fn check(profile: Option<Profile>, want: [u32; 9]) {
    let mut px = FROM.map(|p| 0x8000_0000 | p);
    profile.expect("not sRGB").apply(&mut px);
    assert_eq!(px.map(|p| format!("{p:08x}")), want.map(|p| format!("80{p:06x}")));
}

#[test]
fn a_profile_of_curves_and_a_gamut_gives_the_colors_of_chrome() {
    check(Profile::icc(&icc(P3, &srgb())), [0x0000ff, 0xdb0030, 0x5c50ab, 0xff7400, 0x808080, 0x00ef00, 0xc34200, 0xff006a, 0x00c6bd]);
    check(Profile::icc(&icc(ADOBE, &curv(&[563]))), [0x0000ff, 0xe90c35, 0x5d4fa9, 0xff7f00, 0x818181, 0x00ec00, 0xcf4a00, 0xff006f, 0x00c4bd]);
    check(Profile::icc(&icc(ADOBE, &curv(&[]))), [0x0000ff, 0xff4f82, 0xa398d4, 0xffbb00, 0xbcbcbc, 0x00f651, 0xf09400, 0xff00b1, 0x2be3df]);
    check(Profile::icc(&icc(P3, &para(4, &[2.2, 0.9, 0.1, 0.1, 0.04, 0.0, 0.0]))), [0x0000ff, 0xe20046, 0x6d61b5, 0xff8400, 0x8e8e8e, 0x00f200, 0xcb5500, 0xff007c, 0x00cec5]);
}

#[test]
fn the_gamma_and_the_colors_of_a_png_count() {
    let wide = [(0.3127, 0.329), (0.68, 0.32), (0.265, 0.69), (0.15, 0.06)];
    check(Profile::png(0.55556, Some(wide)), [0x0000ff, 0xe60043, 0x6f62ba, 0xff8900, 0x929292, 0x00f300, 0xd05600, 0xff0080, 0x00d1c9]);
    check(Profile::png(0.55556, None), [0x0000ff, 0xd21a47, 0x6d63b4, 0xff9100, 0x929292, 0x1aef28, 0xc15d00, 0xff007f, 0x4dcec8]);
}

#[test]
fn a_profile_that_is_nearly_srgb_changes_nothing() {
    const OWN: [[f64; 3]; 3] = [[0.4361, 0.2225, 0.0139], [0.3851, 0.7169, 0.0971], [0.1431, 0.0606, 0.7141]];
    assert!(Profile::icc(&icc(OWN, &srgb())).is_none());
    // As the profile of HP: a table of 1024 places.
    let table: Vec<u16> = (0..1024).map(|i| f64::from(i) / 1023.0).map(|x| if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055f64).powf(2.4) }).map(|v| (v * 65535.0).round() as u16).collect();
    assert!(Profile::icc(&icc(OWN, &curv(&table))).is_none());
}

#[test]
fn a_broken_profile_changes_nothing() {
    let good = icc(P3, &srgb());
    for n in 0..good.len() {
        let _ = Profile::icc(&good[..n]);
        let mut bad = good.clone();
        bad[n] ^= 0xff;
        let _ = Profile::icc(&bad);
    }
    assert!(Profile::icc(&good[..200]).is_none());
    assert!(Profile::png(0.0, None).is_none());
    assert!(Profile::png(0.5, Some([(0.0, 0.0); 4])).is_none());
}

#[test]
fn the_table_gives_the_value_of_a_search() {
    let p = crate::profile::Levels::new();
    let near = p.steps[..255].iter().flat_map(|s| [s.to_bits() - 1, s.to_bits(), s.to_bits() + 1]).map(f32::from_bits);
    let all = (-10..20_010).map(|i| i as f32 / 20_000.0);
    for v in near.chain(all) {
        assert_eq!(p.of([v; 4])[0], p.steps.iter().filter(|&&s| s <= v).count() as u32, "{v}");
    }
}
