//! Mentions in messages. A message is kept with `@handles` from e-mail names; the app shows and
//! writes first names instead, and says beside the text whom they mean.
use std::collections::HashMap;

use domain::{UserId, mention_handles};

/// Someone a text may name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Named {
    pub(crate) user: UserId,
    /// First name.
    pub(crate) name: String,
    /// `None` when no handle can mention them.
    pub(crate) handle: Option<String>,
}

pub(crate) fn first_name(name: &str) -> &str {
    name.split_whitespace().next().unwrap_or(name)
}

/// `text` with each "@Rohan" of `people` as that person's handle, and whom it named so. Several
/// people with one first name are meant in their order; the last of them by any further ones.
pub(crate) fn to_handles(text: &str, people: &[Named]) -> (String, Vec<Named>) {
    let mut turns: HashMap<&str, usize> = HashMap::new();
    let mut named = Vec::new();
    let text = rewrite(text, |rest| {
        let name = people
            .iter()
            .map(|person| person.name.as_str())
            .filter(|name| !name.is_empty() && stands_first(rest, name))
            .max_by_key(|name| name.len())?;
        let same: Vec<_> = people.iter().filter(|person| person.name == name).collect();
        let turn = turns.entry(name).or_default();
        let person = same.get(*turn).or_else(|| same.last())?;
        *turn += 1;
        named.push((*person).clone());
        let handle = person.handle.as_deref().unwrap_or(name);
        Some((name.len(), handle.to_owned()))
    });
    (text, named)
}

/// `text` with the handles `person` knows as first names, and whom they mean, in order.
pub(crate) fn to_names(
    text: &str,
    person: impl Fn(&str) -> Option<(UserId, String)>,
) -> (String, Vec<UserId>) {
    let mut named = Vec::new();
    let text = rewrite(text, |rest| {
        let end = rest.find(|c| !word(c) && !matches!(c, '.' | '-'));
        let written = &rest[..end.unwrap_or(rest.len())];
        let handle = mention_handles(&format!("@{written}")).pop()?;
        let (user, name) = person(&handle)?;
        named.push(user);
        Some((handle.len(), name))
    });
    (text, named)
}

/// Whether `rest` starts with `name` as a whole word; a full stop after it ends a sentence.
fn stands_first(rest: &str, name: &str) -> bool {
    rest.strip_prefix(name).is_some_and(|after| {
        let after = after.trim_start_matches('.');
        !after.starts_with(|c| word(c) || c == '-')
    })
}

fn word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// `text` with what follows an `@` written anew where `new` says how long the old is and what
/// takes its place. An `@` inside a word, as in an e-mail address, mentions nobody.
fn rewrite(text: &str, mut new: impl FnMut(&str) -> Option<(usize, String)>) -> String {
    let mut out = String::with_capacity(text.len());
    let (mut rest, mut before) = (text, None);
    while let Some(c) = rest.chars().next() {
        rest = &rest[c.len_utf8()..];
        out.push(c);
        let starts = c == '@' && !before.is_some_and(word);
        before = Some(c);
        if let Some((len, text)) = starts.then(|| new(rest)).flatten() {
            out.push_str(&text);
            before = text.chars().next_back();
            rest = &rest[len..];
        }
    }
    out
}

#[cfg(test)]
mod tests;
