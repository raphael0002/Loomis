use super::pitch;

/// At 150 % layout draws 48 + 1 device pixels a row, not 49.5: a long tree would drift.
#[test]
fn rows_step_by_whole_device_pixels() {
    for (scale, device) in [(1., 33.), (1.25, 41.), (1.5, 49.), (2., 66.)] {
        let drawn = f32::from(pitch(scale)) * scale;
        assert!((drawn - device).abs() < 0.01, "{scale}: {drawn}");
    }
}
