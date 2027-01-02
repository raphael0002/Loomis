//! Pictures of people and workspaces, from the phone.
use super::*;

const PICTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../installer/art/disk.png");

#[sqlx::test(migrations = "../../migrations")]
async fn a_phone_sets_pictures_and_shapes_and_keeps_what_it_was_shown(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let ben = member(&pool, workspace, "ben", "member").await;
    let address = start(pool.clone()).await;
    let (_, refresh) = session(&pool, ada).await;
    let (_, his) = session(&pool, ben).await;
    let server = format!("http://{address}");
    tokio::task::spawn_blocking(move || {
        let online = |e: &Value| e["link"] == "Online" && e["loaded"] == true;
        let device = Device::signed_in(&server, workspace, ada, &refresh);
        let start = device.phone.sees("the workspace", online);
        assert_eq!(start["dresses"], true);
        assert_eq!(start["mark"]["picture"], Value::Null);

        let looks: Value = device.ok(&json!({"t": "Looks"}))["value"].take();
        assert_eq!(looks.as_array().map(Vec::len), Some(96));
        device.ok(&json!({"t": "SetLook", "look": 5}));
        device.phone.sees("the shape", |e| e["mark"]["look"] == 5);

        device.ok(&json!({"t": "SetPicture", "workspace": false, "path": PICTURE}));
        let mine = device
            .phone
            .sees("my picture", |e| e["me"]["picture"].is_string());
        let picture = json!({"t": "Picture", "id": mine["me"]["picture"]});
        let place = device.ok(&picture)["value"].take();
        let bytes = std::fs::read(place.as_str().unwrap()).unwrap();
        assert_eq!(&bytes[8..12], b"WEBP");
        assert_eq!(
            device.ok(&picture)["value"],
            place,
            "asked for again, it is here"
        );

        device.ok(&json!({"t": "SetPicture", "workspace": true, "path": PICTURE}));
        device
            .phone
            .sees("the workspace's", |e| e["mark"]["picture"].is_string());
        device.phone.forget();
        device.ok(&json!({"t": "RemovePicture"}));
        device
            .phone
            .sees("my initials", |e| e["me"]["picture"].is_null());
        let broken = json!({"t": "SetPicture", "workspace": false, "path": file!()});
        assert!(device.call(&broken)["error"].is_string());

        let other = Device::signed_in(&server, workspace, ben, &his);
        let his = other.phone.sees("the workspace", online);
        assert_eq!(his["dresses"], false);
        let refused = other.call(&json!({"t": "SetLook", "look": 1}));
        assert_eq!(refused["error"], "Only owners and admins change this.");
    })
    .await
    .unwrap();
}
