//! The phone apps' way into Loomis: the desktop's own sync, cache and rules behind a small set of
//! JSON messages (ADR 0010).
#[cfg(target_os = "android")]
mod android;
mod app;
mod mentions;
mod message;
mod parcels;
mod rich;
mod screens;
mod smile;
mod vault;
mod writes;

pub use app::{App, GoogleSheet, Host, NoAnswer};
pub use message::*;
