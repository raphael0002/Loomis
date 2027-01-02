use client::TokenStore;

#[test]
fn saves_loads_and_clears_the_refresh_token() {
    let store: std::sync::Arc<keyring_core::CredentialStore> =
        keyring_core::mock::Store::new().unwrap();
    let tokens = TokenStore::new(&store, "https://loomis.example").unwrap();
    assert_eq!(tokens.load().unwrap(), None);
    tokens.save("refresh-1").unwrap();
    assert_eq!(tokens.load().unwrap().as_deref(), Some("refresh-1"));
    tokens.save("refresh-2").unwrap();
    assert_eq!(tokens.load().unwrap().as_deref(), Some("refresh-2"));
    tokens.clear().unwrap();
    assert_eq!(tokens.load().unwrap(), None);
    tokens.clear().unwrap();
}

#[cfg(windows)]
#[test]
fn round_trips_through_windows_credential_manager() {
    let store: std::sync::Arc<keyring_core::CredentialStore> =
        windows_native_keyring_store::Store::new().unwrap();
    let server = format!("https://loomis-test-{}.example", std::process::id());
    let tokens = TokenStore::new(&store, &server).unwrap();
    tokens.save("refresh-secret").unwrap();
    assert_eq!(tokens.load().unwrap().as_deref(), Some("refresh-secret"));
    let listed = std::process::Command::new("cmdkey")
        .arg("/list")
        .output()
        .unwrap();
    let listed = String::from_utf8_lossy(&listed.stdout);
    assert!(
        listed.contains(&server),
        "entry not visible in Credential Manager:\n{listed}"
    );
    tokens.clear().unwrap();
    assert_eq!(tokens.load().unwrap(), None);
}
