use super::named_domains;

#[test]
fn domains_are_read_however_they_are_split() {
    let read = |text| named_domains(text).unwrap();
    assert_eq!(
        read("acme.com, @Acme.org;acme.net  acme.com"),
        ["acme.com", "acme.net", "acme.org"]
    );
    assert!(read(" , ").is_empty(), "every address gets in");
}

#[test]
fn a_wrong_domain_is_named() {
    let wrong = |text: &str| named_domains(text).unwrap_err();
    assert_eq!(
        wrong("acme.com, gmail.com"),
        "\u{201c}gmail.com\u{201d} cannot be used. Type a domain that only your company has, such as \
         acme.com."
    );
    assert!(wrong("acme").starts_with("\u{201c}acme\u{201d}"));
    let many: Vec<_> = (0..11).map(|n| format!("a{n}.com")).collect();
    assert_eq!(wrong(&many.join(" ")), "Name at most 10 domains.");
}
