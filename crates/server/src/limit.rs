//! Per-client token buckets for the endpoints that cost the most to abuse: sign-in (it calls
//! the identity provider) and socket upgrades (each one holds memory and a database check).
use std::{
    collections::HashMap,
    net::{IpAddr, Ipv6Addr, SocketAddr},
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use axum::http::HeaderMap;

pub(crate) struct Limiter {
    buckets: Mutex<HashMap<IpAddr, Bucket>>,
    burst: f64,
    per_second: f64,
}

struct Bucket {
    tokens: f64,
    at: Instant,
}

impl Limiter {
    pub(crate) fn new(burst: u32, per_second: u32) -> Self {
        Self {
            buckets: Mutex::new(HashMap::new()),
            burst: f64::from(burst),
            per_second: f64::from(per_second),
        }
    }

    /// Takes one token for `key`, or says how long until the next one.
    pub(crate) fn check(&self, key: IpAddr, now: Instant) -> Result<(), Duration> {
        let mut buckets = self.buckets.lock().unwrap_or_else(PoisonError::into_inner);
        let bucket = buckets.entry(key).or_insert(Bucket {
            tokens: self.burst,
            at: now,
        });
        bucket.tokens = self.refilled(bucket, now);
        bucket.at = now;
        if bucket.tokens >= 1.0 {
            bucket.tokens -= 1.0;
            Ok(())
        } else {
            Err(Duration::from_secs_f64(
                (1.0 - bucket.tokens) / self.per_second,
            ))
        }
    }

    /// Forgets clients whose bucket has filled up again; they are indistinguishable from new.
    pub(crate) fn sweep(&self, now: Instant) {
        let mut buckets = self.buckets.lock().unwrap_or_else(PoisonError::into_inner);
        buckets.retain(|_, bucket| self.refilled(bucket, now) < self.burst);
    }

    fn refilled(&self, bucket: &Bucket, now: Instant) -> f64 {
        let elapsed = now.saturating_duration_since(bucket.at).as_secs_f64();
        (bucket.tokens + elapsed * self.per_second).min(self.burst)
    }

    #[cfg(test)]
    fn clients(&self) -> usize {
        self.buckets
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }
}

/// Who to count a request against; `None` for this machine itself. An IPv6 client is its /64: one
/// host can hold a whole /64.
pub(crate) fn client_key(peer: SocketAddr, headers: &HeaderMap) -> Option<IpAddr> {
    if peer.ip().to_canonical().is_loopback() && !headers.contains_key("x-forwarded-for") {
        return None;
    }
    Some(match client_ip(peer, headers) {
        IpAddr::V6(ip) => IpAddr::V6(Ipv6Addr::from_bits(ip.to_bits() & !u128::from(u64::MAX))),
        client @ IpAddr::V4(_) => client,
    })
}

/// The address a request came from. The proxy runs on this machine or in the next container and
/// appends the real client to `X-Forwarded-For`, so only the last hop is trusted, and only from
/// loopback or a private address.
pub(crate) fn client_ip(peer: SocketAddr, headers: &HeaderMap) -> IpAddr {
    let peer = peer.ip().to_canonical();
    let near = match peer {
        IpAddr::V4(ip) => ip.is_loopback() || ip.is_private(),
        IpAddr::V6(ip) => ip.is_loopback() || ip.is_unique_local(),
    };
    headers
        .get("x-forwarded-for")
        .filter(|_| near)
        .and_then(|hops| hops.to_str().ok()?.rsplit(',').next()?.trim().parse().ok())
        .map_or(peer, |ip: IpAddr| ip.to_canonical())
}

#[cfg(test)]
mod tests;
