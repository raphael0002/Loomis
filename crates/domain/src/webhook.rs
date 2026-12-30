//! Where a project's task updates may be sent.
use crate::DomainError;

/// Longest webhook address kept.
/// Most hooks one project sends to.
pub const HOOKS_MAX: i64 = 10;
pub const HOOK_URL_MAX: usize = 500;

const SCHEME: &str = "https://";

/// `text` as an address updates may be posted to: `https` with a host, and no sign-in in it, which
/// would end up in lists and logs. Whether the host is on the public internet only the server can
/// tell, each time it sends.
pub fn hook_url(text: &str) -> Result<&str, DomainError> {
    let url = text.trim();
    let secure = (url.get(..SCHEME.len())).is_some_and(|at| at.eq_ignore_ascii_case(SCHEME));
    if !secure || url.chars().count() > HOOK_URL_MAX {
        return Err(DomainError::InvalidUrl);
    }
    let host = url[SCHEME.len()..].split(['/', '?', '#', '\\']).next();
    let named = host.is_some_and(|host| !host.is_empty() && !host.contains('@'));
    let broken = url.contains(|c: char| c.is_whitespace() || c.is_control());
    if named && !broken {
        Ok(url)
    } else {
        Err(DomainError::InvalidUrl)
    }
}

#[cfg(test)]
mod tests;
