//! The documents of a project: folders, names that are taken, the trash, and words inside files.
use super::{tasks::phone, *};

/// The lines of a page: folders with a slash, files by name.
fn names(event: &Value) -> Vec<String> {
    let items = event["items"].as_array().into_iter().flatten();
    items
        .map(|one| match one["t"].as_str() {
            Some("Folder") => format!("{}/", one["name"].as_str().unwrap()),
            _ => one["file"]["name"].as_str().unwrap().to_owned(),
        })
        .collect()
}

fn page(device: &Device, what: &str, wanted: &[&str]) -> Value {
    device.phone.sees(what, |e| {
        e["t"] == "Documents" && e["going"] == json!([]) && names(e) == wanted
    })
}

fn folder(device: &Device, project: &Value, parent: &Value, name: &str) -> Value {
    let made = json!({"t": "MakeFolder", "project": project, "parent": parent, "name": name});
    let made = device.ok(&made);
    // Folders are sorted by the millisecond they were made in.
    std::thread::sleep(std::time::Duration::from_millis(3));
    assert_eq!(made["undo"], true);
    made["value"].clone()
}

fn add(device: &Device, project: &Value, folder: &Value, name: &str, same: &Value) -> Value {
    let path = device.dir.join(format!("picked-{}", Uuid::now_v7()));
    std::fs::write(&path, format!("what stands in {name}")).unwrap();
    device.call(
        &json!({"t": "AddDocument", "project": project, "folder": folder, "name": name,
        "path": path, "same": same}),
    )
}

fn website(device: &Device) -> Value {
    let made = json!({"t": "CreateProject", "name": "Website", "color": "#5E6AD2"});
    let project = device.ok(&made)["value"].clone();
    device.ok(&json!({"t": "Watch", "screens": [{"t": "Documents", "id": project}]}));
    project
}

fn file_id(event: &Value, name: &str) -> Value {
    let items = event["items"].as_array().unwrap().iter();
    let mut files = items.filter(|one| one["file"]["name"] == name);
    files.next().unwrap()["file"]["id"].clone()
}

fn leave(device: &Device) {
    device.ok(&json!({"t": "SignOut"}));
    std::fs::remove_dir_all(&device.dir).unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn documents_lie_in_folders_and_come_back_from_the_trash(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let address = start(pool.clone()).await;
    let (_, refresh) = session(&pool, owner).await;
    let server = format!("http://{address}");
    tokio::task::spawn_blocking(move || {
        let ada = phone(&server, workspace, owner, &refresh);
        let project = website(&ada);
        let bare = page(&ada, "nothing", &[]);
        assert_eq!(
            [&bare["bare"], &bare["canEdit"], &bare["canErase"]],
            [true; 3]
        );

        let show = |looking: Value| {
            ada.phone.forget();
            ada.ok(&json!({"t": "ShowDocuments", "project": project, "looking": looking}));
        };
        let none = Value::Null;
        let design = folder(&ada, &project, &none, "Design");
        let notes = folder(&ada, &project, &none, "Notes");
        let screens = folder(&ada, &project, &design, " Screens ");
        for (into, name) in [
            (&none, "plan.txt"),
            (&design, "Home.txt"),
            (&screens, "deep.csv"),
        ] {
            assert_eq!(add(&ada, &project, into, name, &none)["error"], Value::Null);
        }
        let top = page(&ada, "the top", &["Notes/", "Design/", "plan.txt"]);
        assert_eq!(top["bare"], false);
        assert_eq!(top["items"][1]["items"], 2);
        assert_eq!(top["people"][0]["id"], json!(owner));
        assert_eq!(top["items"][2]["file"]["canChange"], true);

        // One folder at a time, with the way to it; what is looked for is found in all of them.
        show(json!({"folder": screens, "by": "Name", "down": false}));
        let open = page(&ada, "a folder in a folder", &["deep.csv"]);
        assert_eq!(open["path"][0]["name"], "Design");
        assert_eq!(open["path"][1], json!({"id": screens, "name": "Screens"}));
        show(json!({"query": " E ", "by": "Name", "down": false}));
        let found = page(
            &ada,
            "names with an e",
            &["Design/", "Notes/", "Screens/", "deep.csv", "Home.txt"],
        );
        assert_eq!(found["items"][3]["within"], "Design / Screens");
        assert_eq!(found["items"][0]["within"], "");
        show(json!({"kind": "text", "query": "o"}));
        page(&ada, "files only", &["Home.txt"]);
        show(json!({"kind": "excel"}));
        page(&ada, "no tables", &[]);
        show(json!({"person": Uuid::now_v7()}));
        page(&ada, "of nobody", &[]);
        show(json!({"by": "Name", "down": true}));
        page(&ada, "from Z", &["Notes/", "Design/", "plan.txt"]);

        // A folder goes where it can: not into itself, and not where it is.
        let things = json!([{"t": "Folder", "id": design}]);
        let places = ada.ok(&json!({"t": "PlacesFor", "things": things}))["value"].clone();
        assert_eq!(
            places,
            json!([
                {"folder": null, "name": "Website (top)", "depth": 0, "can": false},
                {"folder": notes, "name": "Notes", "depth": 1, "can": true},
            ])
        );
        let into_itself = json!({"t": "MoveDocuments", "things": things, "folder": screens});
        assert_eq!(
            ada.call(&into_itself)["error"],
            "A folder cannot be moved into itself."
        );
        let both =
            json!([{"t": "Folder", "id": design}, {"t": "File", "id": file_id(&top, "plan.txt")}]);
        ada.phone.forget();
        let moved = ada.ok(&json!({"t": "MoveDocuments", "things": both, "folder": notes}));
        assert_eq!(moved["undo"], true);
        page(&ada, "both in Notes", &["Notes/"]);
        ada.phone.forget();
        ada.ok(&json!({"t": "Undo"}));
        page(&ada, "both back", &["Notes/", "Design/", "plan.txt"]);
        ada.ok(&json!({"t": "RenameFolder", "id": notes, "name": "Archive"}));
        page(&ada, "its new name", &["Design/", "Archive/", "plan.txt"]);
        let no_name = json!({"t": "RenameFolder", "id": notes, "name": "a/b"});
        assert!(ada.call(&no_name)["error"].is_string());

        // The trash holds what was put there itself, and gives it back.
        ada.phone.forget();
        let trash = |on: bool| json!({"t": "TrashDocuments", "things": both, "on": on});
        assert_eq!(ada.ok(&trash(true))["undo"], true);
        page(&ada, "both gone", &["Archive/"]);
        show(json!({"folder": screens}));
        let gone = page(
            &ada,
            "the top in place of a folder that is gone",
            &["Archive/"],
        );
        assert_eq!(gone["looking"]["folder"], Value::Null);
        show(json!({"trash": true}));
        page(&ada, "the trash", &["Design/", "plan.txt"]);
        ada.phone.forget();
        ada.ok(&trash(false));
        page(&ada, "an empty trash", &[]);
        ada.phone.forget();
        ada.ok(&trash(true));
        page(&ada, "both in the trash again", &["Design/", "plan.txt"]);
        ada.phone.forget();
        let erased = ada.ok(&json!({"t": "EraseDocuments", "things": both}));
        assert_eq!(erased["undo"], false);
        page(&ada, "nothing in the trash", &[]);
        show(json!({}));
        page(&ada, "what is left", &["Archive/"]);
        leave(&ada);
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_name_that_is_taken_is_asked_about(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let guest = member(&pool, workspace, "gus", "guest").await;
    let address = start(pool.clone()).await;
    let (_, refresh) = session(&pool, owner).await;
    let (_, guests) = session(&pool, guest).await;
    let server = format!("http://{address}");
    tokio::task::spawn_blocking(move || {
        let ada = phone(&server, workspace, owner, &refresh);
        let project = website(&ada);
        let none = Value::Null;
        let design = folder(&ada, &project, &none, "Design");
        add(&ada, &project, &none, "plan.txt", &none);
        let first = page(&ada, "the first", &["Design/", "plan.txt"]);

        let asked = add(&ada, &project, &none, "PLAN.txt", &none);
        assert_eq!(asked["value"], json!({"name": "PLAN.txt", "folder": null}));
        // The same name in another folder is free.
        assert_eq!(
            add(&ada, &project, &design, "plan.txt", &none)["value"],
            none
        );
        let there = add(&ada, &project, &design, "plan.txt", &none);
        // The first of them may still be on its way.
        assert!(there["value"].is_null() || there["value"]["folder"] == "Design");
        add(&ada, &project, &none, "plan.txt", &json!("KeepBoth"));
        page(&ada, "both", &["Design/", "plan (2).txt", "plan.txt"]);
        add(&ada, &project, &none, "plan.txt", &json!("Replace"));
        let old = file_id(&first, "plan.txt");
        ada.phone.sees("the new one in its place", |e| {
            e["t"] == "Documents"
                && names(e) == ["Design/", "plan.txt", "plan (2).txt"]
                && e["items"][1]["file"]["id"] != old
        });
        let show = json!({"trash": true});
        ada.ok(&json!({"t": "ShowDocuments", "project": project, "looking": show}));
        let trash = page(&ada, "the old one in the trash", &["plan.txt"]);
        assert_eq!(file_id(&trash, "plan.txt"), old);
        let run = add(&ada, &project, &none, "run.exe", &none);
        assert_eq!(
            run["error"],
            "“run.exe” was not added: programs cannot be sent."
        );
        leave(&ada);

        // Guests of a public project do not even see it.
        let gus = phone(&server, workspace, guest, &guests);
        let no = add(&gus, &project, &none, "mine.txt", &none);
        assert_eq!(no["error"], "You're not allowed to do that here.");
        leave(&gus);
    })
    .await
    .unwrap();
}

/// Keeps `text` as what stands in every file, as a server with a files folder would.
async fn read_like_a_server(db: &PgPool, workspace: WorkspaceId, text: &str) {
    let mut tx = db.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    for sql in [
        "INSERT INTO file_contents (workspace_id, sha256, size, kind, picture, words) \
         SELECT $1, sha256(convert_to($2, 'UTF8')), length($2), 'text', 'none', 'ready'",
        "UPDATE attachments SET content = sha256(convert_to($2, 'UTF8')) WHERE workspace_id = $1",
        "INSERT INTO file_texts (workspace_id, sha256, page, part, body) \
         SELECT $1, sha256(convert_to($2, 'UTF8')), 1, 0, $2",
        "INSERT INTO file_words (workspace_id, sha256, page, part, words) \
         SELECT $1, sha256(convert_to($2, 'UTF8')), 1, 0, \
                to_tsvector('simple', $2) || to_tsvector('english', $2)",
    ] {
        sqlx::query(sql)
            .bind(workspace.as_uuid())
            .bind(text)
            .execute(&mut *tx)
            .await
            .unwrap();
    }
    tx.commit().await.unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn words_are_found_inside_files(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let address = start(pool.clone()).await;
    let (_, refresh) = session(&pool, owner).await;
    let server = format!("http://{address}");
    let (ada, project) = tokio::task::spawn_blocking(move || {
        let ada = phone(&server, workspace, owner, &refresh);
        let project = website(&ada);
        add(&ada, &project, &Value::Null, "minutes.txt", &Value::Null);
        page(&ada, "the file", &["minutes.txt"]);
        (ada, project)
    })
    .await
    .unwrap();
    read_like_a_server(&pool, workspace, "The harbour\nopens at nine.").await;
    tokio::task::spawn_blocking(move || {
        let look = |query: &str, more: Value| {
            let mut call = json!({"t": "SearchFiles", "query": query, "project": project});
            call.as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            ada.ok(&call)["value"].clone()
        };
        let found = look("harbour", json!({}));
        let hit = &found["hits"][0];
        assert_eq!(hit["file"]["name"], "minutes.txt");
        assert_eq!(hit["place"], "Documents · Website");
        assert_eq!([&hit["page"], &found["more"]], [&json!(1), &json!(false)]);
        let line = hit["line"].as_array().unwrap().iter();
        let line: String = line.map(|one| one["text"].as_str().unwrap()).collect();
        assert_eq!(line, "harbour opens at nine");
        assert!(
            hit["line"]
                .as_array()
                .unwrap()
                .contains(&json!({"text": "harbour", "hit": true}))
        );
        let everywhere = look("harbour", json!({"project": null}));
        assert_eq!(everywhere["hits"][0]["file"]["id"], hit["file"]["id"]);
        // The filters of the page hold here too, and a word too short is not looked for.
        for (query, more) in [
            ("harbour", json!({"kind": "pdf"})),
            ("harbour", json!({"person": Uuid::now_v7()})),
            ("h", json!({})),
        ] {
            assert_eq!(look(query, more)["hits"], json!([]));
        }
        leave(&ada);
    })
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn owners_see_what_the_workspace_keeps_and_set_its_rules(pool: PgPool) {
    let (workspace, owner) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let ben = member(&pool, workspace, "ben", "member").await;
    let address = start(pool.clone()).await;
    let (_, refresh) = session(&pool, owner).await;
    let (_, bens) = session(&pool, ben).await;
    let server = format!("http://{address}");
    tokio::task::spawn_blocking(move || {
        let ada = phone(&server, workspace, owner, &refresh);
        let project = website(&ada);
        for name in ["minutes.txt", "plan.txt"] {
            add(&ada, &project, &Value::Null, name, &Value::Null);
        }
        let there = page(&ada, "both files", &["plan.txt", "minutes.txt"]);
        let plan = json!([{"t": "File", "id": file_id(&there, "plan.txt")}]);
        ada.phone.forget();
        ada.ok(&json!({"t": "TrashDocuments", "things": plan, "on": true}));
        page(&ada, "one file", &["minutes.txt"]);
        ada.ok(&json!({"t": "ShowDocuments", "project": project, "looking": {"trash": true}}));

        // The change is on its way to the server.
        let kept = until(|| {
            let kept = ada.ok(&json!({"t": "Storage"}))["value"].clone();
            (kept["trash"]["files"] == 1).then_some(kept)
        });
        assert_eq!(
            [&kept["files"]["files"], &kept["limit"]],
            [&json!(1), &Value::Null]
        );
        assert_eq!(kept["projects"][0]["name"], "Website");
        assert_eq!(kept["projects"][0]["project"], project);
        assert_eq!(kept["people"][0]["person"], json!(owner));
        assert_eq!(kept["kinds"][0]["kind"], "text");
        assert_eq!(kept["months"].as_array().unwrap().len(), 12);

        let list = |listing: Value| {
            ada.ok(&json!({"t": "ListFiles", "listing": listing}))["value"]["files"].clone()
        };
        let newest = list(json!({"list": "newest", "text": "minu", "days": 7}));
        assert_eq!(newest[0]["file"]["name"], "minutes.txt");
        assert_eq!(newest[0]["place"], "Documents · Website");
        assert_eq!(
            [&newest[0]["project"], &newest[0]["alone"]],
            [&project, &json!(true)]
        );
        assert_eq!(list(json!({"list": "newest", "kind": "pdf"})), json!([]));
        assert_eq!(
            list(json!({"list": "trash"}))[0]["file"]["name"],
            "plan.txt"
        );

        // One that went there with its folder is listed too, and comes back only with it.
        let old = folder(&ada, &project, &Value::Null, "Old");
        add(&ada, &project, &old, "notes.txt", &Value::Null);
        until(|| {
            let there = list(json!({"list": "newest", "text": "notes"}));
            (there[0]["alone"] == true).then_some(there)
        });
        let gone = json!([{"t": "Folder", "id": old}]);
        ada.ok(&json!({"t": "TrashDocuments", "things": gone, "on": true}));
        until(|| {
            let there = list(json!({"list": "trash", "text": "notes"}));
            (there[0]["alone"] == false).then_some(there)
        });

        let rules = ada.ok(&json!({"t": "StorageRules"}))["value"].clone();
        let small = &rules["largest"][1];
        assert_eq!(
            [&small["name"], &small["on"]],
            [&json!("5 MB"), &json!(false)]
        );
        ada.ok(&json!({"t": "SetStorageRules", "rules": small["rules"]}));
        let rules = ada.ok(&json!({"t": "StorageRules"}))["value"].clone();
        assert_eq!(
            [&rules["largest"][1]["on"], &rules["largestNow"]],
            [&json!(true), &json!("5 MB")]
        );

        assert_eq!(ada.ok(&json!({"t": "EmptyFileTrash"}))["value"], 2);
        page(&ada, "an empty trash", &[]);
        leave(&ada);

        let ben = phone(&server, workspace, ben, &bens);
        assert_eq!(
            ben.call(&json!({"t": "Storage"}))["error"],
            "The files were not added up: only owners and admins may do that."
        );
        leave(&ben);
    })
    .await
    .unwrap();
}

/// What `look` finds, once it does.
fn until(look: impl Fn() -> Option<Value>) -> Value {
    for _ in 0..50 {
        if let Some(found) = look() {
            return found;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    panic!("it never came");
}

/// Fills the documents of a server run by hand: `FILL_SERVER=http://… DATABASE_URL=… FILL_FILES=…`.
#[tokio::test]
#[ignore = "writes to a server run by hand"]
async fn fill_the_documents() {
    let pool = PgPool::connect(&std::env::var("DATABASE_URL").unwrap())
        .await
        .unwrap();
    // Members see their own workspaces only.
    let mut tx = pool.begin().await.unwrap();
    let owner: Uuid = sqlx::query_scalar("SELECT id FROM users WHERE name = 'Asha Gurung'")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    sqlx::query("SELECT set_config('app.user_id', $1, true)")
        .bind(owner.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    let workspace: Uuid =
        sqlx::query_scalar("SELECT workspace_id FROM memberships WHERE user_id = $1")
            .bind(owner)
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    drop(tx);
    let (workspace, owner) = (WorkspaceId::from_uuid(workspace), UserId::from_uuid(owner));
    let (_, refresh) = session(&pool, owner).await;
    tokio::task::spawn_blocking(move || {
        let server = std::env::var("FILL_SERVER").unwrap();
        let given = std::path::PathBuf::from(std::env::var("FILL_FILES").unwrap());
        let ada = phone(&server, workspace, owner, &refresh);
        ada.ok(&json!({"t": "Watch", "screens": [{"t": "Projects"}]}));
        let all = ada.phone.sees("projects", |e| e["projects"].as_array().is_some_and(|p| !p.is_empty()));
        let project = all["projects"][0]["project"]["id"].clone();
        let none = Value::Null;
        let put = |into: &Value, name: &str, bytes: Vec<u8>| {
            let path = ada.dir.join(format!("picked-{}", Uuid::now_v7()));
            std::fs::write(&path, bytes).unwrap();
            ada.ok(&json!({"t": "AddDocument", "project": project, "folder": into, "name": name, "path": path}));
        };
        let design = folder(&ada, &project, &none, "Design");
        let screens = folder(&ada, &project, &design, "Screens for the phone and the tablet");
        folder(&ada, &project, &screens, "Old drafts");
        let contracts = folder(&ada, &project, &none, "Contracts");
        for file in std::fs::read_dir(given).unwrap().flatten() {
            put(&none, file.file_name().to_str().unwrap(), std::fs::read(file.path()).unwrap());
        }
        let words = |text: &str| format!("Notes of the week\n\n{text}\nThe harbour opens at nine and the launch budget is fixed.\n").into_bytes();
        put(&none, "Notes from the kickoff with the whole team and the first list of open questions.txt", words("Everyone was there."));
        put(&none, "Budget 2027.csv", b"month,planned,spent\nJan,1200,900\nFeb,1400,1350\nlaunch,9000,0\n".to_vec());
        put(&design, "Colours.txt", words("Accent, ground, quiet."));
        put(&screens, "Launch checklist.txt", words("Pricing page, sign-in, budget alerts."));
        put(&contracts, "Harbour lease.txt", words("Rent is due on the first."));
        put(&none, "Old plan.txt", words("Replaced."));
        std::thread::sleep(std::time::Duration::from_secs(3));
        let there = &ada.phone;
        for _ in 0..600 {
            std::thread::sleep(std::time::Duration::from_millis(100));
            let said = there.said.lock().unwrap();
            let kept = said.1.iter().rev().find(|e| e["t"] == "Session").cloned();
            drop(said);
            if kept.is_some_and(|e| e["waiting"] == 0) {
                break;
            }
        }
    })
    .await
    .unwrap();
}
