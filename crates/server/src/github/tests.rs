use super::*;

/// GitHub's own example: "Validating webhook deliveries".
const SECRET: &str = "It's a Secret to Everybody";
const BODY: &[u8] = b"Hello, World!";
const SIGNATURE: &str = "sha256=757107ea0eb2509fc211221cce984b8a37570b6d7586c22c46f4379c8b043e17";

#[test]
fn githubs_example_signature_verifies() {
    let upper = SIGNATURE.to_uppercase().replace("SHA256=", "sha256=");
    for header in [SIGNATURE, &upper] {
        assert!(signed(SECRET, BODY, &signature(header).unwrap()));
    }
}

#[test]
fn anything_else_is_unsigned() {
    let flipped = SIGNATURE.replace("757107", "757108");
    let short = &SIGNATURE[..SIGNATURE.len() - 2];
    let bare = SIGNATURE.trim_start_matches("sha256=");
    for header in [short, bare, "sha256=zz", ""] {
        assert!(signature(header).is_none(), "{header:?}");
    }
    assert!(!signed(SECRET, BODY, &signature(&flipped).unwrap()));
    let tag = signature(SIGNATURE).unwrap();
    assert!(!signed("another secret, long enough to pass", BODY, &tag));
    assert!(!signed(SECRET, b"Hello, World?", &tag));
}

#[test]
fn only_branches_and_known_events_are_read() {
    let tag =
        br#"{"ref":"v1","ref_type":"tag","repository":{"html_url":"u","default_branch":"main"}}"#;
    assert!(matches!(parse("create", tag), Ok(Event::Ignored)));
    assert!(matches!(parse("ping", b"{}"), Ok(Event::Ignored)));
    assert!(matches!(parse("issues", b"not json"), Ok(Event::Ignored)));
    assert!(matches!(
        parse("push", b"not json"),
        Err(HookError::Malformed)
    ));
    let branch = br#"{"ref":"web-1-x","ref_type":"branch","repository":{"html_url":"https://github.com/a/b","default_branch":"main"}}"#;
    let Ok(Event::Branch { name, created }) = parse("delete", branch) else {
        panic!("a branch");
    };
    assert_eq!((name.as_str(), created), ("web-1-x", false));
}

#[test]
fn branch_names_are_encoded_into_one_path() {
    assert_eq!(url_path("feat/web-1_x.y~z"), "feat/web-1_x.y~z");
    assert_eq!(url_path("web-1 #2?a=b%"), "web-1%20%232%3Fa%3Db%25");
    assert_eq!(url_path("caf\u{e9}"), "caf%C3%A9");
}

#[test]
fn only_full_commit_ids_link() {
    assert!(commit_id(&"a1".repeat(20)));
    assert!(commit_id(&"F0".repeat(32)));
    for bad in ["a1b2c3d", "", "../../evil", &"g".repeat(40)] {
        assert!(!commit_id(bad), "{bad}");
    }
}
