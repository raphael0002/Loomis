use super::*;

#[test]
fn a_typed_address_is_completed() {
    for (typed, full) in [
        ("loomis.example.com", "https://loomis.example.com"),
        (
            " https://loomis.example.com/ ",
            "https://loomis.example.com",
        ),
        ("localhost:8080", "http://localhost:8080"),
        ("127.0.0.1", "http://127.0.0.1"),
        ("localhost.example.com", "https://localhost.example.com"),
    ] {
        assert_eq!(address(typed), full);
    }
}

#[test]
fn the_hosted_server_is_one_the_apps_accept() {
    assert_eq!(address(HOSTED_SERVER), HOSTED_SERVER);
    assert!(crate::Auth::new(HOSTED_SERVER).is_ok());
}
