use super::*;

fn channel(at: u128) -> ChannelId {
    ChannelId::from_uuid(Uuid::from_u128(at))
}

#[test]
fn a_step_goes_past_the_next_one_that_shows() {
    let all: Vec<_> = (1..5).map(channel).collect();
    let mut layout = ChannelLayout {
        favourites: all.clone(),
        groups: Vec::new(),
    };
    // The third is archived, so nobody sees it.
    let shown = |one| one != channel(3);
    let order = |layout: &ChannelLayout| {
        let seen = layout.favourites.iter().filter(|one| shown(**one));
        seen.copied().collect::<Vec<_>>()
    };
    step(&mut layout, channel(4), true, shown);
    assert_eq!(order(&layout), [1, 4, 2].map(channel));
    step(&mut layout, channel(1), false, shown);
    assert_eq!(order(&layout), [4, 1, 2].map(channel));
    step(&mut layout, channel(1), false, shown);
    assert_eq!(order(&layout), [4, 2, 1].map(channel));
    let end = layout.clone();
    step(&mut layout, channel(1), false, shown);
    step(&mut layout, channel(4), true, shown);
    step(&mut layout, channel(9), true, shown);
    assert_eq!(layout, end);
    assert_eq!(layout.favourites.len(), all.len());
}

#[test]
fn a_group_needs_a_short_name() {
    assert_eq!(group_name(" Clients ").unwrap(), "Clients");
    assert_eq!(group_name(" ").unwrap_err(), "Give the group a name first.");
    assert_eq!(
        group_name(&"a".repeat(41)).unwrap_err(),
        "A name can have at most 40 letters."
    );
}
