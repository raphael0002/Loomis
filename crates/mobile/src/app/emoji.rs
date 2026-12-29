//! The workspace's own emoji: found by name, added and removed.
use client::{AuthError, Model};
use domain::{DomainError, WORKSPACE_EMOJI_MAX, can_add_emoji, emoji_name};

use super::{DONE, Desk, SIGN_IN};
use crate::message::{Emoji, Extra, OwnEmoji};

const REFUSED: &str = "You may not change this any more.";

/// Those that everyone here can use, by name.
pub(super) fn own_emoji(model: &Model) -> Vec<OwnEmoji> {
    let own = model.workspace().into_iter().flat_map(|row| &row.emoji);
    let mut own: Vec<_> = own
        .map(|emoji| OwnEmoji {
            name: emoji.name.clone(),
            picture: emoji.picture,
            by: model.member(emoji.by).map(|by| by.name.clone()),
        })
        .collect();
    own.sort_by(|a, b| a.name.cmp(&b.name));
    own
}

pub(super) fn adds_emoji(model: &Model) -> bool {
    model.actor(None).is_some_and(|me| can_add_emoji(&me))
}

/// The workspace's own emoji with `query` in their name.
pub(super) fn found_emoji(model: &Model, query: &str) -> Vec<Emoji> {
    let query = written(query);
    let own = own_emoji(model).into_iter();
    own.filter(|emoji| !query.is_empty() && emoji.name.contains(&query))
        .map(|emoji| Emoji {
            glyph: format!(":{}:", emoji.name),
            name: emoji.name.replace('_', " "),
            code: emoji.name,
        })
        .collect()
}

/// What someone typed, as a name is written.
fn written(typed: &str) -> String {
    let typed = typed.trim().trim_matches(':').to_lowercase();
    typed.replace([' ', '-'], "_")
}

/// The name of a new emoji, or why it cannot have that one.
fn new_name(own: &[OwnEmoji], typed: &str) -> Result<String, String> {
    let name = written(typed);
    let plain = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    match emoji_name(&name) {
        Ok(_) if own.iter().any(|emoji| emoji.name == name) => Err(TAKEN.into()),
        Ok(_) if own.len() >= WORKSPACE_EMOJI_MAX => Err(format!(
            "A workspace can have {WORKSPACE_EMOJI_MAX} emoji of its own. Remove one first."
        )),
        Ok(_) => Ok(name),
        // Every emoji list knows this one.
        Err(DomainError::EmojiName) if name.bytes().all(plain) => Err(TAKEN.into()),
        Err(_) => Err("Use 2 to 32 letters, digits or underscores.".into()),
    }
}

const TAKEN: &str = "There is an emoji with that name. Choose another one.";

impl Desk {
    /// Adds or removes one of the workspace's own. The change comes back to every screen through sync.
    pub(super) fn change_emoji(&self, id: i64, mut call: Extra) -> Result<(), String> {
        let engine = &self.live.as_ref().ok_or(SIGN_IN)?.engine;
        {
            let model = engine.model();
            if !adds_emoji(&model) {
                return Err(REFUSED.into());
            }
            if let Extra::AddEmoji { name, .. } = &mut call {
                *name = new_name(&own_emoji(&model), name)?;
            }
        }
        let asked = engine.ask(async move |auth, token, workspace| match call {
            Extra::AddEmoji { name, path } => {
                let bytes = tokio::fs::read(path).await?;
                auth.set_emoji(&token, workspace, &name, bytes).await
            }
            Extra::RemoveEmoji { name } => auth.remove_emoji(&token, workspace, &name).await,
            _ => Ok(()),
        });
        self.await_answer(id, asked, |got| {
            let error = match got {
                Ok(()) => return Ok(DONE),
                Err(AuthError::Server(401)) => "Your session is being renewed. Try again.",
                Err(AuthError::Server(403)) => REFUSED,
                Err(AuthError::Server(404 | 405)) => {
                    "This server does not keep pictures yet. It has to be updated first."
                }
                Err(AuthError::Server(400 | 409 | 413 | 415 | 422) | AuthError::Io(_)) => {
                    "That picture cannot be used. Choose another one."
                }
                Err(_) => "You\u{2019}re offline. Nothing was changed.",
            };
            Err(error.into())
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests;
