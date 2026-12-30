//! The second step: six-digit codes from an app on somebody's phone (RFC 6238), for workspaces that
//! ask for more than a sign-in. What makes the codes is kept encrypted, with a key that is only in
//! the server's settings; without that key there is no second step.
use std::sync::OnceLock;

use aws_lc_rs::{
    aead::{AES_256_GCM, Aad, NONCE_LEN, Nonce, RandomizedNonceKey},
    hmac,
};
use domain::UserId;
use protocol::{SecondStep, SecondStepCodes, SecondStepSecret, Secret};
use sqlx::PgPool;

use crate::{
    audit::{By, Kind},
    auth::{self, AuthError, note_everywhere},
    db,
    mail::{self, Letter},
};

/// How long a code lasts, in seconds, and how many digits it has: what every such app expects.
const STEP: u64 = 30;
const DIGITS: u32 = 1_000_000;
const SECRET_LEN: usize = 20;
const SPARE_CODES: usize = 10;
/// After so many wrong codes none is looked at for a while: `REST_MINUTES`, and twice as long after
/// each further one, up to `REST_MOST`. A day without a wrong one starts anew.
const WRONG_MAX: i16 = 5;
const REST_MINUTES: i64 = 15;
const REST_MOST: i64 = 4 * 60;
const BASE32: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

static KEY: OnceLock<RandomizedNonceKey> = OnceLock::new();

/// Offers the second step from now on, its secrets encrypted with a key made of `setting`
/// (`LOOMIS_SECRET_KEY`). Only the first call counts.
pub fn offer_second_step(setting: &str) -> Result<(), WeakKey> {
    if setting.len() < 32 {
        return Err(WeakKey);
    }
    let key = auth::hash_token(setting);
    let key = RandomizedNonceKey::new(&AES_256_GCM, &key).map_err(|_| WeakKey)?;
    KEY.get_or_init(|| key);
    Ok(())
}

#[derive(Debug, thiserror::Error)]
#[error("LOOMIS_SECRET_KEY needs at least 32 characters")]
pub struct WeakKey;

pub(crate) fn offered() -> bool {
    KEY.get().is_some()
}

fn key() -> Result<&'static RandomizedNonceKey, AuthError> {
    KEY.get().ok_or(AuthError::NotConfigured)
}

/// `plain` encrypted for `user`: moved to another person's row it does not open.
fn close(user: domain::UserId, plain: &[u8]) -> Result<Vec<u8>, AuthError> {
    let mut sealed = plain.to_vec();
    let nonce = key()?
        .seal_in_place_append_tag(Aad::from(user.as_uuid().as_bytes()), &mut sealed)
        .map_err(|_| AuthError::Random)?;
    sealed.splice(0..0, *nonce.as_ref());
    Ok(sealed)
}

fn open(user: domain::UserId, mut sealed: Vec<u8>) -> Result<Vec<u8>, AuthError> {
    let key = key()?;
    let opened = sealed
        .split_at_mut_checked(NONCE_LEN)
        .and_then(|(nonce, body)| {
            let nonce = Nonce::try_assume_unique_for_key(nonce).ok()?;
            let user = user.as_uuid();
            let whose = Aad::from(user.as_bytes());
            key.open_in_place(nonce, whose, body).ok()
        });
    // The key of the settings changed: the codes are lost, not the account.
    opened
        .map(|plain| plain.to_vec())
        .ok_or(AuthError::NotConfigured)
}

/// The code for half minute `step`.
fn code(secret: &[u8], step: u64) -> u32 {
    let key = hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, secret);
    let tag = hmac::sign(&key, &step.to_be_bytes());
    let tag = tag.as_ref();
    let at = tag.last().map_or(0, |last| usize::from(last & 0xf));
    let four = (tag.get(at..at + 4))
        .and_then(|four| four.try_into().ok())
        .map_or(0, u32::from_be_bytes);
    (four & 0x7fff_ffff) % DIGITS
}

/// The half minute whose code `given` is, if it is one of about now and later than `used`.
fn step_of(secret: &[u8], given: u32, now: u64, used: u64) -> Option<u64> {
    let step = now / STEP;
    // A phone's clock may be a little off.
    (step.saturating_sub(1)..=step + 1).find(|&at| at > used && code(secret, at) == given)
}

/// What somebody typed as a code: six digits, however they are grouped.
fn digits(typed: &str) -> Option<u32> {
    let typed: String = typed.chars().filter(|c| !c.is_whitespace()).collect();
    (typed.len() == 6 && typed.bytes().all(|c| c.is_ascii_digit()))
        .then(|| typed.parse().ok())
        .flatten()
}

fn base32(bytes: &[u8]) -> String {
    let mut text = String::new();
    let (mut held, mut bits) = (0_u32, 0);
    for &byte in bytes {
        held = (held << 8) | u32::from(byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            let index = usize::try_from((held >> bits) & 31).unwrap_or_default();
            text.push(char::from(BASE32[index]));
        }
        held &= (1 << bits) - 1;
    }
    if bits > 0 {
        let index = usize::try_from((held << (5 - bits)) & 31).unwrap_or_default();
        text.push(char::from(BASE32[index]));
    }
    text
}

/// Spare codes as they are typed, to compare them whatever their case and dashes.
fn plain_spare(typed: &str) -> String {
    typed
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_uppercase()
}

pub(crate) async fn state(pool: &PgPool, by: By) -> Result<SecondStep, AuthError> {
    let found = sqlx::query!(
        r#"SELECT confirmed_at IS NOT NULL AS "on!", cardinality(spare) AS "spare!"
           FROM second_steps WHERE user_id = $1"#,
        by.user.as_uuid()
    )
    .fetch_optional(pool)
    .await?;
    let passed = passed(pool, by).await?;
    Ok(SecondStep {
        offered: offered(),
        on: found.as_ref().is_some_and(|found| found.on),
        passed,
        spare: found.map_or(0, |found| u8::try_from(found.spare).unwrap_or_default()),
    })
}

/// Whether this sign-in passed the second step.
async fn passed(pool: &PgPool, by: By) -> Result<bool, AuthError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT second_step_at IS NOT NULL AS "passed!" FROM sessions WHERE id = $1"#,
        by.session
    )
    .fetch_optional(pool)
    .await?
    .unwrap_or_default())
}

/// A new secret for the caller's app, which counts once a first code of it is right. Who has one
/// already turns it off first, with a code.
pub(crate) async fn begin(pool: &PgPool, by: By) -> Result<SecondStepSecret, AuthError> {
    let mut secret = [0; SECRET_LEN];
    getrandom::fill(&mut secret).map_err(|_| AuthError::Random)?;
    let begun = sqlx::query!(
        "INSERT INTO second_steps (user_id, secret) VALUES ($1, $2) \
         ON CONFLICT (user_id) DO UPDATE SET secret = EXCLUDED.secret, created_at = now() \
         WHERE second_steps.confirmed_at IS NULL",
        by.user.as_uuid(),
        close(by.user, &secret)?
    )
    .execute(pool)
    .await?;
    if begun.rows_affected() == 0 {
        return Err(AuthError::BadRequest("the second step is on already"));
    }
    let email = sqlx::query_scalar!("SELECT email FROM users WHERE id = $1", by.user.as_uuid())
        .fetch_one(pool)
        .await?;
    let secret = base32(&secret);
    // An address holds nothing that ends the label, but for these.
    let label = email.replace('%', "%25").replace(['?', '#', '&', '/'], "_");
    Ok(SecondStepSecret {
        link: Secret::new(format!(
            "otpauth://totp/Loomis:{label}?secret={secret}&issuer=Loomis"
        )),
        secret: Secret::new(secret),
    })
}

/// Checks a code, which lets this sign-in into workspaces that ask for one. The first right one
/// turns the second step on, and its answer holds the spare codes.
pub(crate) async fn pass(pool: &PgPool, by: By, typed: &str) -> Result<SecondStepCodes, AuthError> {
    let (first, spare) = check(pool, by, typed, Then::Pass).await?;
    let what = match (first, spare) {
        (true, _) => "Turned on the second step",
        (_, true) => "Passed the second step with a spare code",
        _ => return Ok(SecondStepCodes::default()),
    };
    let codes = if first {
        new_spares(pool, by).await?
    } else {
        SecondStepCodes::default()
    };
    note_everywhere(pool, by, Kind::Security, what).await?;
    if first {
        tell(
            pool,
            by.user,
            "Your second step is on",
            "From now on Loomis asks you for a code from your phone. If you did not turn this on, \
             somebody else is signed in as you: ask an owner of your workspace to reset your \
             second step, which also signs them out.",
        )
        .await?;
    }
    Ok(codes)
}

/// Mails `user` something about their account that they should know if it was not them.
async fn tell(pool: &PgPool, user: UserId, title: &str, text: &str) -> Result<(), AuthError> {
    let Some(&workspace) = auth::workspaces_of(pool, user).await?.first() else {
        return Ok(());
    };
    let email = sqlx::query_scalar!("SELECT email FROM users WHERE id = $1", user.as_uuid())
        .fetch_one(pool)
        .await?;
    let letter = mail::letter(&Letter {
        subject: title.to_owned(),
        heading: title.to_owned(),
        intro: text.to_owned(),
        cards: Vec::new(),
        after: String::new(),
        button: None,
        reason: "You get this because you have an account on Loomis.".to_owned(),
        off: None,
    });
    let mut tx = db::begin_write(pool, workspace).await?;
    mail::queue(&mut tx, workspace, &email, letter, None).await?;
    tx.commit().await?;
    Ok(())
}

/// How many minutes no code is looked at after `wrong` wrong ones.
fn rest_after(wrong: i16) -> i64 {
    let past = u32::try_from(wrong - WRONG_MAX);
    past.map_or(0, |past| (REST_MINUTES << past.min(8)).min(REST_MOST))
}

/// Turns the caller's second step off, with a code of it.
pub(crate) async fn turn_off(pool: &PgPool, by: By, typed: &str) -> Result<(), AuthError> {
    check(pool, by, typed, Then::TurnOff).await?;
    note_everywhere(pool, by, Kind::Security, "Turned off the second step").await
}

#[derive(Clone, Copy, PartialEq)]
enum Then {
    Pass,
    TurnOff,
}

/// Whether it was the first code, and whether it was a spare one. An error for a wrong code.
async fn check(pool: &PgPool, by: By, typed: &str, then: Then) -> Result<(bool, bool), AuthError> {
    let whose = by.user.as_uuid();
    let mut tx = pool.begin().await?;
    // Locked until the end, so that of two tries at once each counts, and a code works once.
    let found = sqlx::query!(
        r#"SELECT secret, confirmed_at IS NOT NULL AS "on!", used_step, spare,
                  CASE WHEN wrong_at > now() - interval '1 day' THEN wrong ELSE 0::smallint
                  END AS "wrong!",
                  COALESCE(EXTRACT(EPOCH FROM now() - wrong_at)::bigint / 60, 0) AS "since!"
           FROM second_steps WHERE user_id = $1 FOR UPDATE"#,
        whose
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(AuthError::WrongCode)?;
    let secret = open(by.user, found.secret)?;
    let used = u64::try_from(found.used_step).unwrap_or_default();
    let rests = found.since < rest_after(found.wrong);
    let given = digits(typed).filter(|_| !rests);
    let step = given.and_then(|given| step_of(&secret, given, auth::unix_now(), used));
    let hash = auth::hash_token(&plain_spare(typed));
    let spare = found.on && step.is_none() && found.spare.contains(&hash);
    // Spare codes are too long to guess: they help whoever is kept out by somebody else's tries.
    if rests && !spare {
        return Err(AuthError::TooManyCodes);
    }
    if step.is_none() && !spare {
        let wrong = found.wrong.saturating_add(1);
        sqlx::query!(
            "UPDATE second_steps SET wrong = $2, wrong_at = now() WHERE user_id = $1",
            whose,
            wrong
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        if wrong == WRONG_MAX && found.on {
            tell(
                pool,
                by.user,
                "Wrong codes for your second step",
                "Somebody who is signed in as you typed five wrong codes. If that was not you, \
                 sign out all your devices in your profile, then sign in again.",
            )
            .await?;
        }
        return Err(AuthError::WrongCode);
    }
    if then == Then::TurnOff {
        forget(&mut tx, by.user).await?;
    } else {
        sqlx::query!(
            "UPDATE second_steps SET confirmed_at = COALESCE(confirmed_at, now()), wrong = 0, \
             used_step = GREATEST(used_step, $2), spare = array_remove(spare, $3) \
             WHERE user_id = $1",
            whose,
            step.and_then(|step| i64::try_from(step).ok())
                .unwrap_or(found.used_step),
            hash
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query!(
            "UPDATE sessions SET second_step_at = now() WHERE id = $1",
            by.session
        )
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok((!found.on, spare))
}

/// Takes `user`'s second step away, and what their sign-ins passed with it.
pub(crate) async fn forget(tx: &mut db::Tx, user: UserId) -> Result<(), db::DbError> {
    sqlx::query!(
        "DELETE FROM second_steps WHERE user_id = $1",
        user.as_uuid()
    )
    .execute(&mut **tx)
    .await?;
    sqlx::query!(
        "UPDATE sessions SET second_step_at = NULL WHERE user_id = $1",
        user.as_uuid()
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// New spare codes, shown once: the server keeps only their hashes.
async fn new_spares(pool: &PgPool, by: By) -> Result<SecondStepCodes, AuthError> {
    let mut spare = Vec::with_capacity(SPARE_CODES);
    for _ in 0..SPARE_CODES {
        // 80 bits: too many to try, and so no slow hash.
        let mut bytes = [0; 10];
        getrandom::fill(&mut bytes).map_err(|_| AuthError::Random)?;
        spare.push(base32(&bytes));
    }
    let hashes: Vec<_> = spare.iter().map(|code| auth::hash_token(code)).collect();
    sqlx::query!(
        "UPDATE second_steps SET spare = $2 WHERE user_id = $1",
        by.user.as_uuid(),
        &hashes
    )
    .execute(pool)
    .await?;
    let shown = |code: String| {
        let parts: Vec<_> = (0..code.len())
            .step_by(4)
            .map(|at| &code[at..at + 4])
            .collect();
        Secret::new(parts.join("-"))
    };
    Ok(SecondStepCodes {
        spare: spare.into_iter().map(shown).collect(),
    })
}

#[cfg(test)]
mod tests;
