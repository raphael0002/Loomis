use proptest::prelude::*;

use super::*;

fn refs(text: &str) -> Vec<(String, u32, bool)> {
    issue_refs(text)
        .into_iter()
        .map(|r| (r.key, r.number, r.closes))
        .collect()
}

fn one(key: &str, number: u32, closes: bool) -> (String, u32, bool) {
    (key.to_owned(), number, closes)
}

#[test]
fn keys_are_found_case_blind_and_on_word_bounds() {
    assert_eq!(refs("WEB-12"), [one("WEB", 12, false)]);
    assert_eq!(
        refs("web-12-fix-login"),
        [one("WEB", 12, false)],
        "a branch"
    );
    assert_eq!(refs("feature/web-12"), [one("WEB", 12, false)]);
    assert_eq!(
        refs("my-web-12-x"),
        [one("WEB", 12, false)],
        "a prefix word is no key"
    );
    assert_eq!(
        refs("(WEB-3), API2-7."),
        [one("WEB", 3, false), one("API2", 7, false)]
    );
    for none in [
        "WEB-12x",
        "WEB--12",
        "W-12",
        "WEB-",
        "-12",
        "TOOLONGKEYX-1",
        "2WEB-1",
        "WEB-0",
    ] {
        assert_eq!(refs(none), [], "{none}");
    }
}

#[test]
fn closing_words_right_before_a_key_close_it() {
    assert_eq!(refs("Fixes WEB-12"), [one("WEB", 12, true)]);
    assert_eq!(
        refs("closes: web-3 and refs WEB-4"),
        [one("WEB", 3, true), one("WEB", 4, false)]
    );
    for word in [
        "fix", "fixed", "close", "closed", "resolve", "resolved", "RESOLVES",
    ] {
        assert_eq!(
            refs(&format!("{word} WEB-1")),
            [one("WEB", 1, true)],
            "{word}"
        );
    }
    assert_eq!(
        refs("prefixes WEB-1"),
        [one("WEB", 1, false)],
        "whole words only"
    );
    assert_eq!(
        refs("fixes the WEB-1"),
        [one("WEB", 1, false)],
        "right before only"
    );
}

#[test]
fn a_key_named_twice_is_one_ref_closing_if_either_closes() {
    assert_eq!(refs("WEB-1 then fixes web-1"), [one("WEB", 1, true)]);
}

#[test]
fn at_most_twenty_refs_are_read() {
    let text = (1..=30)
        .map(|n| format!("WEB-{n}"))
        .collect::<Vec<_>>()
        .join(" ");
    assert_eq!(issue_refs(&text).len(), REFS_MAX);
}

#[test]
fn an_automation_never_goes_back_within_a_category() {
    use StatusCategory::{InProgress, Todo};
    let keys = SortKey::spread(2).unwrap();
    let (first, second) = (&keys[0], &keys[1]);
    assert!(forward((InProgress, first), (InProgress, second)));
    assert!(!forward((InProgress, second), (InProgress, first)));
    assert!(forward((Todo, second), (InProgress, first)));
}

#[test]
fn automations_move_only_forward_from_where_they_apply() {
    use StatusCategory::{Backlog, Canceled, Done, InProgress, Todo};
    let all = [Backlog, Todo, InProgress, Done, Canceled];
    let expect = |event: GitEvent, moves: [Option<Move>; 5]| {
        for (category, expected) in all.into_iter().zip(moves) {
            assert_eq!(
                automation(event, category),
                expected,
                "{event:?} {category:?}"
            );
        }
    };
    let start = Some(Move::Start);
    expect(GitEvent::BranchCreated, [start, start, None, None, None]);
    let review = Some(Move::Review);
    expect(GitEvent::PullOpened, [review, review, review, None, None]);
    let done = Some(Move::Finish);
    expect(
        GitEvent::PullMerged { closes: true },
        [done, done, done, None, None],
    );
    expect(GitEvent::PullMerged { closes: false }, [None; 5]);
    let back = Some(Move::Revert);
    expect(GitEvent::PullClosed, [back, back, back, None, None]);
}

#[test]
fn branch_names_are_short_lowercase_slugs() {
    assert_eq!(
        branch_name("WEB", 12, "Fix login redirect"),
        "web-12-fix-login-redirect"
    );
    assert_eq!(
        branch_name("WEB", 3, "  Ünïcode — & stuff!! "),
        "web-3-unicode-stuff"
    );
    assert_eq!(branch_name("WEB", 4, "!!!"), "web-4");
    let long = branch_name("WEB", 5, &"word ".repeat(40));
    assert!(long.len() <= BRANCH_MAX, "{long}");
    assert!(!long.ends_with('-'), "{long}");
}

proptest! {
    #[test]
    fn a_branch_name_always_links_back_to_its_issue(number in 1_u32..1_000_000, title in ".{0,80}") {
        let branch = branch_name("WEB", number, &title);
        prop_assert!(branch.len() <= BRANCH_MAX);
        let found = issue_refs(&branch);
        prop_assert_eq!(found.first().map(|r| (r.key.as_str(), r.number)), Some(("WEB", number)));
    }

    #[test]
    fn issue_refs_never_panics(text in ".{0,300}") {
        let _ = issue_refs(&text);
    }
}

#[test]
fn repo_names_are_owner_slash_name_from_whatever_was_pasted() {
    for (typed, name) in [
        ("acme/web", "acme/web"),
        ("  acme/web.site  ", "acme/web.site"),
        ("https://github.com/acme/web", "acme/web"),
        ("github.com/acme/web.git", "acme/web"),
        ("https://github.com/acme/web/", "acme/web"),
    ] {
        assert_eq!(repo_name(typed), Some(name), "{typed}");
    }
    let long_owner = format!("{}/web", "a".repeat(40));
    for bad in [
        "acme",
        "/web",
        "acme/",
        "acme/web/extra",
        "ac me/web",
        "acme/..",
        "acme/w?b",
    ] {
        assert_eq!(repo_name(bad), None, "{bad}");
    }
    assert_eq!(repo_name(&long_owner), None);
}

#[test]
fn secrets_are_long_visible_ascii() {
    assert!(valid_secret(&"a".repeat(43)));
    assert!(!valid_secret(&"a".repeat(31)));
    assert!(!valid_secret(&"a".repeat(129)));
    assert!(!valid_secret(&format!("{} ", "a".repeat(40))));
}

#[test]
fn pull_events_follow_what_github_says_happened() {
    let event = |action, merged, draft, into_default| {
        let pull = PullDelivery {
            action,
            state: match (action, merged) {
                (_, true) => PullState::Merged,
                ("closed", false) => PullState::Closed,
                _ => PullState::Open,
            },
            draft,
            into_default,
        };
        pull_event(&pull, true, false)
    };
    assert_eq!(
        event("opened", false, false, true),
        Some(GitEvent::PullOpened)
    );
    assert_eq!(
        event("reopened", false, false, false),
        Some(GitEvent::PullOpened)
    );
    assert_eq!(
        event("ready_for_review", false, false, true),
        Some(GitEvent::PullOpened)
    );
    assert_eq!(event("opened", false, true, true), None, "a draft waits");
    assert_eq!(
        event("closed", true, false, true),
        Some(GitEvent::PullMerged { closes: true })
    );
    assert_eq!(
        event("closed", true, false, false),
        None,
        "merged elsewhere"
    );
    assert_eq!(
        event("closed", false, false, false),
        Some(GitEvent::PullClosed)
    );
    for quiet in [
        "edited",
        "labeled",
        "synchronize",
        "assigned",
        "converted_to_draft",
    ] {
        assert_eq!(event(quiet, false, false, true), None, "{quiet}");
    }
}

#[test]
fn refs_past_the_scan_limit_are_not_read() {
    let mut text = "é".repeat(SCAN_MAX / 2 - 1);
    text.push_str(" x WEB-1");
    assert!(text.len() > SCAN_MAX);
    assert_eq!(issue_refs(&text), []);
    assert_eq!(issue_refs(&format!("WEB-2 {text}")).len(), 1);
}

#[test]
fn only_the_title_and_body_of_a_pull_request_close_issues() {
    let refs = pull_refs(
        "Fixes WEB-1",
        "See WEB-2.\nCloses WEB-3",
        "fix/web-4-fix-web-1",
    );
    let found: Vec<_> = refs.iter().map(|r| (r.number, r.closes)).collect();
    assert_eq!(found, [(1, true), (2, false), (3, true), (4, false)]);
}

#[test]
fn an_open_pull_request_that_names_an_issue_later_counts_as_opened_for_it() {
    let event = |state, draft, new| {
        let pull = PullDelivery {
            action: "edited",
            state,
            draft,
            into_default: true,
        };
        pull_event(&pull, false, new)
    };
    assert_eq!(
        event(PullState::Open, false, true),
        Some(GitEvent::PullOpened)
    );
    assert_eq!(event(PullState::Open, false, false), None);
    assert_eq!(event(PullState::Open, true, true), None, "a draft waits");
    assert_eq!(
        event(PullState::Closed, false, true),
        None,
        "already closed"
    );
}

#[test]
fn a_delivery_is_noted_once_a_minute_and_at_once_after_a_failure() {
    let health = |delivered_ms, failed_ms| HookHealth {
        delivered_ms,
        failed_ms,
    };
    let now = 1_000_000;
    let never = HookHealth::default();
    assert!(never.worth_noting(true, now));
    assert!(never.worth_noting(false, now));
    let fine = health(Some(now - 59_999), None);
    assert!(!fine.worth_noting(true, now), "within the minute");
    assert!(fine.worth_noting(true, now + 1), "a minute later");
    assert!(fine.worth_noting(false, now), "the first failure");
    let broken = health(Some(now - 2_000), Some(now - 1_000));
    assert!(broken.worth_noting(true, now), "it works again");
    assert!(!broken.worth_noting(false, now), "junk writes no more");
    assert!(broken.worth_noting(false, now + 59_000));
    // A clock set back does not silence the repo until it catches up.
    assert!(health(Some(now + 3_600_000), None).worth_noting(true, now));
}

#[test]
fn a_hook_is_failing_while_its_last_news_is_an_error() {
    let failing = |delivered_ms, failed_ms| {
        HookHealth {
            delivered_ms,
            failed_ms,
        }
        .failing()
    };
    assert!(!failing(None, None));
    assert!(!failing(Some(5), None));
    assert!(failing(None, Some(5)));
    assert!(failing(Some(5), Some(6)));
    assert!(!failing(Some(6), Some(5)));
}

#[test]
fn a_pasted_address_names_its_repo_and_what_it_is_of() {
    let hash = "0123456789abcdef0123456789abcdef01234567";
    let commit = format!("https://github.com/acme/web/commit/{hash}");
    for (text, place) in [
        ("https://github.com/acme/web/pull/48", GitPlace::Pull("48")),
        (
            " github.com/acme/web/pull/48/files?w=1#diff ",
            GitPlace::Pull("48"),
        ),
        (
            "https://github.com/acme/web/tree/feat/web-12-login/",
            GitPlace::Branch("feat/web-12-login"),
        ),
        (commit.as_str(), GitPlace::Commit(hash)),
    ] {
        assert_eq!(git_address(text), Some(("acme/web", place)), "{text}");
    }
    for text in [
        "",
        "add login",
        "https://github.com/acme/web",
        "https://github.com/acme/web/pull/",
        "https://github.com/acme/web/pull/048",
        "https://github.com/acme/web/pull/0",
        "https://github.com/acme/web/issues/48",
        "https://github.com/acme/web/commit/abc",
        "https://github.com/acme/web/tree/a%23b",
        "https://evil.example/github.com/acme/web/pull/48",
        "https://github.com//web/pull/48",
        "https://github.com/acme//pull/48",
    ] {
        assert_eq!(git_address(text), None, "{text}");
    }
}
