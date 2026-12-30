//! Inviting people: which emails are accepted and what an invitee is called; and what members
//! say about themselves.
use crate::{DomainError, planning::name};

/// Longest email accepted (RFC 5321 path limit).
pub(crate) const EMAIL_MAX: usize = 254;
/// How long an invitation can be accepted.
pub const INVITE_DAYS: i32 = 7;
/// Mail services anyone can join: sharing one says nothing about working together.
const PUBLIC_MAIL: [&str; 71] = [
    "aol.com",
    "gmail.com",
    "gmx.com",
    "gmx.net",
    "googlemail.com",
    "hotmail.com",
    "icloud.com",
    "live.com",
    "mail.com",
    "me.com",
    "msn.com",
    "outlook.com",
    "proton.me",
    "protonmail.com",
    "yahoo.com",
    "zoho.com",
    "126.com",
    "163.com",
    "abv.bg",
    "att.net",
    "bigpond.com",
    "bk.ru",
    "bluewin.ch",
    "bol.com.br",
    "btinternet.com",
    "centrum.cz",
    "comcast.net",
    "cox.net",
    "daum.net",
    "duck.com",
    "email.cz",
    "fastmail.com",
    "fastmail.fm",
    "foxmail.com",
    "free.fr",
    "freenet.de",
    "hey.com",
    "hushmail.com",
    "inbox.lv",
    "inbox.ru",
    "interia.pl",
    "laposte.net",
    "libero.it",
    "list.ru",
    "mailbox.org",
    "naver.com",
    "o2.pl",
    "onet.pl",
    "orange.fr",
    "pm.me",
    "posteo.de",
    "qq.com",
    "rediffmail.com",
    "rocketmail.com",
    "sbcglobal.net",
    "seznam.cz",
    "sfr.fr",
    "sina.com",
    "t-online.de",
    "tuta.com",
    "tuta.io",
    "tutanota.com",
    "tutanota.de",
    "uol.com.br",
    "verizon.net",
    "virgilio.it",
    "wanadoo.fr",
    "web.de",
    "wp.pl",
    "ya.ru",
    "ymail.com",
];
/// Mail services with addresses under many endings, such as `yahoo.co.uk`.
const PUBLIC_SERVICES: [&str; 14] = [
    "aol",
    "gmail",
    "gmx",
    "googlemail",
    "hotmail",
    "icloud",
    "live",
    "mail",
    "outlook",
    "proton",
    "protonmail",
    "yahoo",
    "yandex",
    "zoho",
];
/// Longest member name kept.
pub const NAME_MAX: usize = 100;
/// Longest job title kept.
pub const JOB_TITLE_MAX: usize = 60;
const DAY_MINUTES: u16 = 24 * 60;
/// As many minutes as a week has.
pub const WEEK_MINUTES_MAX: u16 = 7 * DAY_MINUTES;

/// Most projects one invitation opens.
pub const INVITE_PROJECTS_MAX: usize = 200;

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

/// The domain of a company's own addresses, or `None` for a public mail service.
pub fn company_domain(email: &str) -> Option<&str> {
    let (_, domain) = email.rsplit_once('@')?;
    let service = domain.split('.').next().unwrap_or_default();
    let public = PUBLIC_MAIL.contains(&domain) || PUBLIC_SERVICES.contains(&service);
    (!domain.is_empty() && !public).then_some(domain)
}

/// Whether `email` is an address of the company that `owner`'s is of, so its person may ask for
/// an invitation through the invite link.
pub fn may_ask_to_join(email: &str, owner: &str) -> bool {
    company_domain(owner).is_some_and(|domain| company_domain(email) == Some(domain))
}

/// The given name, else the email's part before `@`; at most `NAME_MAX` characters.
pub fn invitee_name(name: &str, email: &str) -> String {
    let name = match name.trim() {
        "" => email.split('@').next().unwrap_or_default(),
        given => given,
    };
    name.chars().take(NAME_MAX).collect()
}

/// `raw` trimmed, if it is 1 to `max` characters on one line.
pub(crate) fn one_line(raw: &str, max: usize) -> Result<&str, DomainError> {
    let line = name(raw, max)?;
    if line.chars().any(char::is_control) {
        return Err(DomainError::InvalidName);
    }
    Ok(line)
}

/// The name a member gives themself.
pub fn member_name(raw: &str) -> Result<&str, DomainError> {
    one_line(raw, NAME_MAX)
}

/// What a member does; empty for nothing said.
pub fn job_title(raw: &str) -> Result<&str, DomainError> {
    match one_line(raw, JOB_TITLE_MAX) {
        Err(DomainError::EmptyName) => Ok(""),
        title => title,
    }
}

/// When someone's usual day starts and ends, in minutes from midnight: both or neither. It may
/// end after midnight.
pub fn valid_usual_day(starts: Option<u16>, ends: Option<u16>) -> bool {
    match (starts, ends) {
        (None, None) => true,
        (Some(starts), Some(ends)) => starts < DAY_MINUTES && ends < DAY_MINUTES && starts != ends,
        _ => false,
    }
}

#[cfg(test)]
mod tests;
