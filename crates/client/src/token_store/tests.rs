#![cfg(windows)]
use super::*;

/// In names of its own: the sign-ins of the Loomis on this computer stay.
#[test]
fn only_the_named_programs_sign_ins_are_forgotten() {
    let store: Arc<CredentialStore> = windows_native_keyring_store::Store::new().unwrap();
    let (ours, others) = ["", "-other"]
        .map(|end| format!("loomis-test-{}{end}", uuid::Uuid::now_v7()))
        .into();
    let entry = |service: &str, user: &str| Entry::new_in_store(&store, service, user).unwrap();
    let first = entry(&ours, "default@https://loomis.example.com");
    let second = entry(&ours, "me@http://127.0.0.1:8080");
    let other = entry(&others, "default@https://loomis.example.com");
    for entry in [&first, &second, &other] {
        entry.set_password("a token").unwrap();
    }
    forget(&store, &ours).unwrap();
    assert!(matches!(first.get_password(), Err(Error::NoEntry)));
    assert!(matches!(second.get_password(), Err(Error::NoEntry)));
    let kept = other.get_password();
    other.delete_credential().unwrap();
    assert_eq!(kept.unwrap(), "a token");
    forget(&store, &ours).unwrap();
}
