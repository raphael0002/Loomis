use super::*;

#[test]
fn a_curve_passes_its_points_and_never_swings_past_them() {
    let points = [(0., 0.2), (0.25, 0.2), (0.5, 0.8), (0.75, 0.4), (1., 0.4)];
    let drawn = curve(&points);
    let ends: Vec<_> = drawn.iter().map(|piece| piece[2]).collect();
    assert_eq!(ends, points[1..]);
    for (pair, piece) in points.windows(2).zip(&drawn) {
        let (low, high) = (pair[0].1.min(pair[1].1), pair[0].1.max(pair[1].1));
        for control in &piece[..2] {
            assert!(
                control.1 >= low - 1e-6 && control.1 <= high + 1e-6,
                "{control:?} leaves {low}..{high}"
            );
        }
    }
    assert_eq!(curve(&points[..1]).len(), 0);
    assert_eq!(curve(&[]).len(), 0);
}

#[test]
fn values_spread_from_edge_to_edge() {
    assert!((across(0, 8) - 0.).abs() < 1e-6);
    assert!((across(7, 8) - 1.).abs() < 1e-6);
    assert!((across(0, 1) - 0.5).abs() < 1e-6, "one value stands alone");
}

#[test]
fn a_step_waits_runs_and_stays() {
    assert!((step(100., 250., 600.) - 0.).abs() < 1e-6);
    assert!((step(550., 250., 600.) - 0.5).abs() < 1e-6);
    assert!((step(2000., 250., 600.) - 1.).abs() < 1e-6);
}

#[test]
fn the_axis_has_four_even_steps() {
    let steps = area::grid(24, |n| n.to_string());
    let names: Vec<_> = steps.iter().map(|(_, text)| text.as_str()).collect();
    assert_eq!(names, ["0", "6", "12", "18", "24"]);
    assert!((steps[3].0 - 0.75).abs() < 1e-6);
}

#[test]
fn the_pointer_reads_the_part_it_is_over() {
    let ends = [0.5, 0.75, 1.];
    assert_eq!(donut::part_at(&ends, 0.), Some(0));
    assert_eq!(donut::part_at(&ends, 0.6), Some(1));
    assert_eq!(donut::part_at(&ends, 0.99), Some(2));
    assert_eq!(donut::part_at(&[], 0.2), None);
}

#[test]
fn arrows_walk_the_values_and_stop_at_the_last() {
    assert_eq!(walked(10, "left", 20, 7), Some(3));
    assert_eq!(walked(3, "left", 20, 7), None);
    assert_eq!(walked(10, "right", 20, 7), Some(17));
    assert_eq!(walked(17, "right", 20, 7), None);
    assert_eq!(walked(20, "down", 20, 7), None);
    assert_eq!(walked(4, "end", 20, 7), Some(20));
    assert_eq!(walked(4, "a", 20, 7), None);
}
