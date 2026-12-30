//! Per-client token buckets for the endpoints that cost the most to abuse: sign-in (it calls
//! the identity provider) and socket upgrades (each one holds memory and a database check).
use std::{
    collections::HashMap,
    hash::Hash,
    net::{IpAddr, Ipv6Addr, SocketAddr},
    sync::{Arc, LazyLock, Mutex, PoisonError, Weak},
    time::{Duration, Instant},
};

use axum::http::HeaderMap;
use domain::{PERSON_HOUR_BYTES, UserId};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, SemaphorePermit};

/// How long someone waits for a turn.
const TURN_WAIT: Duration = Duration::from_secs(10);

/// Searches for words in messages and files.
pub(crate) static SEARCHES: LazyLock<Turns> = LazyLock::new(|| Turns::new(6, 2));
/// Reports about a project.
pub(crate) static REPORTS: LazyLock<Turns> = LazyLock::new(|| Turns::new(4, 1));
/// Copies of files somebody waits for.
pub(crate) static PREVIEWS: LazyLock<Turns> = LazyLock::new(|| Turns::new(16, 1));
/// Imports of tasks.
pub(crate) static IMPORTS: LazyLock<Turns> = LazyLock::new(|| Turns::new(2, 1));

/// What each person's changes put into the log lately: every change of a task stores the whole of it.
pub(crate) static LOGGED: LazyLock<Budget> = LazyLock::new(|| Budget::new(256 * 1024 * 1024));
/// What each person uploaded lately, in all workspaces and with what was erased since.
pub(crate) static UPLOADED: LazyLock<Budget> = LazyLock::new(|| Budget::new(PERSON_HOUR_BYTES));

/// Bytes each person may spend in an hour, given back evenly.
pub(crate) struct Budget {
    most: i64,
    spent: Mutex<HashMap<UserId, (i64, Instant)>>,
}

impl Budget {
    fn new(most: i64) -> Self {
        Self {
            most,
            spent: Mutex::default(),
        }
    }

    pub(crate) fn has(&self, user: UserId, bytes: i64) -> bool {
        self.has_at(user, bytes, Instant::now())
    }

    pub(crate) fn spend(&self, user: UserId, bytes: i64) {
        self.spend_at(user, bytes, Instant::now());
    }

    fn has_at(&self, user: UserId, bytes: i64, now: Instant) -> bool {
        let spent = self.spent.lock().unwrap_or_else(PoisonError::into_inner);
        let left = spent.get(&user).map_or(0, |then| self.left(*then, now));
        left.saturating_add(bytes) <= self.most
    }

    fn spend_at(&self, user: UserId, bytes: i64, now: Instant) {
        let mut spent = self.spent.lock().unwrap_or_else(PoisonError::into_inner);
        spent.retain(|_, then| self.left(*then, now) > 0);
        let then = spent.entry(user).or_insert((0, now));
        *then = (self.left(*then, now).saturating_add(bytes), now);
    }

    /// What is still held against someone who had spent `bytes` at `at`.
    fn left(&self, (bytes, at): (i64, Instant), now: Instant) -> i64 {
        let past = now.saturating_duration_since(at).as_millis();
        let past = i64::try_from(past).unwrap_or(i64::MAX);
        bytes.saturating_sub(past.saturating_mul(self.most / 3_600_000))
    }
}

/// So many turns at something for each person, or whatever else `K` names. Whoever wants more waits.
pub(crate) struct Shares<K = UserId> {
    each: usize,
    people: Mutex<HashMap<K, Weak<Semaphore>>>,
}

impl<K: Eq + Hash> Shares<K> {
    pub(crate) fn new(each: usize) -> Self {
        Self {
            each,
            people: Mutex::default(),
        }
    }

    pub(crate) fn of(&self, user: K) -> Arc<Semaphore> {
        let mut people = self.people.lock().unwrap_or_else(PoisonError::into_inner);
        people.retain(|_, turns| turns.strong_count() > 0);
        if let Some(turns) = people.get(&user).and_then(Weak::upgrade) {
            return turns;
        }
        let turns = Arc::new(Semaphore::new(self.each));
        people.insert(user, Arc::downgrade(&turns));
        turns
    }
}

/// Turns at something that costs the server much: so many at once, and so few of them for one
/// person that nobody takes them all.
pub(crate) struct Turns {
    all: Semaphore,
    shares: Shares,
}

pub(crate) struct Turn<'a> {
    _mine: OwnedSemaphorePermit,
    _one: SemaphorePermit<'a>,
}

impl Turns {
    fn new(all: usize, each: usize) -> Self {
        Self {
            all: Semaphore::new(all),
            shares: Shares::new(each),
        }
    }

    /// A turn for `user`; `None` when there is none in time.
    pub(crate) async fn take(&self, user: UserId) -> Option<Turn<'_>> {
        let turn = async {
            Some(Turn {
                _mine: self.shares.of(user).acquire_owned().await.ok()?,
                _one: self.all.acquire().await.ok()?,
            })
        };
        tokio::time::timeout(TURN_WAIT, turn).await.ok().flatten()
    }
}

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
    if peer.ip().to_canonical().is_loopback() && !came_by_proxy(headers) {
        return None;
    }
    Some(match client_ip(peer, headers) {
        IpAddr::V6(ip) => IpAddr::V6(Ipv6Addr::from_bits(ip.to_bits() & !u128::from(u64::MAX))),
        client @ IpAddr::V4(_) => client,
    })
}

/// Whether a request from this machine was passed on for someone else: the proxy says so, or the
/// address that was asked for is not this machine's.
fn came_by_proxy(headers: &HeaderMap) -> bool {
    let told = ["x-forwarded-for", "x-real-ip", "forwarded", "via"];
    if told.into_iter().any(|name| headers.contains_key(name)) {
        return true;
    }
    let host = headers.get("host").and_then(|host| host.to_str().ok());
    host.is_some_and(|host| {
        let name = host.rsplit_once(':').map_or(host, |(name, _)| name);
        let ip = name.trim_matches(['[', ']']).parse::<IpAddr>();
        name != "localhost" && !ip.is_ok_and(|ip| ip.is_loopback())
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
        // Some proxies add a line of their own after the one the client made up.
        .get_all("x-forwarded-for")
        .iter()
        .next_back()
        .filter(|_| near)
        .and_then(|hops| hops.to_str().ok()?.rsplit(',').next()?.trim().parse().ok())
        .map_or(peer, |ip: IpAddr| ip.to_canonical())
}

#[cfg(test)]
mod tests;
