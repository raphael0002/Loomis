//! Which addresses webhooks may post to. A project lead types the address and this server sends
//! the request, so without a limit they could reach what only the server can: itself, its private
//! network, a cloud provider's metadata. The address is checked as it is connected to, so a name
//! cannot point somewhere else by then.
use std::{
    io,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    time::Duration,
};

use reqwest::{
    Client, Url,
    dns::{Addrs, Name, Resolve, Resolving},
    redirect::Policy,
};

/// Longest one delivery may take.
const TIMEOUT: Duration = Duration::from_secs(10);

/// How far webhooks may post.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookReach {
    /// `https` to the public internet, as every server runs.
    Public,
    /// Any address, for a test's receiver on this computer.
    Anywhere,
}

impl HookReach {
    /// A client that posts within this reach. It follows no redirect, which could lead anywhere,
    /// and no proxy, which would look names up by itself.
    pub(super) fn client(self) -> reqwest::Result<Client> {
        let http = Client::builder()
            .timeout(TIMEOUT)
            .redirect(Policy::none())
            .no_proxy();
        match self {
            Self::Public => http.https_only(true).dns_resolver(PublicOnly).build(),
            Self::Anywhere => http.build(),
        }
    }

    /// Whether `url` may be tried. A host given as a number is never looked up, so it is checked
    /// here.
    pub(super) fn allows(self, url: &str) -> bool {
        if self == Self::Anywhere {
            return true;
        }
        let Ok(url) = Url::parse(url) else {
            return false;
        };
        let Some(host) = url.host_str() else {
            return false;
        };
        let number = host.trim_matches(['[', ']']).parse();
        number.map_or(true, is_public)
    }
}

/// Looks names up as the system does, and keeps only public addresses.
struct PublicOnly;

impl Resolve for PublicOnly {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let found = tokio::net::lookup_host((name.as_str(), 0)).await?;
            let public: Vec<SocketAddr> = found.filter(|at| is_public(at.ip())).collect();
            if public.is_empty() {
                return Err(io::Error::other("not a public address").into());
            }
            Ok(Box::new(public.into_iter()) as Addrs)
        })
    }
}

fn is_public(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => is_public_v4(ip),
        IpAddr::V6(ip) => is_public_v6(ip),
    }
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    let special = match a {
        // "This network", and multicast with everything above it.
        0 | 224.. => true,
        // Shared by a provider's customers.
        100 => (64..128).contains(&b),
        // Protocol assignments, and the old 6to4 relays.
        192 => (b == 0 && c == 0) || (b == 88 && c == 99),
        // Benchmarks.
        198 => b == 18 || b == 19,
        _ => false,
    };
    !(special || ip.is_private() || ip.is_loopback() || ip.is_link_local() || ip.is_documentation())
}

/// Only the assigned global range counts, without the parts of it that carry an IPv4 address or
/// are set aside: Teredo and other protocols, documentation, 6to4.
fn is_public_v6(ip: Ipv6Addr) -> bool {
    let [a, b, ..] = ip.segments();
    let global = a & 0xe000 == 0x2000;
    let special = (a == 0x2001 && (b < 0x0200 || b == 0x0db8)) || a == 0x2002 || a >= 0x3ff0;
    global && !special
}

#[cfg(test)]
mod tests;
