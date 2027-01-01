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
mod import;
pub mod insights;
mod model;
mod prefs;
pub mod report;
mod seal;
mod session;
mod token_store;
mod update;

pub use auth::{Auth, AuthError, Sheet, random_secret};
pub use cache::{Cache, CacheError};
pub use clock::{now_ms, time_zones};
pub use device::Draft;
pub use engine::{
    Asked, Config, Connection, Engine, EngineError, OUTBOX_MAX, Rejection, Status, Trouble,
};
pub use files::{
    FileError, FilePart, FileSource, Going, Job, NewFile, Seen, SoFar, TEXT_SHOWN_BYTES,
    UploadError, saved_name,
};
pub use github::{Device, GitHub, GitHubError, GitHubPull, GitHubRepo, Poll, local_address};
pub use http::{HOSTED_SERVER, address};
pub use import::{import_outcome, import_problem, import_refusal, read_export_file, rows_left_out};
pub use model::{
    Delivery, History, Hit, Insights, InsightsOf, MONTHS, Makers, Model, Moved, Replied, Shelf,
    Unread, date_text, hook_host, issue_key, points_text, priority_label, shelf_of, shelve,
    type_label,
};
pub use prefs::{CallPrefs, LOUDEST, Pin, PinTarget, Prefs, SoundDevice, TimerCarry};
pub use seal::Seal;
pub use session::{
    Ended, ForgetError, LastSession, Leaving, cache_path, caches_of, forget, keep_fresh, prefs_path,
};
pub use token_store::{StoreError, TokenStore, forget_sign_ins};
pub use update::{
    Installer, Update, UpdateError, Updates, VERSION, Way, asks_now, clear_updates, first_try,
    keep_put_off, put_off, start_update, was_tried,
};
