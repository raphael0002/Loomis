use super::*;

#[test]
fn the_base_url_keeps_no_trailing_slash() {
    let api = Api::new("http://127.0.0.1:8080/", "token").unwrap();
    assert_eq!(api.base, "http://127.0.0.1:8080");
    assert_eq!(api.token, "token");
}

#[test]
fn a_refusal_reads_as_its_status_and_text() {
    let error = ApiError::Refused {
        status: 401,
        body: "unauthorized".to_owned(),
    };
    assert_eq!(error.to_string(), "server refused (401): unauthorized");
}

#[test]
fn the_token_goes_only_over_https_or_to_this_computer() {
    for base in [
        "https://loomis.example",
        "http://localhost:8080",
        "http://[::1]:8080",
    ] {
        assert!(Api::new(base, "token").is_ok(), "{base}");
    }
    for base in [
        "http://loomis.example",
        "http://127.0.0.1.loomis.example",
        "ftp://localhost",
        "loomis",
    ] {
        assert!(Api::new(base, "token").is_err(), "{base}");
    }
}
