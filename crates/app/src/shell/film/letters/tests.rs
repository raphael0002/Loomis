use super::*;

/// Every letter the film writes has a drawing in every face, or it would be left out quietly.
#[test]
fn every_letter_is_drawn() {
    let letters = letters();
    for source in [
        include_str!("../wall.rs"),
        include_str!("../wall/home.rs"),
        include_str!("../wall/inbox.rs"),
        include_str!("../wall/plan.rs"),
        include_str!("../wall/money.rs"),
    ] {
        let words = source.split('"').skip(1).step_by(2);
        for letter in words.flat_map(str::chars).filter(|c| !c.is_control()) {
            for face in '0'..='3' {
                assert!(letters.contains_key(&(face, letter)), "{face} {letter:?}");
            }
        }
    }
}

#[test]
fn a_label_is_as_wide_as_its_letters() {
    // Geist Mono: 600 thousandths each.
    let label = label(Face::Mono, "0:42:10");
    assert!((label.advance - 4.2).abs() < 0.001, "{}", label.advance);
    assert!(label.wide >= label.advance + 0.1);
    assert!(
        (label.wide * 8.).fract().abs() < 0.001,
        "whole pixels at every size"
    );
    assert_eq!(label.drawing.matches("<path").count(), 7);
}
