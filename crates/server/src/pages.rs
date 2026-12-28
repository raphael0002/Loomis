//! The pages the server itself shows in a browser, for the links it mails or hands out: each stands
//! alone, in Loomis's colours, light or dark, and loads nothing from anywhere.
use axum::{
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};

use crate::{invite::Linked, mail::escape};

/// Where the app is downloaded.
const DOWNLOADS: &str = "https://github.com/raphael0002/Loomis/releases/latest";

const STYLE: &str = "\
:root{color-scheme:light dark;--page:#F4F4F5;--glow:#E4E0FF;--card:#FFF;--edge:#E4E4E7;--ink:#0A0A0B;\
--soft:#52525B;--well:#FAFAFA;--accent:#5B4BE0;--on:#FFF;--shade:0 1px 2px #0000000A,0 24px 48px -24px #1B133F2E}\
@media(prefers-color-scheme:dark){\
:root{--page:#0A0A0B;--glow:#1D1740;--card:#141416;--edge:#27272A;--ink:#F4F4F5;--soft:#A1A1AA;\
--well:#1C1C1F;--accent:#A89BFF;--on:#120E2B;--shade:0 24px 48px -24px #000}}\
*{box-sizing:border-box}\
body{margin:0;min-height:100vh;display:flex;align-items:center;justify-content:center;padding:24px 16px;\
background:radial-gradient(720px 420px at 50% -60px,var(--glow),transparent),var(--page);color:var(--soft);\
font:15px/23px 'Segoe UI',-apple-system,BlinkMacSystemFont,Roboto,Helvetica,Arial,sans-serif}\
main{width:100%;max-width:440px;padding:32px;background:var(--card);border:1px solid var(--edge);\
border-radius:18px;box-shadow:var(--shade);animation:in .26s cubic-bezier(.2,.8,.2,1)}\
@keyframes in{from{opacity:0;transform:translateY(8px)}}\
@media(prefers-reduced-motion:reduce){*{animation:none!important;transition:none!important}}\
.brand{display:flex;align-items:center;gap:8px;color:var(--ink);font-weight:600}\
.brand svg{width:26px;height:26px;border-radius:7px;color:#FFF;background:linear-gradient(135deg,#8B7BFF,#4632D9)}\
h1{margin:24px 0 8px;color:var(--ink);font-size:24px;line-height:32px;font-weight:600;overflow-wrap:anywhere}\
p{margin:0}strong{color:var(--ink);font-weight:600}\
.press{display:block;width:100%;margin-top:24px;padding:12px 18px;font:inherit;font-weight:600;text-align:center;\
color:var(--on);background:var(--accent);border:0;border-radius:10px;text-decoration:none;cursor:pointer;\
transition:transform .12s,filter .12s}\
.press:hover{filter:brightness(1.08)}.press:active{transform:scale(.985)}\
a:focus-visible,button:focus-visible,input:focus-visible{outline:2px solid var(--accent);outline-offset:2px}\
.last{margin-top:16px;font-size:13px;line-height:20px;text-align:center}\
a{color:var(--accent)}\
dl{margin:20px 0 0;padding:4px 16px;background:var(--well);border:1px solid var(--edge);border-radius:12px}\
dl div{display:flex;justify-content:space-between;gap:16px;padding:10px 0;border-top:1px solid var(--edge)}\
dl div:first-child{border-top:0}\
dt{flex:none}dd{margin:0;color:var(--ink);font-weight:500;text-align:right;overflow-wrap:anywhere}\
ol{margin:20px 0 0;padding:0;list-style:none;counter-reset:step}\
li{position:relative;padding:0 0 16px 40px;counter-increment:step}\
li::before{content:counter(step);position:absolute;left:0;top:-1px;width:26px;height:26px;border-radius:50%;\
background:var(--well);border:1px solid var(--edge);color:var(--ink);font-size:13px;line-height:24px;\
font-weight:600;text-align:center}\
li:last-child{padding-bottom:0}\
code{padding:2px 6px;background:var(--well);border:1px solid var(--edge);border-radius:6px;color:var(--ink);\
font:13px/20px ui-monospace,Consolas,monospace;user-select:all;overflow-wrap:anywhere}\
label{color:var(--ink);font-weight:500}\
.field{display:block;width:100%;margin-top:8px;padding:11px 12px;font:inherit;color:var(--ink);\
background:var(--well);border:1px solid var(--edge);border-radius:10px}\
.choice{display:flex;align-items:center;justify-content:space-between;padding:12px 0;\
border-top:1px solid var(--edge);cursor:pointer}\
.choice input{appearance:none;flex:none;position:relative;width:40px;height:24px;margin:0;border-radius:12px;\
background:var(--soft);cursor:pointer;transition:background .16s}\
.choice input::after{content:'';position:absolute;left:3px;top:3px;width:18px;height:18px;border-radius:50%;\
background:var(--card);transition:transform .16s}\
.choice input:checked{background:var(--accent)}.choice input:checked::after{transform:translateX(16px)}\
.done{display:block;width:52px;height:52px;margin-top:24px;color:var(--accent)}\
.done circle,.done path{fill:none;stroke:currentColor;stroke-width:3;stroke-linecap:round;stroke-linejoin:round}\
.done circle{opacity:.25}\
.done path{stroke-dasharray:36;animation:tick .32s .1s cubic-bezier(.2,.8,.2,1) backwards}\
@keyframes tick{from{stroke-dashoffset:36}}\
.done+h1{margin-top:16px}";

const MARK: &str = r#"<svg viewBox="-45 -45 346 346" aria-hidden="true"><path fill="currentColor" d="M45 51A27 27 0 0 1 99 51L99 109A48 48 0 0 0 147 157L147 211A102 102 0 0 1 45 109ZM211 205A27 27 0 0 1 157 205L157 147A48 48 0 0 0 109 99L109 45A102 102 0 0 1 211 147Z"/></svg>"#;
const DONE: &str = r#"<svg class="done" viewBox="0 0 52 52" aria-hidden="true"><circle cx="26" cy="26" r="24"/><path d="M16 27l7 7 14-15"/></svg>"#;

/// A page of the server; `body` is already escaped HTML.
pub(crate) fn page(status: StatusCode, title: &str, body: &str) -> Response {
    show(status, "", title, body)
}

/// A page that says something was done.
pub(crate) fn done(title: &str, body: &str) -> Response {
    show(StatusCode::OK, DONE, title, body)
}

fn show(status: StatusCode, sign: &str, title: &str, body: &str) -> Response {
    let title = escape(title);
    let html = format!(
        r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>{title}</title><style>{STYLE}</style></head>
<body><main><div class="brand">{MARK}Loomis</div>{sign}<h1>{title}</h1><div>{body}</div></main></body></html>"#
    );
    let headers = [
        (header::CONTENT_TYPE, "text/html; charset=utf-8"),
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; style-src 'unsafe-inline'; form-action 'self'; \
             base-uri 'none'; frame-ancestors 'none'",
        ),
        // The address holds the link's secret.
        (header::REFERRER_POLICY, "no-referrer"),
        (header::CACHE_CONTROL, "no-store"),
    ];
    (status, headers, html).into_response()
}

/// An invitation: one button for somebody who `joins` right here, and for anyone else the way in
/// through the app on the device they opened it on.
pub(crate) fn invite(linked: &Linked, joins: bool, headers: &HeaderMap) -> Response {
    let (workspace, email) = (escape(&linked.name), escape(&linked.email));
    let from = linked.inviter.as_deref().map_or_else(
        || format!("You asked to join <strong>{workspace}</strong>."),
        |inviter| {
            let inviter = escape(inviter);
            format!("<strong>{inviter}</strong> invited you to work together on Loomis.")
        },
    );
    let days = match linked.days {
        ..=1 => "Until tomorrow".to_owned(),
        days => format!("{days} more days"),
    };
    let facts = format!(
        "<p>{from}</p><dl><div><dt>Your address</dt><dd>{email}</dd></div>\
         <div><dt>Role</dt><dd>{role}</dd></div><div><dt>Valid</dt><dd>{days}</dd></div></dl>",
        role = escape(&linked.role),
    );
    let way = if joins {
        format!(
            r#"<form method="post"><button class="press">Join {workspace}</button></form><p class="last">Not expecting this? Close the page and nothing happens.</p>"#
        )
    } else {
        steps(&email, headers)
    };
    page(
        StatusCode::OK,
        &format!("Join {}", linked.name),
        &format!("{facts}{way}"),
    )
}

/// How somebody without an account comes in: the app, and a sign-in with the invited address.
fn steps(email: &str, headers: &HeaderMap) -> String {
    let device = headers
        .get(header::USER_AGENT)
        .and_then(|agent| agent.to_str().ok())
        .map_or("", |agent| {
            // Android names Linux too, and an iPhone Mac.
            let on = |name| agent.contains(name);
            if on("Android") {
                " for Android"
            } else if on("Windows") {
                " for Windows"
            } else if on("Macintosh") {
                " for Mac"
            } else {
                ""
            }
        });
    let server = crate::mail::public_url().map_or_else(String::new, |url| {
        let url = escape(url.trim_end_matches('/'));
        format!("<br>If it asks for a server: <code>{url}</code>")
    });
    format!(
        r#"<ol><li><a href="{DOWNLOADS}">Get Loomis{device}</a>, if you don’t have it yet.</li><li>Open it and sign in as <strong>{email}</strong>. You are in at once.{server}</li></ol><a class="press" href="loomis://open">Open Loomis</a>"#
    )
}
