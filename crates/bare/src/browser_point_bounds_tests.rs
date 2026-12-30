//! The bounds of the boxes that a hit test keeps with a layout (`Lay::extents`): each change of the page gives new ones.

use crate::browser::Browser;
use crate::eng_new::Peek;

#[test]
fn a_point_between_two_changes_never_reads_old_bounds() {
    let page = "<!doctype html><style>body{margin:0;height:3000px}#a,#b{position:absolute;left:0;top:0;width:20px;height:20px}#b{top:200px}</style><body><div id=a></div><div id=b><i id=i></i></div></body>";
    let mut b = Browser::new(bare_html::tree::parse(page), Default::default(), Default::default(), Default::default()).unwrap();
    let v = b.run_script("
        var out = [], a = document.getElementById('a'), b = document.getElementById('b'), i = document.getElementById('i');
        function at(x, y) { out.push(document.elementFromPoint(x, y).id || '-'); }
        at(5, 5); at(105, 5);
        a.style.left = '100px'; at(5, 5); at(105, 5);
        a.style.transform = 'translate(50px,40px)'; at(105, 5); at(155, 45);
        a.style.transform = 'translate(90px,40px)'; at(155, 45); at(195, 45);
        i.style.cssText = 'position:absolute;left:200px;top:-150px;width:9px;height:9px'; at(203, 53);
        i.style.position = 'fixed'; at(203, 53);
        i.style.top = '55px'; at(203, 60);
        scrollTo(0, 190); at(5, 15); at(203, 60);
        b.remove(); at(203, 60);
        document.body.appendChild(b); at(203, 60);
        out.join(' ')").expect("no limit");
    assert_eq!(b.it.display(v), "a - - a - a - a i a i b i - i");
}
