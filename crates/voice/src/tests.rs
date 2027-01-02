//! Made-up sound, a real `LiveKit` on this computer, and passes into it.
use std::{
    f64::consts::TAU,
    path::PathBuf,
    process::{Child, Command, Stdio},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use domain::UserId;
use hmac::{Hmac, KeyInit as _, Mac as _};
use livekit::webrtc::{
    audio_frame::AudioFrame,
    audio_source::{AudioSourceOptions, native::NativeAudioSource},
};
use protocol::{Secret, VoicePass};
use serde_json::json;
use sha2::Sha256;
use uuid::Uuid;

use crate::sound::Sound;

const RATE: u32 = 48_000;
const FRAME: u32 = RATE / 100;

/// A tone, or silence, for as long as the runtime runs. Never opens a device.
pub(crate) fn made(loud: bool) -> Sound {
    tone(if loud { 8_000. } else { 0. })
}

pub(crate) fn tone(height: f64) -> Sound {
    let source = NativeAudioSource::new(AudioSourceOptions::default(), RATE, 1, 0);
    let to = source.clone();
    tokio::spawn(async move {
        let mut every = tokio::time::interval(Duration::from_millis(10));
        let mut at = 0_u32;
        loop {
            every.tick().await;
            let sample = |n: u32| {
                let turn = f64::from(at + n) * 440. / f64::from(RATE);
                #[expect(clippy::cast_possible_truncation, reason = "a sample is an i16")]
                let sample = ((turn * TAU).sin() * height) as i16;
                sample
            };
            let data: Vec<i16> = (0..FRAME).map(sample).collect();
            at = (at + FRAME) % RATE;
            let frame = AudioFrame {
                data: data.into(),
                sample_rate: RATE,
                num_channels: 1,
                samples_per_channel: FRAME,
            };
            if to.capture_frame(&frame).await.is_err() {
                return;
            }
        }
    });
    Sound::Made(source)
}

fn trial() -> PathBuf {
    // Set in a worktree, which has no `local/voice-trial` of its own.
    let elsewhere = std::env::var_os("LOOMIS_VOICE_TRIAL").map(PathBuf::from);
    elsewhere.unwrap_or_else(|| {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../local/voice-trial")
    })
}

/// Where the `LiveKit` of the trial listens, by its settings.
fn address() -> String {
    let yaml = std::fs::read_to_string(trial().join("server.yaml")).unwrap();
    let port = yaml.lines().find_map(|line| line.strip_prefix("port: "));
    format!("127.0.0.1:{}", port.unwrap().trim())
}

/// The `LiveKit` of the trial, on this computer only.
pub(crate) struct Server(Child);

impl Server {
    pub(crate) async fn start() -> Self {
        let child = Command::new(trial().join("dl/server/livekit-server.exe"))
            .arg("--config")
            .arg(trial().join("server.yaml"))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let server = Self(child);
        for _ in 0..100 {
            if tokio::net::TcpStream::connect(address()).await.is_ok() {
                return server;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("LiveKit did not start");
    }

    pub(crate) fn stop(&mut self) {
        self.0.kill().ok();
        self.0.wait().ok();
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop();
    }
}

pub(crate) fn somebody() -> UserId {
    UserId::from_uuid(Uuid::now_v7())
}

/// A pass as the Loomis server signs it.
pub(crate) fn pass(who: UserId, room: &str) -> VoicePass {
    pass_for(who, room, &["microphone"])
}

pub(crate) fn pass_for(who: UserId, room: &str, sources: &[&str]) -> VoicePass {
    signed(
        &who.to_string(),
        &json!({"roomJoin": true, "room": room, "canSubscribe": true, "canPublish": true,
            "canPublishSources": sources, "canPublishData": false}),
    )
}

/// How long pictures may wait for lost pieces, in ms; without one `LiveKit` does not say.
fn delay(name: &str) -> u32 {
    let set = std::env::var(format!("LOOMIS_FILM_{name}")).ok();
    set.and_then(|set| set.parse().ok()).unwrap_or(0)
}

fn signed(who: &str, video: &serde_json::Value) -> VoicePass {
    let yaml = std::fs::read_to_string(trial().join("server.yaml")).unwrap();
    let secret = yaml
        .lines()
        .find_map(|line| line.trim().strip_prefix("trial: "));
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let part = |value: serde_json::Value| URL_SAFE_NO_PAD.encode(value.to_string());
    let head = part(json!({"alg": "HS256", "typ": "JWT"}));
    let rights = part(json!({
        "iss": "trial", "sub": who, "nbf": now - 5, "exp": now + 60, "video": video,
        "roomConfig": {"minPlayoutDelay": delay("LEAST"), "maxPlayoutDelay": delay("MOST")},
    }));
    let body = format!("{head}.{rights}");
    let secret = secret.unwrap().trim_matches('"');
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(body.as_bytes());
    let signed = URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes());
    VoicePass {
        url: format!("ws://{}", address()),
        pass: Secret::new(format!("{body}.{signed}")),
    }
}

/// Asks the `LiveKit` of the trial about `room`, as the Loomis server does.
pub(crate) async fn ask(method: &str, room: &str, body: serde_json::Value) -> serde_json::Value {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    let pass = signed("server", &json!({"roomAdmin": true, "room": room})).pass;
    let body = body.to_string();
    let request = format!(
        "POST /twirp/livekit.RoomService/{method} HTTP/1.0\r\nHost: trial\r\n\
         Authorization: Bearer {}\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\n\r\n{body}",
        pass.expose(),
        body.len(),
    );
    let mut line = tokio::net::TcpStream::connect(address()).await.unwrap();
    line.write_all(request.as_bytes()).await.unwrap();
    let mut answer = String::new();
    line.read_to_string(&mut answer).await.unwrap();
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    assert!(head.contains(" 200 "), "{answer}");
    serde_json::from_str(body).unwrap()
}

/// Lets someone send `sources` and nothing else from now on.
pub(crate) async fn permit(who: UserId, room: &str, sources: &[&str]) {
    let body = json!({"room": room, "identity": who.to_string(), "permission": {
        "canSubscribe": true, "canPublish": true, "canPublishSources": sources,
        "canPublishData": false,
    }});
    ask("UpdateParticipant", room, body).await;
}

/// How many films of `source` the call server has from someone.
pub(crate) async fn sent(who: UserId, room: &str, source: &str) -> usize {
    let found = ask("ListParticipants", room, json!({"room": room})).await;
    let people = found["participants"].as_array().unwrap();
    let me = people.iter().find(|one| one["identity"] == who.to_string());
    let tracks = me.unwrap()["tracks"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    tracks
        .iter()
        .filter(|track| track["source"] == source)
        .count()
}

/// Joining needs the stack of a call's own thread, in a debug build at least.
pub(crate) fn on_a_call_thread<F>(work: F)
where
    F: AsyncFnOnce() + Send + 'static,
{
    crate::pick_tls();
    crate::on_own_thread("test", work).unwrap().join().unwrap();
}

#[test]
fn one_call_waits_until_the_one_before_it_ended() {
    let (told, order) = std::sync::mpsc::channel();
    let (started, begun) = std::sync::mpsc::channel();
    let first = told.clone();
    let one = crate::on_own_thread("one", async move || {
        started.send(()).unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
        first.send(1).unwrap();
    });
    begun.recv().unwrap();
    let two = crate::on_own_thread("two", async move || told.send(2).unwrap());
    one.unwrap().join().unwrap();
    two.unwrap().join().unwrap();
    assert_eq!(order.iter().collect::<Vec<_>>(), [1, 2]);
}

#[test]
fn who_may_not_speak_is_silent() {
    let listens = crate::Setup::default();
    assert!(listens.silent());
    let speak = crate::Setup {
        speak: true,
        ..listens
    };
    assert!(!speak.silent());
}
