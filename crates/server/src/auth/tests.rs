use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};

use super::*;

const NOW: u64 = 1_800_000_000;

fn provider() -> OidcProvider {
    OidcProvider::google("client-1".into(), "secret".into())
}

fn jwt(claims: &Value) -> String {
    let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"RS256","typ":"JWT"}"#);
    let payload = URL_SAFE_NO_PAD.encode(claims.to_string());
    format!("{header}.{payload}.c2lnbmF0dXJl")
}

fn claims() -> Value {
    json!({
        "iss": "https://accounts.google.com",
        "aud": "client-1",
        "sub": "1234567890",
        "email": "Ada@Example.com",
        "email_verified": true,
        "exp": NOW + 600,
        "nonce": "n-1",
    })
}

fn verify(claims: &Value) -> Result<Identity, AuthError> {
    verify_id_token(&jwt(claims), &provider(), "n-1", NOW)
}

#[test]
fn accepts_a_valid_token_and_lowercases_the_email() {
    let identity = verify(&claims()).unwrap();
    assert_eq!(identity.subject, "1234567890");
    assert_eq!(identity.email, "ada@example.com");
}

#[test]
fn accepts_both_google_issuer_forms_and_audience_arrays_with_azp() {
    let mut c = claims();
    c["iss"] = json!("accounts.google.com");
    assert!(verify(&c).is_ok());
    c["aud"] = json!(["other", "client-1"]);
    assert!(verify(&c).is_err(), "multiple audiences need azp");
    c["azp"] = json!("client-1");
    assert!(verify(&c).is_ok());
    c["azp"] = json!("other");
    assert!(verify(&c).is_err());
}

#[test]
fn rejects_each_bad_claim() {
    let cases: [(&str, Value); 6] = [
        ("iss", json!("https://evil.example")),
        ("aud", json!("someone-else")),
        ("exp", json!(NOW)),
        ("nonce", json!("n-2")),
        ("email_verified", json!(false)),
        ("sub", json!("")),
    ];
    for (field, value) in cases {
        let mut c = claims();
        c[field] = value;
        assert!(
            matches!(verify(&c), Err(AuthError::InvalidIdToken(_))),
            "{field}"
        );
    }
    for field in [
        "iss",
        "aud",
        "exp",
        "nonce",
        "email",
        "email_verified",
        "sub",
    ] {
        let mut c = claims();
        c.as_object_mut().unwrap().remove(field);
        assert!(
            matches!(verify(&c), Err(AuthError::InvalidIdToken(_))),
            "missing {field}"
        );
    }
}

#[test]
fn rejects_malformed_tokens() {
    for token in [
        "",
        "a.b",
        "a.b.c.d",
        "x.!!!.y",
        &format!("x.{}.y", URL_SAFE_NO_PAD.encode("[1]")),
    ] {
        assert!(
            matches!(
                verify_id_token(token, &provider(), "n-1", NOW),
                Err(AuthError::InvalidIdToken(_))
            ),
            "{token}"
        );
    }
}

#[test]
fn tokens_are_random_and_hashes_are_sha256() {
    let (a, b) = (new_token().unwrap(), new_token().unwrap());
    assert_ne!(a, b);
    assert_eq!(a.len(), 43);
    assert_eq!(
        hash_token("abc"),
        [
            0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae,
            0x22, 0x23, 0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c, 0xb4, 0x10, 0xff, 0x61,
            0xf2, 0x00, 0x15, 0xad
        ]
    );
}

#[test]
fn only_loopback_callbacks_are_allowed() {
    assert!(check_redirect("http://127.0.0.1:53111/callback").is_ok());
    for bad in [
        "https://127.0.0.1:53111/callback",
        "http://localhost:53111/callback",
        "http://127.0.0.1/callback",
        "http://127.0.0.1:53111/other",
        "http://127.0.0.1:53111/callback?x=1",
        "http://evil.example:53111/callback",
        "not a url",
    ] {
        assert!(check_redirect(bad).is_err(), "{bad}");
    }
}

const TENANT: &str = "72f988bf-86f1-41af-91ab-2d7cd011db47";

fn microsoft(tenant: &str) -> OidcProvider {
    OidcProvider::microsoft("ms-client".into(), None, tenant)
}

fn microsoft_claims() -> Value {
    json!({
        "iss": format!("https://login.microsoftonline.com/{TENANT}/v2.0"),
        "tid": TENANT,
        "aud": "ms-client",
        "sub": "ms-sub-1",
        "email": "Grace@Contoso.com",
        "xms_edov": true,
        "name": "Grace Hopper",
        "exp": NOW + 600,
        "nonce": "n-1",
    })
}

fn verify_ms(claims: &Value, tenant: &str) -> Result<Identity, AuthError> {
    verify_id_token(&jwt(claims), &microsoft(tenant), "n-1", NOW)
}

#[test]
fn microsoft_work_accounts_need_a_verified_email_domain() {
    let identity = verify_ms(&microsoft_claims(), "common").unwrap();
    assert_eq!(identity.email, "grace@contoso.com");
    assert_eq!(identity.name.as_deref(), Some("Grace Hopper"));
    let mut c = microsoft_claims();
    c.as_object_mut().unwrap().remove("xms_edov");
    assert!(verify_ms(&c, "common").is_err(), "nOAuth: unverified email");
    c["xms_edov"] = json!(false);
    assert!(verify_ms(&c, "common").is_err());
}

#[test]
fn microsoft_issuer_is_bound_to_the_tokens_own_tenant() {
    let mut c = microsoft_claims();
    c["iss"] = json!("https://login.microsoftonline.com/00000000-0000-0000-0000-000000000001/v2.0");
    assert!(verify_ms(&c, "common").is_err(), "issuer of another tenant");
    let mut c = microsoft_claims();
    c.as_object_mut().unwrap().remove("tid");
    assert!(verify_ms(&c, "common").is_err(), "no tenant");
    assert!(verify_ms(&microsoft_claims(), TENANT).is_ok());
    assert!(
        verify_ms(&microsoft_claims(), "00000000-0000-0000-0000-000000000002").is_err(),
        "a single-tenant server refuses other tenants"
    );
    assert!(verify_ms(&microsoft_claims(), "organizations").is_ok());
    assert!(verify_ms(&microsoft_claims(), "consumers").is_err());
}

#[test]
fn microsoft_personal_accounts_own_their_email() {
    let consumer = "9188040d-6c67-4c5b-b112-36a304b66dad";
    let mut c = microsoft_claims();
    c["tid"] = json!(consumer);
    c["iss"] = json!(format!("https://login.microsoftonline.com/{consumer}/v2.0"));
    c.as_object_mut().unwrap().remove("xms_edov");
    assert!(verify_ms(&c, "common").is_ok());
    assert!(verify_ms(&c, "consumers").is_ok());
    assert!(verify_ms(&c, "organizations").is_err());
}

#[test]
fn google_still_needs_email_verified() {
    let mut c = claims();
    c["xms_edov"] = json!(true);
    c.as_object_mut().unwrap().remove("email_verified");
    assert!(verify(&c).is_err());
}

#[test]
fn a_token_without_an_email_says_so() {
    let mut c = microsoft_claims();
    c.as_object_mut().unwrap().remove("email");
    assert!(matches!(
        verify_ms(&c, "common"),
        Err(AuthError::InvalidIdToken("email"))
    ));
}
