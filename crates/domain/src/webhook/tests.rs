use super::*;

#[test]
fn only_https_addresses_with_a_host_are_taken() {
    let slack = "https://hooks.slack.com/services/T0/B0/x";
    assert_eq!(hook_url(&format!("  {slack}\n")), Ok(slack));
    assert_eq!(hook_url("HTTPS://example.com"), Ok("HTTPS://example.com"));
    for wrong in [
        "",
        "example.com/hook",
        "http://example.com/hook",
        "https://",
        "https:///hook",
        "https://?x",
        "https://me:secret@example.com/hook",
        "https://example.com/a b",
        "https://example.com/a\nb",
        "file:///etc/passwd",
        "é",
    ] {
        assert_eq!(hook_url(wrong), Err(DomainError::InvalidUrl), "{wrong:?}");
    }
}

#[test]
fn an_address_is_at_most_500_characters() {
    let fits = format!("https://example.com/{}", "a".repeat(HOOK_URL_MAX - 20));
    assert_eq!(hook_url(&fits), Ok(fits.as_str()));
    assert!(hook_url(&format!("{fits}a")).is_err());
}
