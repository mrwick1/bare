use super::*;

fn half(name: &str, a: &str, b: &str) -> String {
    mix(name, a, b, 0.5, 0.5).unwrap_or_else(|| "-".into())
}

#[test]
fn numbers_colors_and_units() {
    assert_eq!(half("width", "10px", "20px"), "15px");
    assert_eq!(half("opacity", "0", "1"), "0.5");
    assert_eq!(half("width", "0px", "50%"), "25%");
    assert_eq!(half("width", "10px", "50%"), "calc(10px * 0.5 + 50% * 0.5)");
    assert_eq!(half("width", "auto", "50%"), "-");
    assert_eq!(half("color", "rgb(0, 0, 0)", "rgb(200, 100, 0)"), "rgba(100, 50, 0, 1)");
    // A clear color has no color of its own.
    assert_eq!(half("color", "rgba(0, 0, 0, 0)", "rgb(200, 100, 0)"), "rgba(200, 100, 0, 0.5)");
    assert_eq!(half("z-index", "1", "4"), "3");
    // An easing that goes past the end.
    assert_eq!(mix("width", "0px", "10px", 1.2, -0.2).unwrap(), "0px");
    assert_eq!(mix("margin-left", "0px", "10px", 1.2, -0.2).unwrap(), "-2px");
}

#[test]
fn transforms_and_filters() {
    assert_eq!(half("transform", "none", "translate(10px, 50%) rotate(90deg)"), "translate(5px, 25%) rotate(45deg)");
    assert_eq!(half("transform", "matrix(1, 0, 0, 1, 0, 0)", "matrix(2, 0, 0, 2, 0, 0)"), "matrix(1.5, 0, 0, 1.5, 0, 0)");
    assert_eq!(half("transform", "none", "matrix(3, 0, 0, 3, 0, 0)"), "matrix(2, 0, 0, 2, 0, 0)");
    assert_eq!(half("transform", "rotate(90deg)", "translate(10px, 0px)"), "translate(5px, 0px) rotate(45deg) matrix(1, 0, 0, 1, 0, 0) matrix(1, 0, 0, 1, 0, 0)");
    assert_eq!(half("transform", "rotate(90deg)", "translate(10%, 0px)"), "-");
    assert_eq!(half("filter", "none", "blur(4px) brightness(0.5)"), "blur(2px) brightness(0.75)");
    assert_eq!(half("scale", "none", "2"), "1.5");
    assert_eq!(half("translate", "10px", "none"), "5px");
    assert_eq!(half("rotate", "none", "90deg"), "45deg");
    assert_eq!(half("clip-path", "circle(10px at 50% 50%)", "circle(20px at 50% 0%)"), "circle(15px at 50% 25%)");
}

#[test]
fn shadows_and_words() {
    assert_eq!(half("box-shadow", "none", "rgb(0, 0, 0) 0px 4px 8px 0px"), "rgba(0, 0, 0, 0.5) 0px 2px 4px 0px");
    assert_eq!(half("visibility", "hidden", "visible"), "visible");
    assert_eq!(mix("visibility", "hidden", "visible", 1.0, 0.0).unwrap(), "hidden");
    assert_eq!(half("background-image", "linear-gradient(red, blue)", "none"), "-");
}

#[test]
fn sums() {
    assert_eq!(mix("width", "10px", "20px", 1.0, 1.0).unwrap(), "30px");
    assert_eq!(mix("transform", "rotate(10deg)", "rotate(20deg)", 1.0, 1.0).unwrap(), "rotate(10deg) rotate(20deg)");
}

#[test]
fn timing_functions() {
    let at = |t: &str, x: f64| (Ease::read(t).unwrap().at(x) * 1000.0).round() / 1000.0;
    assert_eq!((at("linear", 0.3), at("ease", 0.5), at("ease-in", 0.5), at("ease-out", 0.5)), (0.3, 0.802, 0.315, 0.685));
    assert_eq!((at("steps(4)", 0.3), at("steps(4, start)", 0.3), at("step-start", 0.0), at("step-end", 0.9)), (0.25, 0.5, 1.0, 0.0));
    assert_eq!((at("steps(3, jump-none)", 0.5), at("steps(2, jump-both)", 0.0)), (0.5, 0.333));
    assert_eq!((at("linear(0, 0.8, 1)", 0.25), at("linear(0, 1 20%, 1)", 0.1)), (0.4, 0.5));
    assert_eq!((at("cubic-bezier(0.3, 1.5, 0.7, 1)", 0.6) > 1.0, Ease::read("cubic-bezier(2, 0, 0, 1)"), Ease::read("steps(0)")), (true, None, None));
}
