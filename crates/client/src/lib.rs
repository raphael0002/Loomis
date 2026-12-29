//! Loomis client core: sign-in, local cache, sync engine, undo and local search.

pub mod api;
mod auth;
mod cache;
mod clock;
mod device;
pub mod emoji;
mod engine;
mod files;
pub mod format;
mod github;
mod http;
pub mod insights;
mod model;
mod prefs;
pub mod report;
mod session;
mod token_store;
mod update;

pub use auth::{Auth, AuthError, random_secret};
pub use cache::{Cache, CacheError};
pub use clock::{now_ms, time_zones};
pub use device::Draft;
pub use engine::{
    Asked, Config, Connection, Engine, EngineError, OUTBOX_MAX, Rejection, Status, Trouble,
};
pub use files::{
    FileError, FilePart, FileSource, Going, Job, NewFile, Seen, SoFar, TEXT_SHOWN_BYTES,
    UploadError,
};
pub use github::{Device, GitHub, GitHubError, GitHubPull, GitHubRepo, Poll, local_address};
pub use http::{HOSTED_SERVER, address};
pub use model::{
    Delivery, History, Hit, Insights, InsightsOf, Makers, Model, Moved, Replied, Shelf, Unread,
    hook_host, shelf_of, shelve,
};
pub use prefs::{CallPrefs, LOUDEST, Pin, PinTarget, Prefs, SoundDevice, TimerCarry};
pub use session::{Ended, ForgetError, LastSession, cache_path, forget, keep_fresh, prefs_path};
pub use token_store::{StoreError, TokenStore, forget_sign_ins};
pub use update::{
    Installer, Update, UpdateError, Updates, VERSION, Way, asks_now, clear_updates, keep_put_off,
    put_off, start_update,
};
