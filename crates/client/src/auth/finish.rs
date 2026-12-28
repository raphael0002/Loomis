//! The last page of a sign-in in the browser, served by the app itself: it stands alone, in
//! Loomis's colours, and takes the one-time code out of the address and the history.
use base64::{Engine, engine::general_purpose::STANDARD};
use protocol::Me;
use sha2::{Digest, Sha256};

use super::AuthError;

/// How a sign-in ended, as far as its page knows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Ending {
    /// By this name.
    SignedIn(String),
    /// No workspace has this account.
    NotInvited,
    Cancelled,
    Failed,
    /// The server has not answered yet.
    Slow,
}

impl Ending {
    pub(crate) fn of(signed: Result<&Me, &AuthError>) -> Self {
        match signed {
            Ok(me) if !me.workspaces.is_empty() => Self::SignedIn(me.name.clone()),
            Ok(_) | Err(AuthError::Server(403)) => Self::NotInvited,
            Err(_) => Self::Failed,
        }
    }
}

const DEVICE: &str = if cfg!(target_os = "android") {
    "phone"
} else {
    "computer"
};

const CLEAN: &str = r#"history.replaceState(null,"","/")"#;

const STYLE: &str = "\
:root{color-scheme:light dark;--page:#F4F4F5;--card:#FFF;--edge:#E4E4E7;--ink:#0A0A0B;--soft:#52525B}\
@media(prefers-color-scheme:dark){\
:root{--page:#0A0A0B;--card:#141416;--edge:#27272A;--ink:#F4F4F5;--soft:#A1A1AA}}\
body{margin:0;padding:16px;background:var(--page);color:var(--soft);text-align:center;\
font:15px/23px 'Segoe UI',-apple-system,BlinkMacSystemFont,Roboto,Helvetica,Arial,sans-serif}\
main{box-sizing:border-box;max-width:440px;margin:12vh auto 0;padding:40px 32px 32px;\
background:var(--card);border:1px solid var(--edge);border-radius:14px}\
svg{display:block;width:52px;height:52px;margin:0 auto;border-radius:12px;color:#FFF;\
background:linear-gradient(135deg,#8B7BFF,#4632D9)}\
h1{margin:24px 0 8px;color:var(--ink);font-size:22px;line-height:30px;font-weight:600;\
overflow-wrap:anywhere}\
p{margin:0}\
a{display:inline-block;margin:24px 0;padding:10px 18px;border-radius:8px;background:var(--ink);\
color:var(--card);font-weight:600;text-decoration:none}\
a:focus-visible{outline:2px solid var(--ink);outline-offset:3px}\
.last{font-size:13px}";

const MARK: &str = r#"<svg viewBox="-45 -45 346 346" aria-hidden="true"><path fill="currentColor" d="M45 51A27 27 0 0 1 99 51L99 109A48 48 0 0 0 147 157L147 211A102 102 0 0 1 45 109ZM211 205A27 27 0 0 1 157 205L157 147A48 48 0 0 0 109 99L109 45A102 102 0 0 1 211 147Z"/></svg>"#;

/// What the page may load: its own style and script, nothing from anywhere.
pub(crate) fn policy() -> String {
    format!(
        "default-src 'none'; style-src 'unsafe-inline'; script-src 'sha256-{}'; \
         base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
        STANDARD.encode(Sha256::digest(CLEAN))
    )
}

pub(crate) fn page(ending: &Ending) -> String {
    let (title, text) = match ending {
        Ending::SignedIn(name) => {
            let title = name.split_whitespace().next().map_or_else(
                || "You’re signed in".to_owned(),
                |first| format!("You’re signed in, {}", escape(first)),
            );
            (title, format!("Loomis is open on this {DEVICE}."))
        }
        Ending::NotInvited => (
            "This account isn’t invited yet".into(),
            "Ask an admin of your workspace.".into(),
        ),
        Ending::Cancelled => (
            "Sign-in was cancelled".into(),
            "Open Loomis to try again.".into(),
        ),
        Ending::Failed => (
            "Sign-in didn’t work".into(),
            "Open Loomis to try again.".into(),
        ),
        Ending::Slow => ("Almost done".into(), "Finish in Loomis.".into()),
    };
    format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Loomis</title><script>{CLEAN}</script><style>{STYLE}</style></head><body><main>{MARK}<h1>{title}</h1><p>{text}</p><a href="loomis://open">Open Loomis</a><p class="last">You can close this tab.</p></main></body></html>"#
    )
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
