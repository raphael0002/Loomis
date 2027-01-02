use uuid::Uuid;

use super::*;

const CHAT: ChannelId = ChannelId::from_uuid(Uuid::from_u128(1));
const REPLY: MessageId = MessageId::from_uuid(Uuid::from_u128(2));

fn parcel(name: &str) -> Parcel {
    Parcel {
        id: Uuid::now_v7(),
        to: To::Chat {
            channel: CHAT,
            thread: None,
            reply_to: Some(REPLY),
            quiet: true,
        },
        name: name.into(),
        state: State::Waiting,
        voice: None,
    }
}

#[test]
fn a_file_waits_on_the_phone_until_it_is_sent_or_canceled() {
    let home = std::env::temp_dir().join(format!("loomis-parcels-{}", Uuid::now_v7()));
    std::fs::create_dir_all(&home).unwrap();
    let dir = home.join("files");
    let mut all = Parcels::open(dir.clone());
    let (first, second) = (parcel("one.txt"), parcel("two.txt"));
    for one in [&first, &second] {
        let picked = home.join("picked");
        std::fs::write(&picked, &one.name).unwrap();
        all.add(one.clone(), &picked).unwrap();
        assert!(!picked.exists(), "it moved");
    }

    // One after the other, in the order they were chosen.
    assert_eq!(all.next().map(|one| one.id), Some(first.id));
    assert!(all.next().is_none(), "one is on its way");
    all.fail(first.id, "No.".into(), false);
    assert_eq!(all.next().map(|one| one.id), Some(second.id));
    all.fail(second.id, "No network.".into(), true);
    let errors: Vec<_> = all.to_chat(CHAT, None);
    let errors: Vec<_> = errors.iter().map(|one| one.error.as_deref()).collect();
    assert_eq!(errors, [Some("No."), Some("No network.")]);
    assert_eq!(all.to_chat(CHAT, Some(REPLY)), Vec::new());

    // Only what the network stopped goes again by itself.
    all.reconnect();
    assert_eq!(all.next().map(|one| one.id), Some(second.id));

    // Closed and opened again, both are here with their reply, and wait anew.
    std::fs::write(dir.join("left.data"), "half a copy").unwrap();
    let mut all = Parcels::open(dir.clone());
    assert_eq!(
        all.next(),
        Some(&Parcel {
            state: State::Sending { percent: 0 },
            ..first.clone()
        })
    );
    assert_eq!(
        std::fs::read_to_string(all.path(first.id)).unwrap(),
        "one.txt"
    );
    assert!(!dir.join("left.data").exists());

    assert_eq!(all.take(first.id).map(|one| one.to), Some(first.to));
    assert!(all.take(first.id).is_none());
    assert_eq!(all.len(), 1);
    assert_eq!(Parcels::open(dir).len(), 1);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_note_from_an_older_version_still_says_where_its_file_goes() {
    let old = format!(
        r#"{{"id":"{0}","channel":"{0}","thread":null,"reply_to":null,"quiet":false,"name":"a.txt"}}"#,
        Uuid::now_v7()
    );
    let chat: Parcel = serde_json::from_str(&old).unwrap();
    assert!(matches!(chat.to, To::Chat { quiet: false, .. }));
    let task = Parcel::new(
        To::Task {
            task: IssueId::from_uuid(Uuid::now_v7()),
        },
        "b.txt".into(),
    );
    let read: Parcel = serde_json::from_str(&serde_json::to_string(&task).unwrap()).unwrap();
    assert_eq!(read, task);
}

#[test]
fn a_file_shows_how_far_it_is_and_goes_once_it_is_there() {
    let home = std::env::temp_dir().join(format!("loomis-parcels-{}", Uuid::now_v7()));
    std::fs::create_dir_all(&home).unwrap();
    let mut all = Parcels::open(home.join("files"));
    let one = parcel("one.txt");
    std::fs::write(home.join("picked"), "one").unwrap();
    all.add(one.clone(), &home.join("picked")).unwrap();
    let percent = |all: &Parcels| all.to_chat(CHAT, None)[0].percent;
    assert_eq!(percent(&all), None);
    all.next();
    all.so_far(one.id, 40);
    assert_eq!(percent(&all), Some(40));
    all.land(one.id);
    assert_eq!(percent(&all), Some(100));
    all.arrived(|_| false);
    assert_eq!(all.len(), 1);
    all.arrived(|there| there.id == one.id);
    assert_eq!(all.len(), 0);
    std::fs::remove_dir_all(home).unwrap();
}
