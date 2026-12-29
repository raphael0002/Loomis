//! The clock the offline model and every view read.

use std::time::{SystemTime, UNIX_EPOCH};

/// Milliseconds since 1970, the unit the server stamps rows with.
pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        })
}

/// Every IANA time zone this build knows, sorted.
pub fn time_zones() -> Vec<String> {
    let mut zones: Vec<String> = jiff::tz::db()
        .available()
        .map(|name| name.as_str().to_owned())
        .collect();
    zones.sort_unstable();
    zones.dedup();
    zones
}
