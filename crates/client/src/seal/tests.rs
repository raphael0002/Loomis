use keyring_core::{Entry, Error};

use super::*;

fn store() -> Arc<CredentialStore> {
    keyring_core::mock::Store::new().unwrap()
}

#[test]
fn only_the_same_key_opens_what_was_sealed() {
    let store = store();
    let seal = Seal::of(&store, "default").unwrap();
    let sealed = seal.close(b"Launch on Friday".to_vec()).unwrap();
    assert!(!sealed.windows(6).any(|part| part == b"Launch"));
    assert_ne!(
        sealed,
        seal.close(b"Launch on Friday".to_vec()).unwrap(),
        "twice the same does not look the same"
    );
    let again = Seal::of(&store, "default").unwrap();
    assert_eq!(again.open(sealed.clone()).unwrap(), b"Launch on Friday");

    let other = Seal::of(&store, "work").unwrap();
    assert!(other.open(sealed.clone()).is_err());
    for at in [0, NONCE_LEN, sealed.len() - 1] {
        let mut changed = sealed.clone();
        changed[at] ^= 1;
        assert!(seal.open(changed).is_err(), "{at}");
    }
    assert!(seal.open(vec![1, 2, 3]).is_err());
}

#[test]
fn a_safe_that_does_not_answer_gets_no_new_key() {
    let store = store();
    let entry = Entry::new_in_store(&store, "Loomis", "offline:default").unwrap();
    let cred = entry.as_any().downcast_ref::<keyring_core::mock::Cred>();
    cred.unwrap()
        .set_error(Error::NoStorageAccess("locked".into()));
    assert!(Seal::of(&store, "default").is_err());
}
