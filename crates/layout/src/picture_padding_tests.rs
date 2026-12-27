//! The ratio of a picture is of its content box, also with `box-sizing: border-box`. The picture is 120 by 60.

use crate::chrome_sizes_tests::picture;

#[test]
fn padding_does_not_change_the_ratio() {
    let border = "padding:10px;box-sizing:border-box;";
    for (own, size) in [
        ("", (140.0, 80.0)),
        ("max-width:80px", (80.0, 50.0)),
        ("width:80px", (80.0, 50.0)),
        ("height:50px", (80.0, 50.0)),
        ("max-height:50px", (80.0, 50.0)),
        // A ratio of the author is of the border box.
        ("width:80px;aspect-ratio:2", (80.0, 40.0)),
    ] {
        assert_eq!(picture("", &format!("{border}{own}")), size, "{own}");
    }
}
