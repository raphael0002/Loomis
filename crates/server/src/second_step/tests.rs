use super::*;

/// RFC 6238, appendix B, for SHA-1: the last six of its eight digits.
#[test]
fn the_codes_are_those_of_the_standard() {
    let secret = b"12345678901234567890";
    for (at, shown) in [
        (59, 287_082),
        (1_111_111_109, 81_804),
        (1_111_111_111, 50_471),
        (1_234_567_890, 5_924),
        (2_000_000_000, 279_037),
        (20_000_000_000, 353_130),
    ] {
        assert_eq!(code(secret, at / STEP), shown, "{at}");
    }
}

#[test]
fn a_code_is_good_for_about_now_and_once() {
    let secret = b"12345678901234567890";
    let now = 1_111_111_111;
    let step = now / STEP;
    for near in [step - 1, step, step + 1] {
        assert_eq!(step_of(secret, code(secret, near), now, 0), Some(near));
        assert_eq!(step_of(secret, code(secret, near), now, near), None, "used");
    }
    for far in [step - 2, step + 2] {
        assert_eq!(step_of(secret, code(secret, far), now, 0), None);
    }
}

#[test]
fn base32_is_what_the_apps_read() {
    assert_eq!(base32(b""), "");
    assert_eq!(base32(b"f"), "MY");
    assert_eq!(base32(b"foobar"), "MZXW6YTBOI");
    assert_eq!(
        base32(b"12345678901234567890"),
        "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ"
    );
}

#[test]
fn only_six_digits_are_a_code() {
    assert_eq!(digits("012 345"), Some(12_345));
    for wrong in ["12345", "1234567", "12345a", "+12345", "１２３４５６", ""] {
        assert_eq!(digits(wrong), None, "{wrong}");
    }
    assert_eq!(plain_spare("abcd-EFGH-2345-6789"), "ABCDEFGH23456789");
}

#[test]
fn a_secret_opens_for_its_person_alone() {
    offer_second_step("a key for tests, which nobody uses").unwrap();
    assert!(offer_second_step("short").is_err());
    let user = domain::UserId::from_uuid(uuid::Uuid::now_v7());
    let other = domain::UserId::from_uuid(uuid::Uuid::now_v7());
    let sealed = close(user, b"secret of the phone").unwrap();
    assert!(!sealed.windows(6).any(|part| part == b"secret"));
    assert_eq!(open(user, sealed.clone()).unwrap(), b"secret of the phone");
    assert!(open(other, sealed.clone()).is_err());
    assert!(open(user, sealed[..5].to_vec()).is_err());
}

#[test]
fn each_wrong_code_after_the_fifth_doubles_the_wait() {
    let waits = [0, 4, 5, 6, 7, 8, 9, 10, i16::MAX].map(rest_after);
    assert_eq!(waits, [0, 0, 15, 30, 60, 120, 240, 240, 240]);
}
