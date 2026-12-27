//! Shapes that Chrome cuts at the edge of a raster tile (254 px): the numbers of the tile round their points, and what is cut away on the right
//! does not change the soft pixels on the left.
use bare_css::cascade::{Origin, RuleSet, UA_CSS};

fn draw(svg: &str) -> bare_paint::canvas::Canvas<'static> {
    let mut doc = bare_html::tree::parse(&format!("<!doctype html><body style='margin:0'>{svg}"));
    let mut rules = RuleSet::new((1024.0, 700.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (1024.0, 700.0));
    bare_paint::capture(&doc, &styles, &layout, 1024, 700)
}

/// The red, green or blue part of the pixels at `at`.
fn part(c: &bare_paint::canvas::Canvas, shift: u32, at: impl Iterator<Item = (u32, u32)>) -> Vec<u32> {
    at.map(|(x, y)| c.pixel(x, y) >> shift & 255).collect()
}

// All numbers are from Chrome 159.

#[test]
fn a_shape_with_its_right_side_in_the_next_tile() {
    let c = draw(
        r##"<svg style="position:absolute;left:200px;top:5px;" width=600 height=118.9 viewBox="0 0 158.74999 31.45896"><path fill="#246" transform="" d="m 66.248675,4.2751912 c -0.639079,0.00341 -1.280156,0.048596 -1.923914,0.1426269 -5.096678,0.7444509 -8.932354,5.1343689 -13.462743,7.5850669 -6.337551,3.428276 -15.846407,3.571746 -19.186943,9.955981 -1.415588,2.705389 -1.359594,6.064682 -0.721403,9.500195 H 132.01984 c 0.23329,-1.934906 0.0539,-3.794567 -0.76998,-5.446179 -2.67962,-5.371857 -11.76817,-3.091202 -16.91628,-6.178951 -4.02309,-2.412984 -6.16706,-7.552593 -10.48411,-9.388574 C 97.937292,7.9309926 90.981862,9.9724689 84.627902,9.0221881 78.408052,8.0919649 72.426442,4.2422707 66.248675,4.2751912 Z"/></svg>"##,
    );
    let down = [244, 208, 177, 160, 151, 140, 131, 120, 120, 126, 132, 138, 151, 169, 188, 207, 231, 254];
    assert_eq!(part(&c, 16, (100..118).map(|y| (315, y))), down);
    assert_eq!(part(&c, 16, (356..362).map(|x| (x, 62))), [255, 249, 187, 112, 46, 34]);
}

#[test]
fn the_points_round_in_the_numbers_of_the_tile() {
    let c = draw(
        r##"<svg style="position:absolute;left:200px;top:5px;" width=600 height=118.9 viewBox="0 0 158.74999 31.45896"><path fill="#246" transform="" d="m 133.13037,4.7309773 c -6.93932,0.065144 -12.73014,5.6024887 -19.35386,7.6723997 -6.13219,1.916303 -13.943448,0.126761 -18.773528,4.363041 -3.76801,3.304756 -3.54878,9.374377 -5.28443,14.076143 -0.0761,0.206185 -0.16259,0.411077 -0.24495,0.6165 h 80.325838 c 0.69781,-5.186751 0.98999,-10.764785 -1.70997,-14.417724 -4.28276,-5.794438 -13.70077,-4.47373 -20.49022,-6.886401 -4.85344,-1.724694 -9.31835,-5.4723087 -14.46888,-5.4239587 z"/></svg>"##,
    );
    assert_eq!(part(&c, 16, (23..27).map(|y| (713, y))), [255, 59, 34, 34]);
    assert_eq!(part(&c, 16, (36..39).map(|y| (743, y))), [255, 66, 34]);
}

#[test]
fn a_thin_line_is_cut_before_it_is_drawn() {
    let c = draw("<svg style='position:absolute;left:10.515625px;top:9.40625px;width:1003.96875px;height:601.1875px' viewBox='0 0 1216 726'><line x1='880' y1='20' x2='940' y2='50' stroke='#000' /></svg>");
    // The tile ends at 762: the slope of the two parts is not the same.
    let along = [122, 226, 121, 226, 121, 226, 121, 226, 121, 226, 121, 226, 121, 226, 120, 226, 120, 226, 120, 226, 120, 226, 120, 226, 120];
    assert_eq!(part(&c, 0, (750..775).map(|x| (x, 26 + (x - 738) / 2))), along);
}

#[test]
fn thin_lines_that_meet_are_drawn_in_their_order() {
    let c = draw("<svg style='position:absolute;left:10.515625px;top:9.40625px;width:1003.96875px;height:601.1875px' viewBox='0 0 1216 726'><path d='M10.133 31.367L52.799 6.733L95.465 31.367V80.633L52.799 105.267L10.133 80.633V31.367Z' stroke='#125' fill='none' stroke-width='1.0' /></svg>");
    assert_eq!(part(&c, 16, (18..22).map(|x| (x, 35))), [249, 132, 133, 246]);
}

#[test]
fn a_round_border_of_1_px_keeps_its_sides() {
    let c = draw("<div style='position:absolute;left:20px;top:20px;width:200px;height:60px;border:1px solid #000;border-radius:5px'></div>");
    assert_eq!(part(&c, 0, [(100, 20), (100, 81), (20, 50), (221, 50), (100, 50)].into_iter()), [0, 0, 0, 0, 255]);
}
