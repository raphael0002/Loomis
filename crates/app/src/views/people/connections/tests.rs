use sqlx::PgPool;

use crate::tests::{Ui, World};
use client::hook_host as host;

#[test]
fn only_the_host_of_an_address_shows() {
    assert_eq!(
        host("https://hooks.slack.com/services/T1/B2/s3"),
        "hooks.slack.com"
    );
    assert_eq!(host("https://example.com:8443?key=1"), "example.com:8443");
}

/// The owner in Settings › Integrations, with the projects `names`.
async fn integrations(
    pool: PgPool,
    names: &'static [&'static str],
    test: impl FnOnce(&mut Ui) + Send + 'static,
) {
    let world = World::start(pool).await;
    let token = world.token(world.owner).await;
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let ui = &mut Ui::open(server, workspace, owner, &token);
        ui.until("online", Ui::online);
        ui.until("the owner", |ui| {
            ui.root
                .read_with(&ui.app, |root, _| {
                    root.engine().model().members().next().is_some()
                })
                .unwrap()
        });
        for name in names {
            ui.keys("ctrl-shift-n");
            ui.type_text(name);
            ui.keys("enter");
        }
        ui.until("the projects to be saved", |ui| ui.pending() == 0);
        ui.keys("ctrl-shift-m");
        ui.click("settings-integrations");
        test(ui);
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_project_is_connected_to_slack_and_back(pool: PgPool) {
    integrations(pool, &["Website", "Mobile"], |ui| {
        ui.click("connect-slack");
        assert!(ui.shows("Dialog", "Connect Slack"), "{:#}", ui.tree());
        assert_eq!(ui.focused(), "Webhook address");
        // The project last opened is picked; here the other one is wanted.
        ui.click("connect-project-1");

        ui.type_text("http://hooks.slack.com/services/T1");
        ui.keys("enter");
        assert!(
            ui.shows("Alert", "It has to start with https://"),
            "{:#?}",
            ui.nodes()
        );
        assert_eq!(ui.pending(), 0, "nothing was sent");
        ui.keys("ctrl-a");
        ui.type_text("https://hooks.slack.com/services/T1");
        assert!(!ui.shows("Alert", "It has to start with https://"));
        ui.keys("enter");
        assert!(!ui.shows("Dialog", "Connect Slack"), "{:#?}", ui.nodes());
        let row = "Website posts to Slack at hooks.slack.com";
        assert!(ui.shows("Label", row), "{:#?}", ui.nodes());
        assert!(ui.shows("Alert", "Website now posts to Slack"));
        ui.until("the server to keep it", |ui| ui.pending() == 0);
        assert!(ui.shows("Label", row));

        // The same address twice would post everything twice.
        ui.click("connect-slack");
        ui.click("connect-project-1");
        ui.click("connect-send");
        assert!(ui.shows("Alert", "It has to start with https://"));
        ui.type_text("https://hooks.slack.com/services/T1");
        ui.keys("enter");
        assert!(ui.shows("Alert", "sends its updates to this address already"));
        ui.keys("escape");
        assert!(ui.shows("Dialog", "Discard this connection?"));
        ui.confirm();
        assert!(!ui.shows("Dialog", "Connect Slack"));

        ui.click("disconnect-slack-0");
        assert!(
            ui.shows("Dialog", "Disconnect Website from Slack?"),
            "{:#?}",
            ui.nodes()
        );
        ui.confirm();
        ui.until("it to go", |ui| !ui.shows("Label", row));
        ui.until("the server to agree", |ui| ui.pending() == 0);
        ui.keys("ctrl-z");
        ui.until("undo to bring it back", |ui| ui.shows("Label", row));
        ui.until("the server to agree", |ui| ui.pending() == 0);

        assert!(!ui.shows("Button", "Connect Other address"));
        assert!(!ui.shows("Button", "New API token"));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_member_connects_no_project(pool: PgPool) {
    let world = World::start(pool).await;
    let bob = world.member("member").await;
    let token = world.token(bob).await;
    let (server, workspace) = (world.server, world.workspace);
    tokio::task::spawn_blocking(move || {
        let ui = &mut Ui::open(server, workspace, bob, &token);
        ui.until("their rights", |ui| {
            ui.root
                .read_with(&ui.app, |root, _| {
                    root.engine().model().actor(None).is_some()
                })
                .unwrap()
        });
        ui.keys("ctrl-shift-m");
        ui.click("settings-integrations");
        assert!(ui.shows("Heading", "Integrations"), "{:#?}", ui.nodes());
        assert!(!ui.shows("Button", "Connect Slack"));
    })
    .await
    .unwrap();
}
