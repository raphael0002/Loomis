use proptest::prelude::*;

use super::*;

#[test]
fn known_days_match_postgres() {
    assert_eq!(Day::from_ymd(1970, 1, 1), Some(Day::from_days(0)));
    assert_eq!(Day::from_ymd(2000, 3, 1), Some(Day::from_days(11_017)));
    assert_eq!(Day::from_ymd(2026, 12, 31), Some(Day::from_days(20_818)));
    assert_eq!(Day::from_ymd(1969, 12, 31), Some(Day::from_days(-1)));
    assert_eq!(Day::from_days(20_818).to_string(), "2026-12-31");
}

#[test]
fn only_real_dates_in_range_parse() {
    assert_eq!("2024-02-29".parse::<Day>().map(Day::ymd), Ok((2024, 2, 29)));
    for bad in [
        "2023-02-29",
        "2026-13-01",
        "2026-00-10",
        "2026-04-31",
        "1899-12-31",
        "3000-01-01",
        "",
        "26-1",
        "2026/01/01",
        "x-1-1",
    ] {
        assert_eq!(bad.parse::<Day>(), Err(DomainError::InvalidDate), "{bad}");
    }
    assert_eq!(
        " 2026-1-5 ".parse::<Day>().map(|d| d.to_string()),
        Ok("2026-01-05".to_owned())
    );
}

#[test]
fn a_day_starts_at_utc_midnight() {
    assert_eq!(Day::from_ms(0), Day::from_days(0));
    assert_eq!(Day::from_ms(86_399_999), Day::from_days(0));
    assert_eq!(Day::from_ms(-1), Day::from_days(-1));
    assert_eq!(Day::from_days(5).plus(-6), Day::from_days(-1));
}

proptest! {
    #[test]
    fn civil_dates_round_trip(days in -25_567_i32..375_000) {
        let day = Day::from_days(days);
        let (y, m, d) = day.ymd();
        prop_assert_eq!(Day::from_ymd(y, m, d), Some(day));
        prop_assert_eq!(day.to_string().parse::<Day>(), Ok(day));
    }
}

#[test]
fn only_days_in_loomis_years_pass_the_check() {
    let first = Day::from_ymd(1900, 1, 1).unwrap();
    let last = Day::from_ymd(2999, 12, 31).unwrap();
    assert_eq!(first.checked(), Ok(first));
    assert_eq!(last.checked(), Ok(last));
    for bad in [
        first.plus(-1),
        last.plus(1),
        Day::from_days(i32::MAX),
        Day::from_days(i32::MIN),
    ] {
        assert_eq!(
            bad.checked(),
            Err(DomainError::InvalidDate),
            "{}",
            bad.days()
        );
    }
    // Any day, even one a client made up, converts without overflowing.
    let _ = Day::from_days(i32::MAX).ymd();
    let _ = Day::from_days(i32::MIN).ymd();
}

#[test]
fn a_form_reads_a_day_in_words_or_figures() {
    let today: Day = "2026-12-24".parse().unwrap();
    assert_eq!(parse_day(" Today ", today), Ok(today));
    assert_eq!(parse_day("yesterday", today), Ok(today.plus(-1)));
    assert_eq!(parse_day("2027-01-05", today), Ok(today.plus(12)));
    for text in ["", "tomorrowish", "2027-02-30", "5/1"] {
        assert_eq!(
            parse_day(text, today),
            Err(DomainError::InvalidDate),
            "{text}"
        );
    }
}

#[test]
fn a_day_is_also_typed_in_words() {
    let today: Day = "2026-12-24".parse().unwrap();
    let day = |text: &str| parse_day(text, today).map(|day| day.to_string()).ok();
    for (text, wanted) in [
        ("tomorrow", "2026-12-25"),
        ("Dec 31", "2026-12-31"),
        ("31 december", "2026-12-31"),
        ("Thu, Dec 31, 2026", "2026-12-31"),
        ("Thursday, December 31 2026", "2026-12-31"),
        // Without a year: the nearest one.
        ("Jan 5", "2027-01-05"),
        ("Sept 1", "2026-09-01"),
        ("may 5 2031", "2031-05-05"),
    ] {
        assert_eq!(day(text).as_deref(), Some(wanted), "{text}");
    }
    for text in [
        "dec",
        "31",
        "Dec 31 30",
        "Dec Jan 3",
        "Feb 30",
        "Dec 31 lunch",
        "de 3",
        "mon",
    ] {
        assert_eq!(day(text), None, "{text}");
    }
}
