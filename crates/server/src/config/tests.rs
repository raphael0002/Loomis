use super::*;

fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
    move |key| {
        pairs
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| (*v).to_owned())
    }
}

#[test]
fn defaults_listen_to_loopback() {
    let config = Config::from_lookup(env(&[("DATABASE_URL", "postgres://x")])).unwrap();
    assert_eq!(config.database_url, "postgres://x");
    assert_eq!(config.listen.to_string(), "127.0.0.1:8080");
}

#[test]
fn reads_listen_address() {
    let pairs = [
        ("DATABASE_URL", "postgres://x"),
        ("LOOMIS_LISTEN", "0.0.0.0:9000"),
    ];
    assert_eq!(
        Config::from_lookup(env(&pairs)).unwrap().listen.to_string(),
        "0.0.0.0:9000"
    );
}

#[test]
fn rejects_missing_and_invalid_values() {
    assert!(matches!(
        Config::from_lookup(env(&[])),
        Err(ConfigError::Missing("DATABASE_URL"))
    ));
    let pairs = [("DATABASE_URL", "postgres://x"), ("LOOMIS_LISTEN", "nope")];
    assert!(matches!(
        Config::from_lookup(env(&pairs)),
        Err(ConfigError::Invalid("LOOMIS_LISTEN"))
    ));
}

#[test]
fn google_sign_in_needs_both_id_and_secret() {
    let none = Config::from_lookup(env(&[("DATABASE_URL", "postgres://x")])).unwrap();
    assert!(none.google.is_none());
    let both = [
        ("DATABASE_URL", "x"),
        ("GOOGLE_CLIENT_ID", "id"),
        ("GOOGLE_CLIENT_SECRET", "s"),
    ];
    let google = Config::from_lookup(env(&both)).unwrap().google.unwrap();
    assert_eq!(google.client_id, "id");
    assert_eq!(google.client_secret, "s");
    let only_id = [("DATABASE_URL", "x"), ("GOOGLE_CLIENT_ID", "id")];
    assert!(matches!(
        Config::from_lookup(env(&only_id)),
        Err(ConfigError::Missing("GOOGLE_CLIENT_SECRET"))
    ));
    let only_secret = [("DATABASE_URL", "x"), ("GOOGLE_CLIENT_SECRET", "s")];
    assert!(matches!(
        Config::from_lookup(env(&only_secret)),
        Err(ConfigError::Missing("GOOGLE_CLIENT_ID"))
    ));
}

#[cfg(feature = "dev-oidc")]
#[test]
fn dev_sign_in_points_at_a_local_identity_provider() {
    let pairs = [
        ("DATABASE_URL", "x"),
        ("DEV_OIDC_URL", "http://127.0.0.1:8090"),
    ];
    let dev = Config::from_lookup(env(&pairs)).unwrap().google.unwrap();
    assert_eq!(dev.authorize_url, "http://127.0.0.1:8090/authorize");
    assert_eq!(dev.token_url, "http://127.0.0.1:8090/token");
    assert_eq!(dev.issuers, ["http://127.0.0.1:8090"]);
}

#[cfg(feature = "dev-oidc")]
#[test]
fn dev_sign_in_stays_on_this_machine() {
    for (listen, idp) in [
        ("0.0.0.0:8080", "http://127.0.0.1:8090"),
        ("127.0.0.1:8080", "http://idp.example:8090"),
        ("127.0.0.1:8080", "https://127.0.0.1@idp.example"),
        ("127.0.0.1:8080", "not a url"),
        ("127.0.0.1:8080", "http://:secret@127.0.0.1:8090"),
    ] {
        let pairs = [
            ("DATABASE_URL", "x"),
            ("LOOMIS_LISTEN", listen),
            ("DEV_OIDC_URL", idp),
        ];
        assert!(
            matches!(
                Config::from_lookup(env(&pairs)),
                Err(ConfigError::Invalid("DEV_OIDC_URL"))
            ),
            "{listen} {idp}"
        );
    }
    let both = [
        ("DATABASE_URL", "x"),
        ("GOOGLE_CLIENT_ID", "id"),
        ("GOOGLE_CLIENT_SECRET", "s"),
        ("DEV_OIDC_URL", "http://127.0.0.1:8090"),
    ];
    assert!(matches!(
        Config::from_lookup(env(&both)),
        Err(ConfigError::Invalid("DEV_OIDC_URL"))
    ));
}

#[cfg(not(feature = "dev-oidc"))]
#[test]
fn dev_sign_in_needs_the_build_feature() {
    let pairs = [
        ("DATABASE_URL", "x"),
        ("DEV_OIDC_URL", "http://127.0.0.1:8090"),
    ];
    assert!(Config::from_lookup(env(&pairs)).unwrap().google.is_none());
}

#[test]
fn an_empty_value_counts_as_unset() {
    let blank = [
        ("DATABASE_URL", "x"),
        ("LOOMIS_LISTEN", ""),
        ("GOOGLE_CLIENT_ID", ""),
        ("GOOGLE_CLIENT_SECRET", ""),
    ];
    let config = Config::from_lookup(env(&blank)).unwrap();
    assert!(
        config.google.is_none(),
        "a blank env file line is not a provider"
    );
    assert_eq!(config.listen.to_string(), DEFAULT_LISTEN);
    assert!(matches!(
        Config::from_lookup(env(&[("DATABASE_URL", "")])),
        Err(ConfigError::Missing("DATABASE_URL"))
    ));
}

#[test]
fn microsoft_sign_in_needs_an_id_and_defaults_to_any_tenant() {
    let none = Config::from_lookup(env(&[("DATABASE_URL", "x")])).unwrap();
    assert!(none.microsoft.is_none());
    let public = [("DATABASE_URL", "x"), ("MICROSOFT_CLIENT_ID", "ms")];
    let microsoft = Config::from_lookup(env(&public))
        .unwrap()
        .microsoft
        .unwrap();
    assert_eq!(microsoft.client_id, "ms");
    assert_eq!(microsoft.client_secret, "", "public client: PKCE only");
    assert_eq!(
        microsoft.authorize_url,
        "https://login.microsoftonline.com/common/oauth2/v2.0/authorize"
    );
    let tenant = [
        ("DATABASE_URL", "x"),
        ("MICROSOFT_CLIENT_ID", "ms"),
        ("MICROSOFT_CLIENT_SECRET", "s"),
        ("MICROSOFT_TENANT", "organizations"),
    ];
    let microsoft = Config::from_lookup(env(&tenant))
        .unwrap()
        .microsoft
        .unwrap();
    assert_eq!(microsoft.client_secret, "s");
    assert_eq!(
        microsoft.token_url,
        "https://login.microsoftonline.com/organizations/oauth2/v2.0/token"
    );
    for bad in ["", "a/b", "../x", "evil.example?"] {
        let pairs = [
            ("DATABASE_URL", "x"),
            ("MICROSOFT_CLIENT_ID", "ms"),
            ("MICROSOFT_TENANT", bad),
        ];
        let result = Config::from_lookup(env(&pairs));
        assert!(
            bad.is_empty() || matches!(result, Err(ConfigError::Invalid("MICROSOFT_TENANT"))),
            "{bad}"
        );
    }
    let orphan = [("DATABASE_URL", "x"), ("MICROSOFT_CLIENT_SECRET", "s")];
    assert!(matches!(
        Config::from_lookup(env(&orphan)),
        Err(ConfigError::Missing("MICROSOFT_CLIENT_ID"))
    ));
}

#[test]
fn a_broken_firebase_key_stops_the_start_and_none_turns_push_off() {
    let base = ("DATABASE_URL", "postgres://x");
    let config = Config::from_lookup(env(&[base])).unwrap();
    assert!(config.firebase.is_none());
    let nonsense =
        r#"{"project_id":"p","client_email":"a@b","private_key":"nope","token_uri":"https://x"}"#;
    for broken in ["{}", "not json", nonsense] {
        let config = Config::from_lookup(env(&[base, ("FIREBASE_SERVICE_ACCOUNT", broken)]));
        assert!(matches!(
            config,
            Err(ConfigError::Invalid("FIREBASE_SERVICE_ACCOUNT"))
        ));
    }
}

#[test]
fn voice_needs_all_four_settings_and_two_addresses() {
    let base = ("DATABASE_URL", "postgres://x");
    let all = [
        base,
        ("LIVEKIT_URL", "wss://voice.example"),
        ("LIVEKIT_API_URL", "http://livekit:7880"),
        ("LIVEKIT_KEY", "key"),
        ("LIVEKIT_SECRET", "secret"),
    ];
    let config = |pairs: &[(&str, &str)]| Config::from_lookup(env(pairs));
    assert!(config(&all).unwrap().livekit.is_some());
    assert!(config(&[base]).unwrap().livekit.is_none());
    for left_out in 1..all.len() {
        let mut some = all.to_vec();
        some[left_out].1 = "";
        assert!(config(&some).unwrap().livekit.is_none(), "{left_out}");
    }
    for (which, address) in [(1, "https://voice.example"), (1, "voice"), (2, "wss://x")] {
        let mut wrong = all.to_vec();
        wrong[which].1 = address;
        assert!(
            matches!(config(&wrong), Err(ConfigError::Invalid(_))),
            "{address}"
        );
    }
}

#[test]
fn googles_account_sheet_needs_both_of_its_client_ids() {
    let sheet = |more: &[(&str, &str)]| {
        let mut pairs = vec![
            ("DATABASE_URL", "x"),
            ("GOOGLE_CLIENT_ID", "id"),
            ("GOOGLE_CLIENT_SECRET", "s"),
        ];
        pairs.extend(more);
        let google = Config::from_lookup(env(&pairs)).unwrap().google.unwrap();
        google.sheet.map(|sheet| sheet.client_id)
    };
    let (app, android) = (
        ("GOOGLE_APP_CLIENT_ID", "web"),
        ("GOOGLE_ANDROID_CLIENT_ID", "phone"),
    );
    assert_eq!(sheet(&[app, android]).as_deref(), Some("web"));
    for part in [&[app][..], &[android], &[]] {
        assert!(sheet(part).is_none(), "{part:?}");
    }
    let alone = [("DATABASE_URL", "x"), app, android];
    assert!(Config::from_lookup(env(&alone)).unwrap().google.is_none());
}
