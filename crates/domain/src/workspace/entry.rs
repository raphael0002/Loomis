//! Who a workspace lets in: with which sign-in, how old, from which addresses, and whether it wants
//! a second step.
use super::opens_with;
use crate::{Actor, DomainError, company_domain, member::invite_email};

/// The days after which a workspace may have everybody sign in again.
pub const SESSION_DAYS: [u16; 4] = [1, 7, 30, 90];
pub const EMAIL_DOMAINS_MAX: usize = 10;

/// What a workspace asks of whoever comes in.
#[derive(Debug, Clone, Copy)]
pub struct EntryRules<'a, M> {
    pub methods: &'a [M],
    /// The only domains whose addresses get in; none for all.
    pub domains: &'a [String],
    pub session_days: Option<u16>,
    pub second_step: bool,
}

/// What somebody comes in with.
#[derive(Debug, Clone, Copy)]
pub struct SignIn<'a, M> {
    pub method: Option<&'a M>,
    pub email: &'a str,
    /// How long ago they signed in, in seconds.
    pub age: i64,
    /// Whether they were signed out of the workspace since.
    pub signed_out: bool,
    pub second_step: bool,
}

/// Why a workspace stays closed to one of its members.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Closed {
    /// It lets in only addresses of other domains.
    Address,
    /// It wants another sign-in method.
    Method,
    /// They have to sign in again.
    SignIn,
    /// The six-digit code is missing.
    SecondStep,
}

/// Why `rules` keep out who comes with `sign_in`; what they cannot change themself comes first.
pub fn closed_to<M: PartialEq>(rules: &EntryRules<M>, sign_in: &SignIn<M>) -> Option<Closed> {
    let old = rules
        .session_days
        .is_some_and(|days| sign_in.age >= i64::from(days) * 24 * 60 * 60);
    if !address_opens(rules.domains, sign_in.email) {
        Some(Closed::Address)
    } else if !opens_with(rules.methods, sign_in.method) {
        Some(Closed::Method)
    } else if sign_in.signed_out || old {
        Some(Closed::SignIn)
    } else if rules.second_step && !sign_in.second_step {
        Some(Closed::SecondStep)
    } else {
        None
    }
}

/// Whether a workspace that lets in only `domains` lets in `email`.
pub fn address_opens(domains: &[String], email: &str) -> bool {
    let domain = email.rsplit_once('@').map(|(_, domain)| domain);
    domains.is_empty()
        || domain.is_some_and(|domain| domains.iter().any(|one| one.eq_ignore_ascii_case(domain)))
}

pub fn valid_session_days(days: Option<u16>) -> bool {
    days.is_none_or(|days| SESSION_DAYS.contains(&days))
}

/// The domains a workspace may keep itself to: lowercase, each once, and none that anybody can get
/// an address of.
pub fn email_domains(raw: &[String]) -> Result<Vec<String>, DomainError> {
    let mut domains = Vec::with_capacity(raw.len());
    for one in raw {
        let one = one.trim().trim_start_matches('@').to_lowercase();
        let address = invite_email(&format!("a@{one}"))?;
        let named = one.contains('.')
            && (one.chars()).all(|c| c.is_alphanumeric() || matches!(c, '.' | '-'));
        if !named || company_domain(&address) != Some(&one) {
            return Err(DomainError::InvalidEmail);
        }
        domains.push(one);
    }
    domains.sort_unstable();
    domains.dedup();
    if domains.len() > EMAIL_DOMAINS_MAX {
        return Err(DomainError::InvalidEmail);
    }
    Ok(domains)
}

/// Whether `actor`, who may manage the member, may take their second step away, for a lost phone.
/// It counts in every workspace of theirs, so only where it is asked for, and nowhere else.
pub fn can_reset_second_step(actor: &Actor, own: bool, asked_here: bool, elsewhere: bool) -> bool {
    crate::can_run_workspace(actor) && !own && asked_here && !elsewhere
}

#[cfg(test)]
mod tests;
