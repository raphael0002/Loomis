//! Inviting people: which emails are accepted and what an invitee is called.
use crate::DomainError;

/// Longest email accepted (RFC 5321 path limit).
pub(crate) const EMAIL_MAX: usize = 254;
/// Longest member name kept.
pub const NAME_MAX: usize = 100;

/// `raw` trimmed and lowercased, if it can be invited: one `@` with text on both sides, no
/// spaces, at most `EMAIL_MAX` characters.
pub fn invite_email(raw: &str) -> Result<String, DomainError> {
    let email = raw.trim().to_lowercase();
    let fits = email.chars().count() <= EMAIL_MAX && !email.chars().any(char::is_whitespace);
    match email.split_once('@') {
        Some((local, domain))
            if fits && !local.is_empty() && !domain.is_empty() && !domain.contains('@') =>
        {
            Ok(email)
        }
        _ => Err(DomainError::InvalidEmail),
    }
}

/// The given name, else the email's part before `@`; at most `NAME_MAX` characters.
pub fn invitee_name(name: &str, email: &str) -> String {
    let name = match name.trim() {
        "" => email.split('@').next().unwrap_or_default(),
        given => given,
    };
    name.chars().take(NAME_MAX).collect()
}

#[cfg(test)]
mod tests;
