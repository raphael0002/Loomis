use std::sync::{Arc, Mutex};

use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair as _};
use axum::{
    Router,
    extract::{Path as Asked, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse as _, Redirect, Response as Answer},
    routing::get,
};
use tokio::net::TcpListener;
use uuid::Uuid;

use super::*;

/// A pair made for this test, and its public half as a build gets it.
fn pair() -> (Ed25519KeyPair, String) {
    let pair = Ed25519KeyPair::generate().unwrap();
    let mut der = KEY_HEAD.to_vec();
    der.extend_from_slice(pair.public_key().as_ref());
    (pair, STANDARD.encode(der))
}

fn sha(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .fold(String::new(), |text, byte| text + &format!("{byte:02x}"))
}

/// What the release job writes for `installer`.
fn sign(pair: &Ed25519KeyPair, version: &str, needs: &str, installer: &[u8]) -> String {
    sign_as("loomis-update 1", pair, version, needs, installer)
}

fn sign_as(
    first: &str,
    pair: &Ed25519KeyPair,
    version: &str,
    needs: &str,
    installer: &[u8],
) -> String {
    let said = format!(
        "{first}\nversion {version}\nserver {needs}\nsize {}\nsha256 {}\n",
        installer.len(),
        sha(installer)
    );
    let signature = STANDARD.encode(pair.sign(said.as_bytes()));
    format!("{said}signature {signature}\n")
}

/// GitHub's releases and a Loomis server in one, as the app sees them.
#[derive(Default)]
struct Site {
    latest: Mutex<&'static str>,
    signed: Mutex<Option<String>>,
    /// The same for phones.
    phone: Mutex<Option<String>>,
    installer: Mutex<Vec<u8>>,
    /// How many bytes come before the line breaks.
    breaks_after: Mutex<Option<usize>>,
    server: Mutex<Option<&'static str>>,
    asked: Mutex<Vec<(String, HeaderMap)>>,
}

impl Site {
    async fn open(self) -> (Arc<Self>, String) {
        let site = Arc::new(self);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let app = Router::new()
            .fallback(get(async |site, asked, headers| {
                Self::answer(site, &asked, headers)
            }))
            .route(
                "/releases/download/{tag}/{file}",
                get(async |site, asked, headers| Self::file(site, asked, headers)),
            )
            .with_state(Arc::clone(&site));
        tokio::spawn(async move { axum::serve(listener, app).await });
        (site, base)
    }

    fn answer(State(site): State<Arc<Self>>, uri: &axum::http::Uri, headers: HeaderMap) -> Answer {
        let path = uri.to_string();
        site.asked.lock().unwrap().push((path.clone(), headers));
        let latest = *site.latest.lock().unwrap();
        match path.as_str() {
            "/releases/latest" if latest.is_empty() => Redirect::to("/releases").into_response(),
            "/releases/latest" => Redirect::to(&format!("/releases/tag/{latest}")).into_response(),
            "/version" => match *site.server.lock().unwrap() {
                Some(version) => version.into_response(),
                None => StatusCode::NOT_FOUND.into_response(),
            },
            "/releases" => "all".into_response(),
            path if path.starts_with("/releases/tag/") => "a page".into_response(),
            _ => StatusCode::NOT_FOUND.into_response(),
        }
    }

    fn file(
        State(site): State<Arc<Self>>,
        Asked((tag, file)): Asked<(String, String)>,
        headers: HeaderMap,
    ) -> Answer {
        site.asked
            .lock()
            .unwrap()
            .push((format!("{tag}/{file}"), headers));
        let signed = match file.as_str() {
            "Loomis-update.txt" => Some(&site.signed),
            "Loomis-phone-update.txt" => Some(&site.phone),
            _ => None,
        };
        if let Some(signed) = signed {
            return match signed.lock().unwrap().clone() {
                Some(text) => text.into_response(),
                None => StatusCode::NOT_FOUND.into_response(),
            };
        }
        let whole = site.installer.lock().unwrap().clone();
        let Some(at) = *site.breaks_after.lock().unwrap() else {
            return whole.into_response();
        };
        let parts = [
            Ok(whole[..at].to_vec()),
            Err(io::Error::from(io::ErrorKind::ConnectionReset)),
        ];
        let body = axum::body::Body::from_stream(futures_util::stream::iter(parts));
        ([(header::CONTENT_LENGTH, whole.len())], body).into_response()
    }

    fn asked(&self, what: &str) -> usize {
        let asked = self.asked.lock().unwrap();
        asked.iter().filter(|(path, _)| path.contains(what)).count()
    }
}

const NEW: &[u8] = b"the new installer";

fn site(pair: &Ed25519KeyPair) -> Site {
    Site {
        latest: Mutex::new("v0.7.0"),
        signed: Mutex::new(Some(sign(pair, "0.7.0", "0.6.0", NEW))),
        installer: Mutex::new(NEW.to_vec()),
        server: Mutex::new(Some("0.6.0")),
        ..Site::default()
    }
}

fn updates(base: &str, keys: &str) -> Updates {
    let running = "0.6.0".parse().unwrap();
    Updates::at(&format!("{base}/releases"), keys, running).unwrap()
}

fn folder() -> PathBuf {
    std::env::temp_dir().join(format!("loomis-update-{}", Uuid::now_v7()))
}

fn installer(update: Option<Update>) -> Installer {
    match update.map(|update| update.way) {
        Some(Way::Install(installer)) => installer,
        other => panic!("not an installer: {other:?}"),
    }
}

#[tokio::test]
async fn a_signed_new_version_is_found_and_fetched_once() {
    let (pair, key) = pair();
    let (site, base) = site(&pair).open().await;
    let updates = updates(&base, &key);
    let found = updates.look(&base).await.unwrap().unwrap();
    assert_eq!(found.version.to_string(), "0.7.0");
    assert_eq!(found.page, format!("{base}/releases/tag/v0.7.0"));
    if !cfg!(windows) {
        assert_eq!(found.way, Way::Page);
        return;
    }
    let (installer, folder) = (installer(Some(found)), folder());
    let file = updates.fetch(&installer, &folder, |_| {}).await.unwrap();
    assert_eq!(fs::read(&file).unwrap(), NEW);
    assert_eq!(
        updates.fetch(&installer, &folder, |_| {}).await.unwrap(),
        file
    );
    assert_eq!(site.asked("Loomis-Setup-0.7.0.exe"), 1);
    // The installer and what vouches for it.
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 2);
    clear_updates(&folder, None).unwrap();
    clear_updates(&folder, None).unwrap();
    assert!(!folder.exists());
}

#[tokio::test]
async fn the_second_key_is_trusted_as_well() {
    let ((_, first), (second, key)) = (pair(), pair());
    let (_, base) = site(&second).open().await;
    let updates = updates(&base, &format!("{first}, {key}"));
    assert!(updates.look(&base).await.unwrap().is_some());
}

#[tokio::test]
async fn nothing_about_the_person_is_sent() {
    let (pair, key) = pair();
    let (site, base) = site(&pair).open().await;
    updates(&base, &key).look(&base).await.unwrap();
    for (path, headers) in site.asked.lock().unwrap().iter() {
        let mut names: Vec<_> = headers.keys().map(ToString::to_string).collect();
        names.sort();
        let agent = headers
            .get("user-agent")
            .map(|agent| agent.to_str().unwrap());
        assert!(!path.contains('?'), "{path}");
        assert!(agent.is_none_or(|agent| agent == "Loomis"), "{agent:?}");
        names.retain(|name| !["accept", "host", "user-agent", "referer"].contains(&name.as_str()));
        assert!(names.is_empty(), "{path}: {names:?}");
    }
}

#[tokio::test]
async fn the_same_an_older_and_no_version_are_nothing_new() {
    let (pair, key) = pair();
    let (site, base) = site(&pair).open().await;
    let updates = updates(&base, &key);
    for latest in ["v0.6.0", "v0.5.9", "v0.7", "nightly", ""] {
        *site.latest.lock().unwrap() = latest;
        assert_eq!(updates.look(&base).await.unwrap(), None, "{latest}");
    }
    assert_eq!(site.asked("Loomis-update.txt"), 0);
}

/// GitHub says 404 to everybody who is not signed in, as the app never is.
#[tokio::test]
async fn a_private_repository_is_told_from_no_network() {
    let (pair, key) = pair();
    let (_site, base) = site(&pair).open().await;
    let updates = updates(&format!("{base}/private"), &key);
    let error = updates.look(&base).await.unwrap_err();
    assert!(matches!(error, UpdateError::Hidden), "{error}");
}

/// Someone who can change the release but has no key.
#[tokio::test]
async fn a_changed_or_foreign_signature_is_refused() {
    let ((pair, key), (stranger, _)) = (pair(), pair());
    let (site, base) = site(&pair).open().await;
    let updates = updates(&base, &key);
    let good = sign(&pair, "0.7.0", "0.6.0", NEW);
    let old = sign(&pair, "0.6.5", "0.6.0", NEW);
    for (what, text) in [
        ("another key", sign(&stranger, "0.7.0", "0.6.0", NEW)),
        ("another size", good.replace("size 17", "size 18")),
        ("another hash", good.replace(&sha(NEW), &sha(b"harmful"))),
        (
            "another server",
            good.replace("server 0.6.0", "server 0.1.0"),
        ),
        ("another release's", old),
        (
            "no signature",
            good.split("signature").next().unwrap().to_owned(),
        ),
        (
            "a line more",
            good.replace("signature ", "more 1\nsignature "),
        ),
        ("nothing", String::new()),
        ("not base64", "loomis-update 1\nsignature *".to_owned()),
        ("too long", format!("{good}{}", "\n".repeat(5000))),
    ] {
        *site.signed.lock().unwrap() = Some(text);
        // Said, with the version: whoever has only old keys has to hear of it somewhere.
        let error = updates.look(&base).await.unwrap_err().to_string();
        assert!(
            error.contains("Loomis 0.7.0 is out, but"),
            "{what}: {error}"
        );
        assert!(error.contains("not signed with a key"), "{what}: {error}");
    }
}

/// Made once by `installer/sign-update.sh`, as the release job makes it, with a key that was
/// thrown away.
#[test]
fn what_openssl_signs_is_read() {
    const KEY: &str = "MCowBQYDK2VwAyEAgCzIETpi3Hb0e99Z7+s/R6znWlnK+ue3juWFyGwA284=";
    const SIGNED: &str = "loomis-update 1
version 99.0.0
server 0.2.0
size 13
sha256 677c93aa613cf4ca6ad3b1083a7bbec27e691668a5eecb02e08a93ff55049589
signature 48PbHGQrC1SFhI+rwg/AXdM2X0ZQdADXAnkMBt/xfT96Q18RRJMj8rhV8qW2jX7fHg2Yk6VBTeiaTf/q1WCNCA==
";
    let keys = [public_key(KEY).unwrap()];
    let (needs, installer) = signed(SIGNED.as_bytes(), &keys, WINDOWS.first_line).unwrap();
    assert_eq!(needs.to_string(), "0.2.0");
    assert_eq!(installer.name(), "Loomis-Setup-99.0.0.exe");
    assert_eq!(installer.sha256, *Sha256::digest(b"not a program"));
    // What a copy on Windows may make of it: refused, not misread.
    assert_eq!(
        signed(
            SIGNED.replace('\n', "\r\n").as_bytes(),
            &keys,
            WINDOWS.first_line
        ),
        None
    );
}

#[test]
fn a_signed_text_that_says_too_little_or_too_much_is_refused() {
    let (pair, key) = pair();
    let keys = [public_key(&key).unwrap()];
    let read = |said: &str| {
        let signature = STANDARD.encode(pair.sign(said.as_bytes()));
        signed(
            format!("{said}signature {signature}\n").as_bytes(),
            &keys,
            WINDOWS.first_line,
        )
    };
    let hash = sha(NEW);
    let text = |first: &str, size: &str, hash: &str| {
        format!("{first}\nversion 0.7.0\nserver 0.6.0\nsize {size}\nsha256 {hash}\n")
    };
    assert!(read(&text("loomis-update 1", "17", &hash)).is_some());
    // Room for what later versions may say.
    let more = format!("{}mac 1\n", text("loomis-update 1", "17", &hash));
    assert!(read(&more).is_some());
    for said in [
        text("loomis-update 2", "17", &hash),
        text("loomis-update 1", "-17", &hash),
        text("loomis-update 1", "209715201", &hash),
        text("loomis-update 1", "17", &hash[2..]),
        text("loomis-update 1", "17", &hash.replace(&hash[..2], "+1")),
        "loomis-update 1\nversion 0.7.0\n".to_owned(),
    ] {
        assert_eq!(read(&said), None, "{said}");
    }
}

#[tokio::test]
async fn without_keys_it_only_tells_and_with_them_it_wants_a_signature() {
    let (pair, key) = pair();
    let (site, base) = site(&pair).open().await;
    for keys in ["", "not a key", &STANDARD.encode([7; 32])] {
        let found = updates(&base, keys).look(&base).await.unwrap().unwrap();
        assert_eq!(found.way, Way::Page, "{keys}");
    }
    assert_eq!(site.asked("download"), 0);
    *site.signed.lock().unwrap() = None;
    let refused = updates(&base, &key).look(&base).await;
    assert!(matches!(refused, Err(UpdateError::Signature(_))));
}

#[tokio::test]
async fn an_older_server_goes_first() {
    let (pair, key) = pair();
    let (site, base) = site(&pair).open().await;
    let updates = updates(&base, &key);
    for server in [Some("0.5.0"), None, Some("something")] {
        *site.server.lock().unwrap() = server;
        let found = updates.look(&base).await.unwrap().unwrap();
        let needs = "0.6.0".parse().unwrap();
        assert_eq!(found.way, Way::ServerFirst(needs), "{server:?}");
    }
    // A server that does not answer is not an old one.
    let gone = updates.look("http://127.0.0.1:1").await;
    assert!(matches!(gone, Err(UpdateError::Http(_))), "{gone:?}");
    // One that says too much does not say its version.
    *site.server.lock().unwrap() =
        Some(concat!("0.6.0", "                    ").repeat(300).leak());
    let found = updates.look(&base).await.unwrap().unwrap();
    assert!(matches!(found.way, Way::ServerFirst(_)), "{found:?}");
}

#[tokio::test]
async fn an_update_for_every_server_does_not_ask_one() {
    let (pair, key) = pair();
    let (site, base) = site(&pair).open().await;
    *site.signed.lock().unwrap() = Some(sign(&pair, "0.7.0", "0.2.0", NEW));
    let found = updates(&base, &key).look("http://127.0.0.1:1").await;
    let found = found.unwrap().unwrap();
    assert!(!matches!(found.way, Way::ServerFirst(_)), "{found:?}");
    updates(&base, &key).look(&base).await.unwrap();
    assert_eq!(site.asked("/version"), 0);
}

/// Restart may be pressed while a newer one is still on its way, or did not get here.
#[cfg(windows)]
#[tokio::test]
async fn the_installer_that_is_here_stays_until_the_newer_one_is() {
    let (pair, key) = pair();
    let (site, base) = site(&pair).open().await;
    let (updates, folder) = (updates(&base, &key), folder());
    let first = installer(updates.look(&base).await.unwrap());
    let ready = updates.fetch(&first, &folder, |_| {}).await.unwrap();

    *site.latest.lock().unwrap() = "v0.8.0";
    *site.signed.lock().unwrap() = Some(sign(&pair, "0.8.0", "0.6.0", b"the newest one"));
    let second = installer(updates.look(&base).await.unwrap());
    updates.fetch(&second, &folder, |_| {}).await.unwrap_err();
    assert_eq!(fs::read(&ready).unwrap(), NEW);
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 2);

    *site.installer.lock().unwrap() = b"the newest one".to_vec();
    let newest = updates.fetch(&second, &folder, |_| {}).await.unwrap();
    assert_eq!(fs::read(&ready).unwrap(), NEW);
    clear_updates(&folder, Some(&newest)).unwrap();
    assert!(newest.exists() && !ready.exists());
    clear_updates(&folder, None).unwrap();
}

#[cfg(windows)]
#[tokio::test]
async fn a_download_that_is_cut_off_or_changed_is_deleted() {
    let (pair, key) = pair();
    let (site, base) = site(&pair).open().await;
    let (updates, folder) = (updates(&base, &key), folder());
    let installer = installer(updates.look(&base).await.unwrap());

    *site.breaks_after.lock().unwrap() = Some(5);
    let cut = updates.fetch(&installer, &folder, |_| {}).await;
    assert!(matches!(cut, Err(UpdateError::Http(_))), "{cut:?}");
    assert!(!folder.exists());
    *site.breaks_after.lock().unwrap() = None;

    for other in [
        &b"the new instal"[..],
        b"the bad installer",
        &vec![b'x'; 90_000],
    ] {
        *site.installer.lock().unwrap() = other.to_vec();
        let changed = updates.fetch(&installer, &folder, |_| {}).await;
        assert!(matches!(changed, Err(UpdateError::Changed)), "{changed:?}");
        assert!(!folder.exists());
    }

    // The next try starts anew, over whatever is there.
    *site.installer.lock().unwrap() = NEW.to_vec();
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("Loomis-Setup-0.7.0.exe"), b"the bad installer").unwrap();
    fs::write(folder.join("Loomis-Setup-0.6.0.exe"), b"an older one").unwrap();
    let file = updates.fetch(&installer, &folder, |_| {}).await.unwrap();
    assert_eq!(fs::read(&file).unwrap(), NEW);
    clear_updates(&folder, Some(&file)).unwrap();
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 2);
    clear_updates(&folder, None).unwrap();
}

/// The file could be changed between the download and the click on Restart.
#[cfg(windows)]
#[tokio::test]
async fn a_file_changed_after_the_download_is_not_started() {
    let (pair, key) = pair();
    let (_, base) = site(&pair).open().await;
    let (updates, folder) = (updates(&base, &key), folder());
    let installer = installer(updates.look(&base).await.unwrap());
    let file = updates.fetch(&installer, &folder, |_| {}).await.unwrap();
    {
        let _held = verified(&file, &installer).unwrap();
        assert!(fs::write(&file, b"the bad installer").is_err());
        assert!(fs::remove_file(&file).is_err());
    }
    fs::write(&file, b"the bad installer").unwrap();
    let started = start_update(&file, &installer, "default");
    assert!(matches!(started, Err(UpdateError::Changed)), "{started:?}");
    assert!(!file.exists(), "it says so");
    clear_updates(&folder, None).unwrap();
    let gone = start_update(&file, &installer, "default");
    assert!(matches!(gone, Err(UpdateError::Io(_))), "{gone:?}");
}

/// What is signed is what runs, with the words the installer knows.
#[cfg(windows)]
#[test]
fn a_signed_program_is_started_without_questions_for_its_profile() {
    let folder = folder();
    fs::create_dir_all(&folder).unwrap();
    // A program of Windows that ends at once and minds no arguments.
    let file = folder.join("Loomis-Setup-0.7.0.exe");
    let windows = std::env::var("SystemRoot").unwrap();
    fs::copy(format!("{windows}/System32/hostname.exe"), &file).unwrap();
    let bytes = fs::read(&file).unwrap();
    let installer = Installer {
        version: "0.7.0".parse().unwrap(),
        size: bytes.len() as u64,
        sha256: Sha256::digest(&bytes).into(),
        signed: String::new(),
    };
    start_update(&file, &installer, "default").unwrap();
}

#[tokio::test]
async fn a_page_over_plain_http_is_not_followed_from_https() {
    let updates = Updates::at("https://127.0.0.1:1/releases", "", "0.6.0".parse().unwrap());
    let error = updates
        .unwrap()
        .http
        .get("http://127.0.0.1:1/")
        .send()
        .await;
    assert!(error.unwrap_err().is_builder());
}

#[test]
fn only_a_loomis_beside_its_uninstaller_updates_itself() {
    let folder = std::env::temp_dir().join(format!("loomis-installed-{}", Uuid::now_v7()));
    fs::create_dir_all(&folder).unwrap();
    let program = folder.join("Loomis.exe");
    assert!(!is_installed(&program), "a portable one");
    fs::write(folder.join("unins000.exe"), "").unwrap();
    assert_eq!(is_installed(&program), cfg!(windows));
    fs::remove_dir_all(&folder).unwrap();
}

#[tokio::test]
async fn a_download_tells_how_far_it_is() {
    let (pair, key) = pair();
    let (_, base) = site(&pair).open().await;
    let updates = Updates {
        installs: true,
        ..updates(&base, &key)
    };
    let installer = installer(updates.look(&base).await.unwrap());
    assert_eq!(installer.size(), NEW.len() as u64);
    let (told, folder) = (Mutex::new(Vec::new()), folder());
    let fetch = updates.fetch(&installer, &folder, |done| told.lock().unwrap().push(done));
    fetch.await.unwrap();
    let told = told.into_inner().unwrap();
    assert!(told.is_sorted(), "{told:?}");
    assert_eq!(told.last(), Some(&installer.size()));
    clear_updates(&folder, None).unwrap();
}

#[tokio::test]
async fn what_was_fetched_is_known_at_the_next_start_without_a_network() {
    let (pair, key) = pair();
    let (site, base) = site(&pair).open().await;
    let updates = Updates {
        installs: true,
        ..updates(&base, &key)
    };
    let folder = folder();
    assert_eq!(updates.waiting(&folder, None), None);
    let installer = installer(updates.look(&base).await.unwrap());
    let file = updates.fetch(&installer, &folder, |_| {}).await.unwrap();
    clear_updates(&folder, Some(&file)).unwrap();
    let asked = site.asked("");
    let waits = Some((installer.clone(), file.clone()));
    assert_eq!(updates.waiting(&folder, None), waits);
    assert_eq!(site.asked(""), asked);

    let (_, other) = self::pair();
    let of = |keys: &str, running: &str| {
        let running = running.parse().unwrap();
        let mut other = Updates::at(&base, keys, running).unwrap();
        other.installs = true;
        other
    };
    assert_eq!(
        of(&other, "0.6.0").waiting(&folder, None),
        None,
        "another key"
    );
    assert_eq!(of("", "0.6.0").waiting(&folder, None), None, "no key");
    let tried = Some(installer.version());
    assert_eq!(updates.waiting(&folder, tried), None, "tried before");
    let by_hand = Updates {
        installs: false,
        ..updates.clone()
    };
    assert_eq!(by_hand.waiting(&folder, None), None, "the portable one");
    fs::write(&file, b"the bad installer").unwrap();
    assert_eq!(updates.waiting(&folder, None), None, "changed since");
    assert_eq!(of(&key, "0.7.0").waiting(&folder, None), None, "installed");
    assert!(!file.exists(), "what is in place takes no room");
    clear_updates(&folder, None).unwrap();
}

#[test]
fn one_version_is_put_in_place_by_itself_once() {
    let dir = folder();
    fs::create_dir_all(&dir).unwrap();
    let (new, newer) = ("0.7.0".parse().unwrap(), "0.7.1".parse().unwrap());
    assert!(first_try(&dir, new));
    assert!(!first_try(&dir, new));
    assert!(first_try(&dir, newer));
    assert_eq!(was_tried(&dir), Some(newer));
    fs::remove_dir_all(&dir).unwrap();
    assert!(
        !first_try(&dir, new),
        "one that cannot be kept is not tried"
    );
}

#[tokio::test]
async fn a_phone_gets_the_file_that_was_signed_for_phones() {
    let (pair, key) = pair();
    let apk = sign_as("loomis-phone-update 1", &pair, "0.7.0", "0.6.0", b"the app");
    let site = Site {
        phone: Mutex::new(Some(apk)),
        ..site(&pair)
    };
    let (_, base) = site.open().await;
    let updates = updates(&base, &key).for_phones();
    let file = installer(updates.look(&base).await.unwrap());
    assert_eq!(file.size(), 7);
    assert_eq!(file.sha256(), sha(b"the app"));
    let address = format!("{base}/releases/download/v0.7.0/Loomis-0.7.0.apk");
    assert_eq!(updates.phone_file(file.version), address);
}

#[tokio::test]
async fn a_phone_is_not_told_of_a_release_nobody_signed_for_phones() {
    let (stranger, _) = pair();
    let (pair, key) = pair();
    let phone = |pair, version| sign_as("loomis-phone-update 1", pair, version, "0.6.0", b"app");
    for (what, signed) in [
        ("another key", phone(&stranger, "0.7.0")),
        ("another release", phone(&pair, "0.6.5")),
        ("what is for Windows", sign(&pair, "0.7.0", "0.6.0", b"app")),
    ] {
        let site = Site {
            phone: Mutex::new(Some(signed)),
            ..site(&pair)
        };
        let (_, base) = site.open().await;
        let looked = updates(&base, &key).for_phones().look(&base).await;
        assert!(matches!(looked, Err(UpdateError::Signature(_))), "{what}");
    }
}

#[tokio::test]
async fn a_release_without_its_phone_file_is_not_for_phones_yet() {
    let (pair, key) = pair();
    let (_, base) = site(&pair).open().await;
    let looked = updates(&base, &key).for_phones().look(&base).await;
    assert!(matches!(looked, Err(UpdateError::NotYet(version)) if version.to_string() == "0.7.0"));
}

#[tokio::test]
async fn a_phone_file_does_not_vouch_for_an_installer() {
    let (pair, key) = pair();
    let apk = sign_as("loomis-phone-update 1", &pair, "0.7.0", "0.6.0", NEW);
    let site = Site {
        signed: Mutex::new(Some(apk)),
        ..site(&pair)
    };
    let (_, base) = site.open().await;
    let looked = updates(&base, &key).look(&base).await;
    assert!(matches!(looked, Err(UpdateError::Signature(_))));
}
