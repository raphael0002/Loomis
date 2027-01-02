use super::*;

#[test]
fn invite_emails_are_trimmed_lowercased_and_need_one_at_with_text_around_it() {
    assert_eq!(
        invite_email("  Dana@Example.COM "),
        Ok("dana@example.com".to_owned())
    );
    for bad in [
        "",
        "dana",
        "@example.com",
        "dana@",
        "da na@example.com",
        "a@b@c",
    ] {
        assert_eq!(invite_email(bad), Err(DomainError::InvalidEmail), "{bad:?}");
    }
    let longest = format!("{}@example.com", "a".repeat(EMAIL_MAX - 12));
    assert_eq!(invite_email(&longest).map(|e| e.len()), Ok(EMAIL_MAX));
    let longer = format!("a{longest}");
    assert_eq!(invite_email(&longer), Err(DomainError::InvalidEmail));
}

#[test]
fn an_invitee_without_a_name_is_called_by_their_email() {
    assert_eq!(invitee_name("  ", "dana@example.com"), "dana");
    assert_eq!(
        invitee_name(" Dana Scully ", "dana@example.com"),
        "Dana Scully"
    );
    assert_eq!(
        invitee_name(&"é".repeat(NAME_MAX + 5), "x@y")
            .chars()
            .count(),
        NAME_MAX
    );
}

#[test]
fn a_company_domain_is_never_a_public_mail_service() {
    assert_eq!(company_domain("asha@acme.studio"), Some("acme.studio"));
    for public in ["asha@gmail.com", "asha@outlook.com", "asha", "asha@"] {
        assert_eq!(company_domain(public), None, "{public}");
    }
}

#[test]
fn members_name_themselves_on_one_line_and_may_leave_the_title_out() {
    assert_eq!(member_name(" Ada Lovelace "), Ok("Ada Lovelace"));
    assert_eq!(member_name(" "), Err(DomainError::EmptyName));
    assert_eq!(member_name("Ada\tL"), Err(DomainError::InvalidName));
    assert_eq!(job_title("  "), Ok(""));
    assert_eq!(job_title(" Engineer "), Ok("Engineer"));
    let long = "t".repeat(JOB_TITLE_MAX + 1);
    assert_eq!(job_title(&long), Err(DomainError::NameTooLong));
}

#[test]
fn a_usual_day_has_both_ends_or_neither() {
    for (starts, ends) in [
        (None, None),
        (Some(540), Some(1020)),
        (Some(1320), Some(360)),
    ] {
        assert!(valid_usual_day(starts, ends), "{starts:?} {ends:?}");
    }
    for (starts, ends) in [
        (Some(540), None),
        (None, Some(540)),
        (Some(540), Some(540)),
        (Some(540), Some(1440)),
        (Some(1440), Some(540)),
    ] {
        assert!(!valid_usual_day(starts, ends), "{starts:?} {ends:?}");
    }
}

#[test]
fn only_addresses_of_the_owners_company_may_ask_to_join() {
    let owner = "ada@acme.studio";
    assert!(may_ask_to_join("mia@acme.studio", owner));
    for other in [
        "mia@beta.studio",
        "mia@mail.acme.studio",
        "mia@notacme.studio",
        "acme.studio",
        "mia@",
    ] {
        assert!(!may_ask_to_join(other, owner), "{other}");
    }
    assert!(!may_ask_to_join("mia@gmail.com", "ada@gmail.com"), "public");
}
