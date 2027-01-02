use sqlx::PgPool;

use super::super::tests::{list_with, with_owner};

/// Every risky action asks the same way: Cancel has the keyboard, and Esc, Cancel and a press
/// beside the window all leave things as they were.
#[sqlx::test(migrations = "../../migrations")]
async fn nothing_happens_until_the_question_is_answered(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Alpha", "Beta"]);
        ui.keys("j");
        ui.keys("ctrl-delete");
        assert!(ui.shows("Dialog", "Delete "), "{:#?}", ui.nodes());
        assert_eq!(ui.focused(), "Cancel", "Enter must not delete by accident");
        ui.press("enter");
        assert!(!ui.shows("Dialog", "Delete "));
        ui.keys("ctrl-delete");
        ui.keys("escape");
        assert!(!ui.shows("Dialog", "Delete "));
        assert_eq!(ui.pending(), 0, "nothing was sent");

        // No shortcut works behind the open question.
        ui.keys("ctrl-delete");
        ui.keys("c ctrl-k ctrl-shift-n g h");
        assert!(!ui.shows("Dialog", "New"), "{:#?}", ui.nodes());
        assert!(!ui.shows("Region", "Home"), "{:#?}", ui.nodes());
        assert_eq!(ui.focused(), "Cancel");
        ui.keys("tab");
        assert_eq!(ui.focused(), "Delete");
        ui.keys("tab");
        assert_eq!(ui.focused(), "Cancel", "Tab stays inside");
        ui.click("confirm-yes");
        assert!(!ui.shows("Dialog", "Delete "));
        assert!(ui.shows("Alert", "Deleted "), "{:#?}", ui.nodes());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn signing_out_asks_first(pool: PgPool) {
    with_owner(pool, |ui| {
        ui.until("online", crate::tests::Ui::online);
        ui.click("account");
        ui.click("sign-out");
        assert!(
            ui.shows("Dialog", "Sign out of Loomis?"),
            "{:#?}",
            ui.nodes()
        );
        ui.click("confirm-no");
        assert!(!ui.shows("Dialog", "Sign out of Loomis?"));
    })
    .await;
}
