//! What a workspace asks of whoever comes in: a second step, a new sign-in, an address of its own.
use super::*;

const NEW_CODE: &str = "SELECT hmac($1::bytea, $2::bytea, 'sha1')";

fn unbase32(text: &str) -> Vec<u8> {
    let (mut held, mut bits, mut bytes) = (0_u32, 0, Vec::new());
    for c in text.bytes() {
        let value = if c.is_ascii_uppercase() {
            c - b'A'
        } else {
            c - b'2' + 26
        };
        held = (held << 5) | u32::from(value);
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            bytes.push(u8::try_from((held >> bits) & 255).unwrap());
        }
    }
    bytes
}

/// What a code app shows now for `secret`.
async fn code_of(pool: &PgPool, secret: &str) -> String {
    sqlx::query("CREATE EXTENSION IF NOT EXISTS pgcrypto")
        .execute(pool)
        .await
        .unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let tag: Vec<u8> = sqlx::query_scalar(NEW_CODE)
        .bind((now / 30).to_be_bytes().to_vec())
        .bind(unbase32(secret))
        .fetch_one(pool)
        .await
        .unwrap();
    let at = usize::from(tag[19] & 15);
    let four = u32::from_be_bytes(tag[at..at + 4].try_into().unwrap());
    format!("{:06}", (four & 0x7fff_ffff) % 1_000_000)
}

/// A phone in `workspace`, once it was let in or told what is missing.
fn phone(server: &str, workspace: WorkspaceId, user: UserId, refresh: &str, link: &str) -> Device {
    let device = Device::signed_in(server, workspace, user, refresh);
    device.phone.sees(link, |e| {
        e["link"] == link
            && open(e)["role"].is_string()
            && (link != "Online" || e["loaded"] == true)
    });
    device
}

/// The open workspace, as the list of a `Session` has it.
fn open(session: &Value) -> &Value {
    let listed = session["workspaces"].as_array().into_iter().flatten();
    let mut listed = listed.filter(|one| one["id"] == session["workspace"]);
    listed.next().unwrap_or(&Value::Null)
}

fn state(of: &Device) -> Value {
    of.ok(&json!({"t": "SecondStep"}))["value"].clone()
}

/// Sets the second step up as the sheet does; answers with the spare codes.
fn set_up(of: &Device, pool: &PgPool, runtime: &tokio::runtime::Handle) -> Vec<Value> {
    let begun = of.ok(&json!({"t": "BeginSecondStep"}))["value"].clone();
    let secret = begun["secret"].as_str().unwrap();
    assert!(
        begun["link"]
            .as_str()
            .unwrap()
            .starts_with("otpauth://totp/")
    );
    let code = runtime.block_on(code_of(pool, secret));
    let passed = of.ok(&json!({"t": "PassSecondStep", "code": code}));
    passed["value"]["spare"].as_array().unwrap().clone()
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_phone_gets_in_with_a_second_step(pool: PgPool) {
    server::offer_second_step("a key for tests, which nobody uses").unwrap();
    let (workspace, ada) = bootstrap(&pool, "ada@acme.studio", "acme", "Acme")
        .await
        .unwrap();
    let mia = member(&pool, workspace, "mia", "member").await;
    let address = start(pool.clone()).await;
    let (_, hers) = session(&pool, ada).await;
    let (_, theirs) = session(&pool, mia).await;
    let server = format!("http://{address}");
    let runtime = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        let ada = phone(&server, workspace, ada, &hers, "Online");
        ada.ok(&json!({"t": "Watch", "screens": [
            {"t": "Security"}, {"t": "Member", "user": mia},
        ]}));
        let none = json!({"offered": true, "on": false, "passed": false, "spare": 0});
        assert_eq!(state(&ada), none);

        // Whoever asks everybody for it has it.
        ada.ok(&json!({"t": "AskSecondStep", "on": true}));
        let why = ada.phone.sees("a no", |e| e["t"] == "Notice");
        assert!(
            why["text"].as_str().unwrap().contains("could not get in"),
            "{why}"
        );

        ada.ok(&json!({"t": "BeginSecondStep"}));
        let wrong = ada.call(&json!({"t": "PassSecondStep", "code": "12345"}));
        assert!(
            wrong["error"]
                .as_str()
                .unwrap()
                .starts_with("That code is not right")
        );
        assert_eq!(set_up(&ada, &pool, &runtime).len(), 10);
        assert_eq!(state(&ada)["spare"], 10);
        ada.phone.forget();
        ada.ok(&json!({"t": "AskSecondStep", "on": true}));
        ada.phone.sees("the rule", |e| {
            e["t"] == "Security" && e["secondStep"] == true
        });
        ada.phone.sees("it sent", |e| e["waiting"] == 0);

        // Mia sets one up to get in, and is in at once.
        let his = phone(&server, workspace, mia, &theirs, "SecondStep");
        his.phone.sees("what is missing", |e| {
            let needs = open(e)["needs"].as_str();
            needs.is_some_and(|needs| needs.contains("second step"))
        });
        let spare = set_up(&his, &pool, &runtime);
        let inside = his.phone.sees("the workspace", |e| e["link"] == "Online");
        assert_eq!(open(&inside)["needs"], Value::Null);

        // A lost phone: Ada takes it away. Only a new sign-in of Mia sets up another.
        ada.phone.sees("that she may", |e| {
            e["t"] == "Member" && e["canResetStep"] == true
        });
        his.phone.forget();
        ada.ok(&json!({"t": "ResetSecondStep", "user": mia}));
        his.phone
            .sees("where to sign in", |e| e["state"] == "SignedOut");
        let (_, theirs) = runtime.block_on(session(&pool, mia));
        let his = phone(&server, workspace, mia, &theirs, "SecondStep");
        assert_eq!(state(&his)["on"], false);
        let old = his.call(&json!({"t": "PassSecondStep", "code": spare[0]}));
        assert!(old["error"].is_string(), "{old}");

        // Nobody resets their own, and Mia no one's.
        for (of, user) in [(&ada, ada_id(&ada)), (&his, ada_id(&ada))] {
            let reply = of.call(&json!({"t": "ResetSecondStep", "user": user}));
            assert_eq!(reply["error"], "You're not allowed to do that here.");
        }
        let off = ada.call(&json!({"t": "EndSecondStep", "code": "000"}));
        assert!(
            off["error"]
                .as_str()
                .unwrap()
                .starts_with("That code is not right")
        );
    })
    .await
    .unwrap();
}

fn ada_id(of: &Device) -> Value {
    of.phone.sees("herself", |e| {
        e["t"] == "Session" && e["me"]["id"].is_string()
    })["me"]["id"]
        .clone()
}

#[sqlx::test(migrations = "../../migrations")]
async fn everybody_signs_in_again_and_comes_back_here(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@acme.studio", "acme", "Acme")
        .await
        .unwrap();
    // In one workspace alone the sign-in itself would end.
    bootstrap(&pool, "ada@acme.studio", "beta", "Beta")
        .await
        .unwrap();
    let address = start(pool.clone()).await;
    let (_, refresh) = session(&pool, ada).await;
    let server = format!("http://{address}");
    let device = tokio::task::spawn_blocking(move || {
        let ada = phone(&server, workspace, ada, &refresh, "Online");
        ada.ok(&json!({"t": "Watch", "screens": [{"t": "Security"}]}));
        let rules = ada.phone.sees("the rules", |e| e["t"] == "Security");
        assert_eq!(rules["sessionChoices"], json!([1, 7, 30, 90]));
        assert_eq!(
            (&rules["sessionDays"], &rules["domains"]),
            (&Value::Null, &json!([]))
        );

        let own = ada.call(&json!({"t": "SetDomains", "text": "other.com"}));
        assert_eq!(
            own["error"],
            "You could not get in yourself: your address is ada@acme.studio."
        );
        ada.ok(&json!({"t": "SetDomains", "text": "acme.studio other.com"}));
        ada.ok(&json!({"t": "SetSessionDays", "days": 30}));
        // Each rule leaves the others.
        ada.phone.sees("both rules", |e| {
            e["t"] == "Security"
                && e["sessionDays"] == 30
                && e["domains"] == json!(["acme.studio", "other.com"])
        });
        assert!(ada.call(&json!({"t": "SetSessionDays", "days": 5}))["error"].is_string());
        ada.phone.sees("it sent", |e| e["waiting"] == 0);
        assert!(
            ada.phone
                .said
                .lock()
                .unwrap()
                .1
                .iter()
                .all(|e| e["t"] != "Notice")
        );

        ada.ok(&json!({"t": "SignEverybodyOut"}));
        let shut = ada.phone.sees("a closed door", |e| e["link"] == "SignIn");
        assert!(open(&shut)["needs"].is_string(), "{shut}");

        ada.ok(&json!({"t": "SignInAgain"}));
        let out = ada
            .phone
            .sees("where to sign in", |e| e["state"] == "SignedOut");
        assert_eq!(out["reason"], "Sign in again to open Acme.");
        ada
    })
    .await
    .unwrap();
    // The old sign-in does not stay behind on the server.
    let until = Instant::now() + WAIT;
    loop {
        let live = "SELECT count(*) FROM sessions WHERE revoked_at IS NULL";
        let live: i64 = sqlx::query_scalar(live).fetch_one(&pool).await.unwrap();
        if live == 0 {
            break;
        }
        assert!(Instant::now() < until, "{live} left");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    drop(device);
}
