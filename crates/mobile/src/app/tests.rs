use uuid::Uuid;

use super::{
    files::{TOO_BIG, look, not_added},
    *,
};

#[test]
fn signing_in_again_goes_back_to_the_workspace_that_ended() {
    let id = |n: u128| WorkspaceId::from_uuid(Uuid::from_u128(n));
    let spaces = [(1, "Acme"), (2, "Beta")].map(|(n, name)| WorkspaceChoice {
        id: id(n),
        name: name.into(),
        mark: Mark::of(id(n), None, None),
        role: None,
        needs: None,
    });
    let opens = |before| opening(&spaces, before).map(|space| space.name.as_str());
    assert_eq!(opens(Some(id(2))), Some("Beta"));
    assert_eq!(opens(None), Some("Acme"));
    // No longer a member there.
    assert_eq!(opens(Some(id(9))), Some("Acme"));
    assert!(opening(&[], Some(id(1))).is_none());
}

#[test]
fn a_file_is_checked_before_it_is_sent() {
    let dir = std::env::temp_dir().join(format!("loomis-files-{}", Uuid::now_v7()));
    std::fs::create_dir_all(&dir).unwrap();
    let read = |name: &str, bytes: &[u8]| {
        let path = dir.join("picked");
        std::fs::write(&path, bytes).unwrap();
        look(name, &path)
    };
    assert_eq!(read("plan.pdf", b"%PDF"), Ok(()));
    assert_eq!(read("plan.pdf", b""), Err("it is empty"));
    assert_eq!(read("setup.exe", b"hello"), Err("programs cannot be sent"));
    let big = std::fs::File::create(dir.join("big")).unwrap();
    big.set_len(u64::try_from(domain::FILE_MAX_BYTES).unwrap() + 1)
        .unwrap();
    assert_eq!(look("film.mp4", &dir.join("big")), Err(TOO_BIG));
    let missing = look("plan.pdf", &dir.join("nowhere"));
    assert_eq!(missing, Err("it could not be read"));
    assert_eq!(
        not_added("film.mp4", TOO_BIG),
        "“film.mp4” was not added: files can be at most 100 MB."
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_missing_page_is_looked_at_again_only_while_up_to_date() {
    assert_eq!(settles_in(None), None, "offline, time decides nothing");
    let left = settles_in(Some(Instant::now())).unwrap();
    assert!(left > Duration::ZERO && left <= SETTLES, "{left:?}");
    let long_ago = Instant::now().checked_sub(SETTLES);
    assert_eq!(settles_in(long_ago), Some(Duration::ZERO));
}

#[test]
fn an_older_server_is_not_called_unreachable() {
    assert_eq!(
        no_choices("did not load", &AuthError::Server(404)),
        "Your email choices did not load: this server is older than the app and needs an update."
    );
    assert_eq!(
        no_choices("were not changed", &AuthError::Server(401)),
        "Your email choices were not changed: your sign-in had to be renewed. Try again."
    );
    assert_eq!(
        no_choices("did not load", &AuthError::Server(503)),
        format!("Your email choices did not load: {NO_ANSWER}.")
    );
}

#[test]
fn a_refused_rule_says_who_would_be_locked_out() {
    let said = |op: Op, code| {
        refusal(&Rejection {
            mutation: Uuid::nil(),
            code,
            op,
        })
    };
    let rules = || Op::SetEntryRules {
        email_domains: vec!["acme.com".into()],
        session_days: None,
        second_step: true,
    };
    let locked = said(rules(), RejectCode::Conflict);
    assert!(
        locked.starts_with("You or an owner could not get in"),
        "{locked}"
    );
    assert!(said(rules(), RejectCode::Invalid).ends_with("stays as it was."));
    let user = UserId::from_uuid(Uuid::nil());
    let reset = said(Op::ResetSecondStep { user }, RejectCode::Forbidden);
    assert!(reset.contains("another workspace"), "{reset}");
    // Anything else is said as before.
    let other = said(Op::SignOutMember { user }, RejectCode::Forbidden);
    assert_eq!(
        other,
        "You're not allowed to do that here. The change was undone."
    );
}

#[test]
fn a_wrong_code_says_what_to_do() {
    let said = |status| entry::not_passed("The code was not checked", &AuthError::Server(status));
    assert!(said(403).starts_with("That code is not right"));
    assert_eq!(
        said(429),
        "Too many wrong codes. Wait a while, or use a spare code."
    );
    assert!(said(503).starts_with("This server cannot keep a second step"));
    assert_eq!(
        entry::not_passed("The code was not checked", &AuthError::Timeout),
        format!("The code was not checked: {NO_ANSWER}.")
    );
}
