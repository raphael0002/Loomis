use domain::Choice;
use uuid::Uuid;

use super::*;

const ME: UserId = UserId::from_uuid(Uuid::from_u128(1));
const ADA: UserId = UserId::from_uuid(Uuid::from_u128(2));

fn model() -> Model {
    Model::new(ME, Vec::new(), 0)
}

fn is(user: UserId, presence: Presence) -> StatusOf {
    let status = presence.into();
    StatusOf { user, status }
}

fn quiet() -> ChosenStatus {
    ChosenStatus {
        choice: Choice::DoNotDisturb,
        until_ms: Some(crate::now_ms() + 60_000),
        ..ChosenStatus::default()
    }
}

#[test]
fn a_whole_list_replaces_and_a_change_adds() {
    let mut model = model();
    model.see_statuses(vec![is(ADA, Presence::InCall)], false);
    assert_eq!(model.presence(ADA), Presence::InCall);
    model.see_statuses(vec![is(ME, Presence::Away)], true);
    assert_eq!(model.presence(ADA), Presence::Offline);
    assert_eq!(model.presence(ME), Presence::Online, "read here, so here");
}

#[test]
fn own_sign_is_online_while_connected_whatever_the_server_told() {
    let mut model = model();
    assert_eq!(model.presence(ME), Presence::Online);
    assert_eq!(model.presence(ADA), Presence::Offline);
    model.forget_presence(0);
    assert_eq!(model.presence(ME), Presence::Offline);
    model.connected();
    assert_eq!(model.presence(ME), Presence::Online);
    // They were gone, and what everyone was told is not renewed yet.
    model.see_statuses(vec![is(ME, Presence::Offline)], true);
    assert_eq!(model.presence(ME), Presence::Online);
}

#[test]
fn a_choice_that_is_over_is_not_asked_for_any_more() {
    let mut model = model();
    model.forget_presence(0);
    let text = "Lunch".to_owned();
    model.ask_status(ChosenStatus { text, ..quiet() });
    let Some(ClientMessage::SetStatus { status, age_ms }) = model.asked_status() else {
        panic!("still stands");
    };
    assert!(status.text == "Lunch" && age_ms < 5_000);
    let until_ms = Some(crate::now_ms() - 1);
    model.ask_status(ChosenStatus {
        until_ms,
        ..quiet()
    });
    assert_eq!(model.asked_status(), None);
}

#[test]
fn a_short_break_changes_nobody() {
    let mut model = model();
    model.see_statuses(
        vec![is(ADA, Presence::Online), is(ME, Presence::Online)],
        true,
    );
    assert!(!model.forget_presence(1_000));
    assert!(!model.forget_presence(1_000 + OFFLINE_AFTER_MS - 1));
    assert_eq!(model.presence(ADA), Presence::Online);
    assert_eq!(model.presence(ME), Presence::Online);
    assert!(model.forget_presence(1_000 + OFFLINE_AFTER_MS));
    assert_eq!(model.presence(ADA), Presence::Offline);
    assert_eq!(model.presence(ME), Presence::Offline);
}

#[test]
fn a_server_of_version_0_2_only_tells_who_is_there() {
    let mut model = model();
    model.see_online(ADA, Online::Away);
    assert_eq!(model.presence(ADA), Presence::Away);
    // It will not say who left meanwhile, so nobody is kept.
    assert!(model.forget_presence(0));
    assert_eq!(model.presence(ADA), Presence::Offline);
}

#[test]
fn a_choice_shows_at_once_and_goes_back_when_refused() {
    let mut model = model();
    model.see_statuses(vec![is(ME, Presence::Online)], true);
    model.ask_status(quiet());
    assert_eq!(model.presence(ME), Presence::DoNotDisturb);
    assert!(model.is_not_disturbed() && model.asked_status().is_some());
    model.see_chosen(ChosenStatus::default());
    assert_eq!(model.presence(ME), Presence::Online);
    assert!(!model.is_not_disturbed() && model.asked_status().is_none());
}

#[test]
fn what_was_chosen_outlives_the_connection() {
    let mut model = model();
    model.see_chosen(quiet());
    model.forget_presence(0);
    model.forget_presence(OFFLINE_AFTER_MS);
    assert!(model.is_not_disturbed());
    assert_eq!(model.chosen_status().choice, Choice::DoNotDisturb);
    let mut over = quiet();
    over.until_ms = Some(crate::now_ms() - 1);
    model.see_chosen(over);
    assert_eq!(model.chosen_status(), ChosenStatus::default());
}

#[test]
fn a_server_that_keeps_no_status_is_not_believed_to() {
    let mut model = model();
    model.ask_status(quiet());
    model.connected();
    assert!(model.keeps_status(), "not known yet");
    model.caught_up();
    assert!(!model.keeps_status());
    assert_eq!(model.chosen_status(), ChosenStatus::default());
    assert_eq!(model.presence(ME), Presence::Online);
    // Updated since.
    model.connected();
    model.see_chosen(quiet());
    model.caught_up();
    assert!(model.keeps_status() && model.is_not_disturbed());
}

#[test]
fn who_appears_offline_reads_that_of_themselves() {
    let mut model = model();
    model.see_chosen(ChosenStatus {
        choice: Choice::AppearOffline,
        ..ChosenStatus::default()
    });
    model.see_statuses(Vec::new(), true);
    assert_eq!(model.presence(ME), Presence::Offline);
}
