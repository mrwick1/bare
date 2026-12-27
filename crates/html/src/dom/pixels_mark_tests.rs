//! `set_image` logs `Mark::Pixels` for a picture of the size of the old one, and `Mark::Image` for the first, a lost and a resized picture.

use super::*;

fn marks(doc: &mut Document) -> Vec<Mark> {
    doc.take_damage(DAMAGE_FRAME).unwrap()
}

#[test]
fn a_picture_of_the_same_size_logs_pixels_and_moves_the_revision() {
    let mut doc = Document::new();
    let root = doc.root();
    let img = doc.insert_element(root, None, "canvas", &[] as &[(&str, &str)]);
    doc.track_damage(DAMAGE_FRAME);
    let bitmap = |w: u32, h: u32| Some((w, h, vec![0u32; (w * h) as usize].into()));
    doc.set_image(img, bitmap(4, 3));
    assert_eq!(marks(&mut doc), [Mark::Image { el: img }], "the first picture");
    let r = doc.revision();
    doc.set_image(img, bitmap(4, 3));
    assert_eq!(marks(&mut doc), [Mark::Pixels { el: img }], "the same size");
    assert!(doc.revision() != r, "paint must see the new pixels");
    doc.set_image(img, bitmap(5, 3));
    assert_eq!(marks(&mut doc), [Mark::Image { el: img }], "a new width");
    doc.set_image(img, bitmap(5, 4));
    assert_eq!(marks(&mut doc), [Mark::Image { el: img }], "a new height");
    doc.set_image(img, None);
    assert_eq!(marks(&mut doc), [Mark::Image { el: img }], "a lost picture");
    doc.set_image(img, None);
    assert_eq!(marks(&mut doc), [Mark::Image { el: img }], "no picture and none again");
    doc.set_image(img, bitmap(5, 4));
    assert_eq!(marks(&mut doc), [Mark::Image { el: img }], "a picture after none");
}
