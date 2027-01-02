use super::*;

#[test]
fn every_rate_becomes_ours() {
    for rate in [16_000u32, 44_100, 48_000] {
        let mut thinner = Thinner::new(rate);
        let kept = (0..rate).filter_map(|_| thinner.take(0.5));
        let kept: Vec<i16> = kept.collect();
        assert!(kept.len().abs_diff(16_000) <= 1, "{} at {rate}", kept.len());
        assert!(kept.iter().all(|sample| (16_380..=16_384).contains(sample)));
    }
}

#[test]
fn the_level_is_the_loudest_of_the_last_part() {
    let mut samples = vec![i16::MAX; 100];
    samples.extend([0; 50]);
    let recorder = Recorder::played(samples);
    assert_eq!(recorder.level(50), (150, 0.));
    assert_eq!(recorder.level(51), (150, 1.));
    assert_eq!(recorder.finish().len(), 150);
}
