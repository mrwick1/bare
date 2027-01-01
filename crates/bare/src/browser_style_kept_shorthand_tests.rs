//! A shorthand whose longhands cannot be written one by one (two layers, two animations, elliptic corners) is set by a script like any other.
use crate::browser::Browser;
use crate::eng_new::Peek;

fn page() -> Browser {
    let b = Browser::new(bare_html::tree::parse("<!doctype html><body><div id=a style='color: red'></div><div id=b></div></body>"), Default::default(), Default::default(), Default::default());
    b.unwrap()
}

fn run(b: &mut Browser, source: &str) -> String {
    let v = b.run_script(source).unwrap_or_else(|e| panic!("{source}: {e:?}"));
    b.it.display(v)
}

const VALUES: [(&str, &str, &str); 7] = [
    ("background", "linear-gradient(red, blue), linear-gradient(blue, red)", "background-image"),
    ("background", "radial-gradient(circle at 1px 2px, red, blue) 0 0 / 10px 10px, #fff", "background-color"),
    ("mask", "radial-gradient(1px at 2px 3px, red, blue), linear-gradient(red, blue)", "mask-image"),
    ("animation", "a 1s cubic-bezier(.1, .2, .3, .4) infinite both, b 2s", "animation-name"),
    ("border-radius", "1px 2px 3px 4px / 5px", "border-top-left-radius"),
    ("border-radius", "calc(1px + 1%) / 2px", "border-top-left-radius"),
    ("background-position", "right 1px top 2px", "background-position"),
];

#[test]
fn a_script_sets_it_and_it_styles_as_the_attribute_does() {
    for (name, value, long) in VALUES {
        let mut b = page();
        run(&mut b, &format!("var s = document.getElementById('a').style, o = document.getElementById('b'); s.setProperty('{name}', '{value}'); o.setAttribute('style', '{name}: {value}')"));
        assert_eq!(run(&mut b, &format!("s.getPropertyValue('{name}')")), value);
        assert_eq!(run(&mut b, "s.cssText"), format!("color: red; {name}: {value};"));
        assert_eq!(run(&mut b, &format!("getComputedStyle(a).getPropertyValue('{long}') === getComputedStyle(o).getPropertyValue('{long}')")), "true", "{name}: {value}");
        assert_eq!(run(&mut b, &format!("s.removeProperty('{name}'); s.cssText")), "color: red;");
    }
}

#[test]
fn a_later_longhand_leaves_the_others_as_they_were() {
    let mut b = page();
    run(&mut b, "var s = document.getElementById('a').style, c = getComputedStyle(a); s.borderRadius = '1px 2px 3px 4px / 5px'; s.borderTopLeftRadius = '9px'");
    assert_eq!(run(&mut b, "[c.borderTopLeftRadius, c.borderTopRightRadius, c.borderBottomLeftRadius].join()"), "9px,2px 5px,4px 5px");
    run(&mut b, "s.background = 'linear-gradient(red, blue), linear-gradient(blue, red)'; var image = c.backgroundImage; s.backgroundColor = 'lime'");
    assert_eq!(run(&mut b, "c.backgroundColor + (image.length > 40 && c.backgroundImage === image)"), "rgb(0, 255, 0)true");
}
