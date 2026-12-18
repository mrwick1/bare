// `Number.prototype.toFixed` rounds half up on the exact value of the number, run normally and under constant collection (`check` of
// `script_tests.rs`). The expected texts are what Node 22 prints.
use crate::script::tests::check;

#[test]
fn to_fixed_rounds_half_up_on_the_exact_value() {
    // 0.03125 is exact in binary, so it is a tie and rounds up; 1.005 is below 1.005 in binary and rounds down.
    check(&[
        ("var r = [[0.03125, 4], [2.5, 0], [0.5, 0], [9.5, 0], [0.125, 2], [-2.5, 0], [-0.03125, 4], [-1.005, 2], [-0, 2], [8.345, 2], [1.45, 1], [999.995, 2]].map(function (a) { return a[0].toFixed(a[1]); }).join(',');", "r", "0.0313,3,1,10,0.13,-3,-0.0313,-1.00,0.00,8.35,1.4,1000.00"),
        ("var r = (1e20).toFixed(2) + ',' + (123456789012345680000).toFixed(0) + ',' + (1e21).toFixed(2) + ',' + (5e-324).toFixed(100).length + ',' + (0.000001).toFixed(100);", "r", "100000000000000000000.00,123456789012345683968,1e+21,102,0.0000009999999999999999547481118258862586856139387236908078193664550781250000000000000000000000000000"),
        ("var r = Math.PI.toFixed(100) + ',' + NaN.toFixed(2) + ',' + (-Infinity).toFixed(1);", "r", "3.1415926535897931159979634685441851615905761718750000000000000000000000000000000000000000000000000000,NaN,-Infinity"),
    ]);
}
