//! The clock the offline model and every view read.

use std::{
    sync::atomic::{AtomicI64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

/// How far the app's clock is from this computer's; only demo mode moves it.
static OFFSET_MS: AtomicI64 = AtomicI64::new(0);

fn computer_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        })
}

/// Milliseconds since 1970, the unit the server stamps rows with.
pub fn now_ms() -> i64 {
    computer_ms().saturating_add(OFFSET_MS.load(Ordering::Relaxed))
}

/// Starts the clock again at `ms`. Demo mode opens on the day its data was written for.
pub fn set_now_ms(ms: i64) {
    OFFSET_MS.store(ms.saturating_sub(computer_ms()), Ordering::Relaxed);
}
