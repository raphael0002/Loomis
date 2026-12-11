//! Project attributes used by rules.

/// Public projects are readable by every workspace member; private ones only by project members.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Visibility {
    Public,
    Private,
}

const KEY_LEN: std::ops::RangeInclusive<usize> = 2..=10;

/// A project key prefixes issue ids ("WEB-12"): 2 to 10 capitals or digits, starting with a
/// capital.
pub fn valid_key(key: &str) -> bool {
    let bytes = key.as_bytes();
    KEY_LEN.contains(&bytes.len())
        && bytes[0].is_ascii_uppercase()
        && bytes
            .iter()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

/// A key to prefill from a project name: initials of several words, else the first three
/// characters. `None` when the name has no Latin letter to start with.
pub fn suggest_key(name: &str) -> Option<String> {
    let words: Vec<&str> = name
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    let mut key: String = match words.as_slice() {
        [] => return None,
        [word] => word.chars().take(3).collect(),
        words => words.iter().filter_map(|w| w.chars().next()).collect(),
    };
    key.make_ascii_uppercase();
    key.truncate(*KEY_LEN.end());
    if key.len() == 1 {
        key = key.repeat(2);
    }
    valid_key(&key).then_some(key)
}

#[cfg(test)]
mod tests;
