use super::*;

const NOW: u64 = 1_800_000_000;

fn sheet() -> AccountSheet {
    AccountSheet::new("app".into(), "android".into())
}

#[test]
fn a_number_is_spent_once_and_within_five_minutes() {
    let (signer, sheet) = (Signer::new().unwrap(), sheet());
    let number = new_number(&signer, NOW).unwrap();
    assert_ne!(number, new_number(&signer, NOW).unwrap());
    let spend = |number: &str, now| sheet.spend(&signer, number, now).is_ok();
    assert!(!spend(&number, NOW + 300), "too late");
    assert!(spend(&number, NOW + 299));
    assert!(!spend(&number, NOW + 299), "used");

    let other = Signer::new().unwrap();
    assert!(!spend(&new_number(&other, NOW).unwrap(), NOW), "not ours");
    let fresh = new_number(&signer, NOW).unwrap();
    let later = fresh.replace(&(NOW + 300).to_string(), &(NOW + 900).to_string());
    assert_ne!(fresh, later);
    assert!(!spend(&later, NOW + 600), "a longer life was written in");
}

#[test]
fn a_file_links_signature_is_no_number() {
    let (signer, sheet) = (Signer::new().unwrap(), sheet());
    let link = signer.sealed(&format!("0199.0198.0197.{}", NOW + 300));
    assert!(signer.opened(&link).is_some(), "genuine, but for a file");
    assert!(sheet.spend(&signer, &link, NOW).is_err());
}

#[test]
fn used_numbers_are_forgotten_once_they_are_too_old_anyway() {
    let (signer, sheet) = (Signer::new().unwrap(), sheet());
    for at in [NOW, NOW, NOW + 200, NOW + 400] {
        let number = new_number(&signer, at).unwrap();
        sheet.spend(&signer, &number, at).unwrap();
    }
    assert_eq!(sheet.used.lock().unwrap().len(), 2);
}

#[test]
fn google_says_how_long_its_keys_are_good() {
    let life = |value: &str| {
        let mut headers = HeaderMap::new();
        headers.insert(CACHE_CONTROL, value.parse().unwrap());
        max_age(&headers)
    };
    let hour = Duration::from_secs(3600);
    assert_eq!(life("public, max-age=3600, must-revalidate"), hour);
    assert_eq!(life("Max-Age=3600"), hour);
    for none in ["no-cache", "max-age=soon", "s-maxage=3600", "max-age=-1"] {
        assert_eq!(life(none), Duration::ZERO, "{none}");
    }
    assert_eq!(life("max-age=18446744073709551615"), DAY, "never for ever");
    assert_eq!(max_age(&HeaderMap::new()), Duration::ZERO);
}
