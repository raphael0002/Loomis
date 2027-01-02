use std::collections::HashSet;

use super::*;

#[test]
fn every_status_has_its_own_shape() {
    let shapes: HashSet<_> = Presence::ALL.map(|p| shape(p).path()).into();
    assert_eq!(shapes.len(), Presence::ALL.len());
    for presence in Presence::ALL {
        assert!(Icon::svg(shape(presence).path()).is_some());
    }
}

#[test]
fn the_sign_grows_with_the_avatar() {
    assert!(sign_size(20.) >= 8. && sign_size(36.) > sign_size(24.));
    assert!(sign_size(96.) <= 14.);
}
