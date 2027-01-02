use std::{
    net::{IpAddr, Ipv4Addr, SocketAddr},
    time::{Duration, Instant},
};

use axum::http::HeaderMap;

use super::*;

fn ip(text: &str) -> IpAddr {
    text.parse().unwrap()
}

#[test]
fn a_burst_then_the_refill_rate() {
    let limiter = Limiter::new(3, 2);
    let (key, start) = (ip("203.0.113.7"), Instant::now());
    for _ in 0..3 {
        assert!(limiter.check(key, start).is_ok());
    }
    let wait = limiter.check(key, start).unwrap_err();
    assert_eq!(wait, Duration::from_millis(500), "one token every 500 ms");
    assert!(
        limiter
            .check(key, start + Duration::from_millis(499))
            .is_err()
    );
    assert!(
        limiter
            .check(key, start + Duration::from_millis(500))
            .is_ok()
    );
    assert!(
        limiter.check(ip("203.0.113.8"), start).is_ok(),
        "another client has its own bucket"
    );
    let later = start + Duration::from_secs(60);
    for _ in 0..3 {
        assert!(limiter.check(key, later).is_ok(), "refills up to the burst");
    }
    assert!(limiter.check(key, later).is_err(), "and no further");
}

#[test]
fn sweeping_forgets_clients_whose_bucket_is_full_again() {
    let limiter = Limiter::new(4, 2);
    let start = Instant::now();
    limiter.check(ip("203.0.113.7"), start).unwrap();
    for _ in 0..4 {
        limiter.check(ip("203.0.113.8"), start).unwrap();
    }
    limiter.sweep(start + Duration::from_millis(600));
    assert_eq!(limiter.clients(), 1, "the drained one is still refilling");
    limiter.sweep(start + Duration::from_secs(2));
    assert_eq!(limiter.clients(), 0);
}

fn forwarded(value: &str) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert("x-forwarded-for", value.parse().unwrap());
    headers
}

#[test]
fn the_key_is_the_real_client() {
    let local = SocketAddr::from((Ipv4Addr::LOCALHOST, 50_000));
    let remote: SocketAddr = "198.51.100.9:50000".parse().unwrap();
    assert_eq!(client_key(local, &HeaderMap::new()), None, "this machine");
    assert_eq!(
        client_key(local, &forwarded("203.0.113.7")),
        Some(ip("203.0.113.7")),
        "Caddy on this machine names the client"
    );
    assert_eq!(
        client_key(local, &forwarded("10.0.0.1, 203.0.113.7")),
        Some(ip("203.0.113.7")),
        "only the hop Caddy appended counts"
    );
    assert_eq!(
        client_key(local, &forwarded("not an address")),
        Some(ip("127.0.0.1")),
        "a broken header is limited, not exempt"
    );
    assert_eq!(
        client_key(remote, &forwarded("203.0.113.7")),
        Some(ip("198.51.100.9")),
        "a remote peer cannot pick its own key"
    );
    let proxy: SocketAddr = "172.18.0.4:50000".parse().unwrap();
    assert_eq!(
        client_key(proxy, &forwarded("203.0.113.7")),
        Some(ip("203.0.113.7")),
        "a proxy in the next container names the client"
    );
    assert_eq!(
        client_key(proxy, &HeaderMap::new()),
        Some(ip("172.18.0.4")),
        "a neighbour is counted, only this machine is not"
    );
    let mapped: SocketAddr = "[::ffff:127.0.0.1]:50000".parse().unwrap();
    assert_eq!(client_key(mapped, &HeaderMap::new()), None);
    let a: SocketAddr = "[2001:db8:1:2:aaaa::1]:1".parse().unwrap();
    let b: SocketAddr = "[2001:db8:1:2:bbbb::2]:1".parse().unwrap();
    let c: SocketAddr = "[2001:db8:1:3::1]:1".parse().unwrap();
    let none = HeaderMap::new();
    assert_eq!(
        client_key(a, &none),
        client_key(b, &none),
        "one /64 is one client"
    );
    assert_ne!(client_key(a, &none), client_key(c, &none));
}

async fn waits(turns: &Turns, user: UserId) -> bool {
    tokio::time::timeout(Duration::from_millis(50), turns.take(user))
        .await
        .is_err()
}

#[tokio::test]
async fn nobody_takes_every_turn() {
    let one = || UserId::from_uuid(uuid::Uuid::now_v7());
    let (ada, bob, cyd) = (one(), one(), one());
    let turns = Turns::new(3, 2);
    let first = turns.take(ada).await.unwrap();
    let _second = turns.take(ada).await.unwrap();
    assert!(waits(&turns, ada).await, "a third for one person");
    let bobs = turns.take(bob).await.unwrap();
    assert!(waits(&turns, cyd).await, "a fourth in all");
    drop(bobs);
    let _cyds = turns.take(cyd).await.unwrap();
    drop(first);
    assert!(turns.take(ada).await.is_some());
    drop((turns.take(bob).await, turns.shares.of(bob)));
    assert!(turns.shares.people.lock().unwrap().len() <= 3);
}

#[test]
fn a_proxy_that_names_nobody_is_not_this_machine() {
    let local = SocketAddr::from((Ipv4Addr::LOCALHOST, 50_000));
    let with = |name: &'static str, value: &'static str| {
        let mut headers = HeaderMap::new();
        headers.insert(name, value.parse().unwrap());
        headers
    };
    for (name, value) in [
        ("x-real-ip", "203.0.113.7"),
        ("forwarded", "for=203.0.113.7"),
        ("via", "1.1 proxy"),
        ("host", "loomis.example.com"),
    ] {
        assert!(client_key(local, &with(name, value)).is_some(), "{name}");
    }
    for host in [
        "localhost:8080",
        "127.0.0.1:8080",
        "[::1]:8080",
        "localhost",
    ] {
        assert_eq!(client_key(local, &with("host", host)), None, "{host}");
    }
}

#[test]
fn a_line_the_client_made_up_does_not_count() {
    let proxy: SocketAddr = "172.18.0.4:50000".parse().unwrap();
    let mut headers = forwarded("198.51.100.1");
    headers.append("x-forwarded-for", "203.0.113.7".parse().unwrap());
    assert_eq!(client_key(proxy, &headers), Some(ip("203.0.113.7")));
}

#[test]
fn what_is_spent_comes_back_with_time() {
    let user = UserId::from_uuid(uuid::Uuid::now_v7());
    let hour = 3_600_000;
    let budget = Budget::new(hour);
    let start = Instant::now();
    assert!(budget.has_at(user, hour, start));
    budget.spend_at(user, hour, start);
    assert!(!budget.has_at(user, 1, start));
    let half = start + Duration::from_mins(30);
    assert!(budget.has_at(user, hour / 2, half) && !budget.has_at(user, hour / 2 + 1, half));
    let other = UserId::from_uuid(uuid::Uuid::now_v7());
    assert!(budget.has_at(other, hour, start), "each has their own");
}
