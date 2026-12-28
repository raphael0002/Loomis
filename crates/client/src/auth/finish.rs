//! The last page of a sign-in in the browser, served by the app itself: it stands alone, in
//! Loomis's colours, and takes the one-time code out of the address and the history.
use base64::{Engine, engine::general_purpose::STANDARD};
use protocol::Me;
use sha2::{Digest, Sha256};

use super::AuthError;

/// How a sign-in ended, as far as its page knows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Ending {
    SignedIn {
        name: String,
        email: String,
    },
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
            Ok(me) if !me.workspaces.is_empty() => Self::SignedIn {
                name: me.name.clone(),
                email: me.email.clone(),
            },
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
:root{color-scheme:light dark;--page:#F4F4F5;--glow:#E4E0FF;--card:#FFF;--edge:#E4E4E7;--ink:#0A0A0B;\
--soft:#52525B;--accent:#5B4BE0;--on:#FFF;--shade:0 1px 2px #0000000A,0 24px 48px -24px #1B133F2E}\
@media(prefers-color-scheme:dark){\
:root{--page:#0A0A0B;--glow:#1D1740;--card:#141416;--edge:#27272A;--ink:#F4F4F5;--soft:#A1A1AA;\
--accent:#A89BFF;--on:#120E2B;--shade:0 24px 48px -24px #000}}\
*{box-sizing:border-box}\
body{margin:0;min-height:100vh;display:flex;align-items:center;justify-content:center;padding:24px 16px;\
background:radial-gradient(720px 420px at 50% -60px,var(--glow),transparent),var(--page);color:var(--soft);\
text-align:center;font:15px/23px 'Segoe UI',-apple-system,BlinkMacSystemFont,Roboto,Helvetica,Arial,sans-serif}\
main{width:100%;max-width:400px;min-height:340px;padding:40px 32px 32px;background:var(--card);\
border:1px solid var(--edge);border-radius:18px;box-shadow:var(--shade)}\
.sign{position:relative;width:72px;height:72px;margin:0 auto}\
.mark{display:block;position:absolute;inset:10px;border-radius:14px;color:#FFF;\
background:linear-gradient(135deg,#8B7BFF,#4632D9)}\
.ring{position:absolute;inset:-4px;fill:none;stroke:var(--accent);stroke-width:3;stroke-linecap:round;\
animation:turn .9s linear infinite}\
.badge{position:absolute;right:0;bottom:0;width:28px;height:28px;border-radius:50%;background:var(--accent);\
border:3px solid var(--card);fill:none;stroke:var(--on);stroke-width:3;stroke-linecap:round;\
stroke-linejoin:round;animation:pop .28s cubic-bezier(.2,.8,.2,1) backwards}\
.badge path{stroke-dasharray:24;animation:tick .24s .14s ease-out backwards}\
.no{background:var(--soft);stroke:var(--card)}\
h1{margin:24px 0 8px;color:var(--ink);font-size:24px;line-height:32px;font-weight:600;overflow-wrap:anywhere}\
p{margin:0;overflow-wrap:anywhere}\
a{display:block;margin:24px 0 16px;padding:12px 18px;border-radius:10px;background:var(--accent);\
color:var(--on);font-weight:600;text-decoration:none;transition:transform .12s,filter .12s}\
a:hover{filter:brightness(1.08)}a:active{transform:scale(.985)}\
a:focus-visible{outline:2px solid var(--accent);outline-offset:3px}\
.last{font-size:13px}\
.told{animation:rise .24s cubic-bezier(.2,.8,.2,1)}\
@keyframes turn{to{transform:rotate(1turn)}}\
@keyframes pop{from{opacity:0;transform:scale(.4)}}\
@keyframes tick{from{stroke-dashoffset:24}}\
@keyframes rise{from{opacity:0;transform:translateY(6px)}}\
@media(prefers-reduced-motion:reduce){.badge,.badge path,.told{animation:none}.ring{animation-duration:3s}}";

const MARK: &str = r#"<svg class="mark" viewBox="-45 -45 346 346" aria-hidden="true"><path fill="currentColor" d="M45 51A27 27 0 0 1 99 51L99 109A48 48 0 0 0 147 157L147 211A102 102 0 0 1 45 109ZM211 205A27 27 0 0 1 157 205L157 147A48 48 0 0 0 109 99L109 45A102 102 0 0 1 211 147Z"/></svg>"#;

/// What the page may load: its own style and script, nothing from anywhere.
pub(crate) fn policy() -> String {
    format!(
        "default-src 'none'; style-src 'unsafe-inline'; script-src 'sha256-{}'; \
         base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
        STANDARD.encode(Sha256::digest(CLEAN))
    )
}

/// The page's start, sent before anything is known, so that the browser shows at once that the
/// sign-in goes on; the rest is [`end`].
pub(crate) fn start() -> String {
    format!(
        r#"{}<main class="wait"><div class="sign"><svg class="ring" viewBox="0 0 80 80" aria-hidden="true"><path d="M40 3a37 37 0 0 1 37 37"/></svg>{MARK}</div><h1>Signing you in…</h1><p>This takes a moment.</p></main>"#,
        head()
    )
}

/// The rest of the page [`start`] began: how it ended, in place of the wait.
pub(crate) fn end(ending: &Ending) -> String {
    format!("<style>.wait{{display:none}}</style>{}", told(ending))
}

/// The whole page of a sign-in that ended before it began.
pub(crate) fn page(ending: &Ending) -> String {
    head() + &told(ending)
}

fn head() -> String {
    format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Loomis</title><script>{CLEAN}</script><style>{STYLE}</style></head><body>"#
    )
}

fn told(ending: &Ending) -> String {
    let (title, text) = match ending {
        Ending::SignedIn { name, email } => {
            let title = name.split_whitespace().next().map_or_else(
                || "You’re signed in".to_owned(),
                |first| format!("You’re signed in, {}", escape(first)),
            );
            let text = format!("Loomis is open on this {DEVICE} as {}.", escape(email));
            (title, text)
        }
        Ending::NotInvited => (
            "This account isn’t invited yet".into(),
            "Ask an admin of your workspace, or sign in with the address they invited.".into(),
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
    let badge = match ending {
        Ending::SignedIn { .. } => {
            r#"<svg class="badge" viewBox="0 0 24 24" aria-hidden="true"><path d="M7 12.5l3.5 3.5 6.5-7"/></svg>"#
        }
        Ending::Slow => "",
        Ending::NotInvited | Ending::Cancelled | Ending::Failed => {
            r#"<svg class="badge no" viewBox="0 0 24 24" aria-hidden="true"><path d="M12 7v6M12 17v.01"/></svg>"#
        }
    };
    format!(
        r#"<main class="told"><div class="sign">{MARK}{badge}</div><h1>{title}</h1><p>{text}</p><a href="loomis://open">Open Loomis</a><p class="last">You can close this tab.</p></main></body></html>"#
    )
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
