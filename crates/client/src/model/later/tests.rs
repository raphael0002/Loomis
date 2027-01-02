use protocol::ChannelGroup;

use super::*;

fn poll(many: bool) -> Poll {
    let option = |text: &str| PollOption {
        text: text.into(),
        votes: 0,
        users: Vec::new(),
    };
    Poll {
        options: vec![option("Pizza"), option("Soup")],
        many,
        secret: false,
        ends_ms: None,
        closed: false,
        voters: 0,
    }
}

#[test]
fn a_vote_shows_at_once_and_counts_a_person_once() {
    let me = UserId::from_uuid(Uuid::now_v7());
    let mut poll = poll(true);
    vote(me, &mut poll, &[0, 1]);
    assert_eq!(
        (poll.options[0].votes, poll.options[1].votes, poll.voters),
        (1, 1, 1)
    );
    vote(me, &mut poll, &[1]);
    assert_eq!(
        (poll.options[0].votes, poll.options[1].votes, poll.voters),
        (0, 1, 1)
    );
    assert_eq!(chosen(me, &poll), [1]);
    vote(me, &mut poll, &[]);
    assert_eq!((poll.options[1].votes, poll.voters), (0, 0));
}

#[test]
fn a_channel_stands_on_one_shelf() {
    let [a, b, c] = [(); 3].map(|()| ChannelId::from_uuid(Uuid::now_v7()));
    let group = Uuid::now_v7();
    let mut layout = ChannelLayout {
        favourites: vec![a, b],
        groups: vec![ChannelGroup {
            id: group,
            name: "Work".into(),
            channels: vec![c],
        }],
    };
    shelve(&mut layout, a, Some(Shelf::Group(group)), Some(c));
    assert_eq!(layout.favourites, [b]);
    assert_eq!(layout.groups[0].channels, [a, c]);
    assert_eq!(shelf_of(&layout, a), Some(Shelf::Group(group)));
    shelve(&mut layout, a, Some(Shelf::Group(group)), None);
    assert_eq!(layout.groups[0].channels, [c, a]);
    shelve(&mut layout, a, None, None);
    assert_eq!(shelf_of(&layout, a), None);
}
