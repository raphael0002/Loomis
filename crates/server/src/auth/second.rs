//! A second account to sign in with. Google, Microsoft and GitHub let people keep an address whose
//! mailbox is no longer theirs, so an account that is new to somebody who has one already waits
//! until they open the link mailed to that address. Waiting ones are held in memory only.
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use domain::UserId;
use protocol::Provider;
use sqlx::PgPool;

use super::{AuthError, Identity, hash_token, new_token, note_everywhere, workspaces_of};
use crate::{
    audit::{By, Kind},
    db,
    mail::{self, Letter},
};

const VALID: Duration = Duration::from_mins(30);
/// How long until somebody gets another such mail.
const REST: Duration = Duration::from_mins(2);

struct Waiting {
    /// SHA-256 of what the link holds.
    link: Vec<u8>,
    provider: Provider,
    subject: String,
    since: Instant,
}

static WAITING: LazyLock<Mutex<HashMap<UserId, Waiting>>> = LazyLock::new(Mutex::default);

fn waiting() -> MutexGuard<'static, HashMap<UserId, Waiting>> {
    let mut waiting = WAITING.lock().unwrap_or_else(PoisonError::into_inner);
    waiting.retain(|_, one| one.since.elapsed() < VALID);
    waiting
}

/// Mails `user`, who signs in another way so far, a link that lets `identity` in too.
pub(super) async fn ask(
    pool: &PgPool,
    user: UserId,
    provider: Provider,
    identity: &Identity,
) -> Result<(), AuthError> {
    let Some(&workspace) = workspaces_of(pool, user).await?.first() else {
        return Err(AuthError::NotInvited);
    };
    let token = new_token()?;
    {
        let mut waiting = waiting();
        if let Some(before) = waiting.get(&user)
            && before.since.elapsed() < REST
        {
            let same = before.provider == provider && before.subject == identity.subject;
            return if same {
                Ok(())
            } else {
                Err(AuthError::NotInvited)
            };
        }
        let one = Waiting {
            link: hash_token(&token),
            provider,
            subject: identity.subject.clone(),
            since: Instant::now(),
        };
        waiting.insert(user, one);
    }
    let method = provider.name();
    let account = identity.name.as_deref().unwrap_or("no name");
    let link = mail::account_link(&token);
    let letter = mail::letter(&Letter {
        subject: format!("Confirm your {method} sign-in to Loomis"),
        heading: format!("Sign in with {method} too?"),
        intro: format!(
            "Somebody signed in to Loomis with the {method} account \u{201c}{account}\u{201d}, \
             which has your address. If that was you, confirm it and sign in again."
        ),
        cards: Vec::new(),
        after: "Was it not you? Then do nothing: that account does not get in. The link works for \
                30 minutes."
            .to_owned(),
        button: Some(("Confirm", &link)),
        reason: "You get this because you have an account on Loomis.".to_owned(),
        off: None,
    });
    let mut tx = db::begin_write(pool, workspace).await?;
    mail::queue(&mut tx, workspace, &identity.email, letter, None).await?;
    tx.commit().await?;
    Ok(())
}

/// The method a link would add, while it works.
pub(crate) fn asked(token: &str) -> Option<Provider> {
    let link = hash_token(token);
    let waiting = waiting();
    let mut all = waiting.values();
    all.find(|one| one.link == link).map(|one| one.provider)
}

/// Lets the account of a link in from now on. `None` when the link does not work, or somebody has
/// that account, or this person another one at the same provider.
pub(crate) async fn confirm(pool: &PgPool, token: &str) -> Result<Option<Provider>, AuthError> {
    let link = hash_token(token);
    let found = {
        let mut waiting = waiting();
        let user = waiting.iter().find(|(_, one)| one.link == link);
        let user = user.map(|(user, _)| *user);
        user.and_then(|user| Some((user, waiting.remove(&user)?)))
    };
    let Some((user, one)) = found else {
        return Ok(None);
    };
    let added = sqlx::query!(
        "INSERT INTO identities (provider, subject, user_id) VALUES ($1, $2, $3) \
         ON CONFLICT DO NOTHING",
        db::provider_sql(one.provider),
        one.subject,
        user.as_uuid()
    )
    .execute(pool)
    .await?;
    if added.rows_affected() == 0 {
        return Ok(None);
    }
    let what = format!("Added a {} account to sign in with", one.provider.name());
    let by = By {
        user,
        session: None,
    };
    note_everywhere(pool, by, Kind::Security, &what).await?;
    Ok(Some(one.provider))
}
