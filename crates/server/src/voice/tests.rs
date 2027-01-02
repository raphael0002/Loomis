use super::*;

fn livekit() -> LiveKit {
    LiveKit::new(
        "wss://voice.example/",
        "http://livekit:7880",
        "key".into(),
        "secret".into(),
    )
    .unwrap()
}

fn claims(pass: &str) -> Value {
    let payload = pass.split('.').nth(1).unwrap();
    serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).unwrap()).unwrap()
}

/// The example on jwt.io, byte by byte.
#[test]
fn a_pass_is_signed_like_every_web_token() {
    let payload = r#"{"sub":"1234567890","name":"John Doe","iat":1516239022}"#;
    assert_eq!(
        signed("your-256-bit-secret", payload).unwrap(),
        "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.\
         eyJzdWIiOiIxMjM0NTY3ODkwIiwibmFtZSI6IkpvaG4gRG9lIiwiaWF0IjoxNTE2MjM5MDIyfQ.\
         SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV_adQssw5c"
    );
}

#[test]
fn a_pass_names_every_right_and_lasts_a_minute() {
    let (workspace, channel) = (Uuid::from_u128(1), Uuid::from_u128(2));
    let place = (
        WorkspaceId::from_uuid(workspace),
        ChannelId::from_uuid(channel),
    );
    let user = UserId::from_uuid(Uuid::from_u128(3));
    for (speaks, hears) in [(true, true), (false, true), (true, false)] {
        let access = Access {
            speaks,
            hears,
            // Shown only after asking: a pass alone never opens it.
            shows: true,
            limits: Limits::default(),
            places: Some(2),
        };
        let claims = claims(&livekit().person_pass(place, user, access).unwrap());
        let start = claims["nbf"].as_u64().unwrap();
        assert!(auth::unix_now().abs_diff(start) <= 2);
        let sources = if speaks {
            json!(["microphone"])
        } else {
            json!([])
        };
        let expected = json!({
            "iss": "key",
            "sub": user.to_string(),
            "nbf": start,
            "exp": start + 60,
            "video": {
                "room": format!("{workspace}.{channel}"),
                "roomJoin": true,
                "canSubscribe": hears,
                "canPublish": speaks,
                "canPublishSources": sources,
                "canPublishData": false,
                "canUpdateOwnMetadata": false,
            },
            "roomConfig": {
                "maxParticipants": 25, "minPlayoutDelay": 100, "maxPlayoutDelay": 400,
            },
        });
        assert_eq!(claims, expected);
    }
}

#[test]
fn a_room_is_read_back_and_others_are_left_alone() {
    let here = (
        WorkspaceId::from_uuid(Uuid::from_u128(1)),
        ChannelId::from_uuid(Uuid::from_u128(2)),
    );
    assert_eq!(place(&room_name(here)), Some(here));
    for other in ["", "trial", "a.b", &Uuid::nil().to_string()] {
        assert_eq!(place(other), None, "{other}");
    }
}

#[test]
fn who_comes_back_after_being_taken_out_is_not_waited_for() {
    let livekit = livekit().looking_every(Duration::from_secs(3600));
    let here = (
        WorkspaceId::from_uuid(Uuid::from_u128(1)),
        ChannelId::from_uuid(Uuid::from_u128(2)),
    );
    let user = UserId::from_uuid(Uuid::from_u128(3));
    assert!(!livekit.too_long_alone(here, user, false), "just seen");
    assert!(!livekit.too_long_alone(here, user, false), "not long yet");
    livekit.alone.lock().unwrap().insert(
        (here, user),
        Alone {
            since: Instant::now(),
            barred: true,
            silent: 0,
        },
    );
    assert!(livekit.too_long_alone(here, user, false));
    assert!(livekit.too_long_alone(here, user, false), "again");
    assert!(livekit.too_long_alone(here, user, true), "an old look");
    // A new pass ends it, as in `join`.
    assert!(livekit.admit(here, user));
    assert!(!livekit.too_long_alone(here, user, true), "told Loomis");
    assert!(!livekit.too_long_alone(here, user, false), "from the start");
}

/// Someone with a lesser role is still active, and nothing else in the row tells it apart.
#[test]
fn any_change_of_a_member_may_take_a_right() {
    let member = |status: &str| {
        let user = UserId::from_uuid(Uuid::from_u128(3));
        let row = json!({ "user": user, "name": "Kim", "role": "Member", "status": status });
        Row::Member(serde_json::from_value(row).unwrap())
    };
    assert!(may_take(&member("Active")) && may_take(&member("Archived")));
}

/// Two looks at a call are half a minute apart: in between the list may be older than the call.
#[test]
fn what_is_still_shown_is_let_and_sent() {
    let user = UserId::from_uuid(Uuid::from_u128(1));
    let (none, screen) = (Shows::default(), Shows::default().with(Show::Screen, true));
    let both = screen.with(Show::Camera, true);
    let list = HashMap::from([(user, screen)]);
    assert_eq!(show::still(Some(&list), user, both), screen, "was not let");
    assert_eq!(show::still(Some(&list), user, none), none, "came back");
    assert_eq!(show::still(Some(&HashMap::new()), user, both), none);
    assert_eq!(show::still(None, user, both), both, "no look yet");
}

#[test]
fn a_place_is_for_one_screen() {
    let person = |tracks: usize| -> Person {
        let tracks = vec![json!({ "sid": "TR_1", "source": "SCREEN_SHARE" }); tracks];
        serde_json::from_value(json!({
            "identity": "x", "tracks": tracks,
            "permission": {
                "can_publish": true, "can_subscribe": true,
                "can_publish_sources": ["SCREEN_SHARE", "CAMERA"],
            },
        }))
        .unwrap()
    };
    let camera = Shows::default().with(Show::Camera, true);
    let both = camera.with(Show::Screen, true);
    assert_eq!(person(0).shows(), both);
    assert_eq!(person(2).shows(), both, "one is chosen after the other");
    assert_eq!(person(3).shows(), camera);
}

#[test]
fn a_workspace_with_many_calls_does_not_hold_up_the_others() {
    let workspace = || WorkspaceId::from_uuid(Uuid::now_v7());
    let (many, few, first) = (workspace(), workspace(), workspace());
    let call = |workspace| (workspace, ChannelId::from_uuid(Uuid::now_v7()));
    let mut places: HashSet<Place> = (0..50).map(|_| call(many)).collect();
    places.extend([call(few), call(first)]);
    let order = in_turn(places, &HashSet::from([first]));
    assert_eq!(order.len(), 52);
    assert_eq!(order[0].0, first);
    assert!(order[1..3].iter().any(|(workspace, _)| *workspace == few));
}

/// An app that takes a pass and never says so hears a call that shows nobody it is there.
#[test]
fn nobody_listens_unseen_again_and_again() {
    let livekit = livekit().looking_every(Duration::from_secs(3600));
    let here = (
        WorkspaceId::from_uuid(Uuid::from_u128(1)),
        ChannelId::from_uuid(Uuid::from_u128(2)),
    );
    let user = UserId::from_uuid(Uuid::from_u128(3));
    for _ in 0..SILENT_MOST {
        assert!(livekit.admit(here, user));
        assert!(!livekit.too_long_alone(here, user, false), "just seen");
    }
    assert!(!livekit.admit(here, user));
    livekit.bar(here, user);
    assert!(!livekit.admit(here, user), "leaving does not forget it");
    let other = UserId::from_uuid(Uuid::from_u128(4));
    assert!(livekit.admit(here, other));
}

#[test]
fn who_may_not_speak_sends_no_sound_of_a_screen_either() {
    let shows = Shows::default().with(Show::Screen, true);
    let rights = |speaks| Rights {
        speaks,
        hears: true,
        shows,
    };
    assert!(rights(true).sources().contains(&SCREEN_SOUND));
    assert!(!rights(false).sources().contains(&SCREEN_SOUND));
}
