//! Fractional sort keys: byte order of the string is list order, so a move rewrites one row.
//!
//! Base-62 fractional indexing (the scheme Figma and Rocicorp publish). A key is an integer
//! part, whose first character encodes its length, followed by a fraction with no trailing
//! zero. Appending or prepending grows keys logarithmically; repeated inserts between the same
//! two neighbours grow them by about one character per six inserts, hence `needs_rebalance`.
use std::str::FromStr;

use crate::DomainError;

const DIGITS: &[u8; 62] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
const BASE: usize = DIGITS.len();
const ZERO: u8 = b'0';
const TOP: u8 = b'z';
const INTEGER_ZERO: &[u8] = b"a0";
/// Smallest integer part (`A` + 26 zeros). Nothing can sort below it, so it is not a valid key.
const SMALLEST_INTEGER: &[u8] = b"A00000000000000000000000000";
/// Longest key before the server gives the ones around it new keys.
const MAX_LEN: usize = 64;
/// Longest key accepted from outside. Bounds the work of `between` on untrusted input; far
/// above `MAX_LEN`, so keys awaiting a rebalance still parse.
const MAX_PARSE_LEN: usize = 256;

#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(try_from = "String", into = "String")]
pub struct SortKey(String);

impl SortKey {
    /// A key strictly between `low` and `high`; `None` means the start or end of the list.
    pub fn between(low: Option<&Self>, high: Option<&Self>) -> Result<Self, DomainError> {
        let key = match (low.map(Self::as_bytes), high.map(Self::as_bytes)) {
            (None, None) => INTEGER_ZERO.to_vec(),
            (None, Some(high)) => before(high)?,
            (Some(low), None) => after(low)?,
            (Some(low), Some(high)) if low >= high => return Err(DomainError::SortKeyOrder),
            (Some(low), Some(high)) => inside(low, high)?,
        };
        if key.len() > MAX_PARSE_LEN {
            return Err(DomainError::SortKeyExhausted);
        }
        String::from_utf8(key)
            .map(Self)
            .map_err(|_| DomainError::InvalidSortKey)
    }

    /// A key for the end of a list whose last one is `last`. When nothing fits after that, it is
    /// `last` again: the server makes room there.
    pub fn after(last: Option<&Self>) -> Self {
        let next = Self::between(last, None).ok();
        next.or_else(|| last.cloned())
            .unwrap_or_else(|| Self(String::from("a0")))
    }

    /// `n` keys between `low` and `high`, in order, each as short as halving makes it.
    pub fn fill(
        low: Option<&Self>,
        high: Option<&Self>,
        n: usize,
    ) -> Result<Vec<Self>, DomainError> {
        if n == 0 {
            return Ok(Vec::new());
        }
        let middle = Self::between(low, high)?;
        let mut keys = Self::fill(low, Some(&middle), n / 2)?;
        let rest = Self::fill(Some(&middle), high, n - n / 2 - 1)?;
        keys.push(middle);
        keys.extend(rest);
        Ok(keys)
    }

    /// `n` short, evenly growing keys for re-keying a whole list.
    pub fn spread(n: usize) -> Result<Vec<Self>, DomainError> {
        let mut keys: Vec<Self> = Vec::new();
        for _ in 0..n {
            let next = Self::between(keys.last(), None)?;
            keys.push(next);
        }
        Ok(keys)
    }

    /// Whether little fits beside it: it is long, or as far out as no list reaches by itself.
    pub fn needs_rebalance(&self) -> bool {
        self.0.len() > MAX_LEN || !self.0.starts_with(|head| ('U'..='h').contains(&head))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    fn as_bytes(&self) -> &[u8] {
        self.0.as_bytes()
    }
}

impl TryFrom<String> for SortKey {
    type Error = DomainError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        validate(value.as_bytes())?;
        Ok(Self(value))
    }
}

impl From<SortKey> for String {
    fn from(key: SortKey) -> Self {
        key.0
    }
}

impl FromStr for SortKey {
    type Err = DomainError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        validate(s.as_bytes())?;
        Ok(Self(s.to_owned()))
    }
}

fn validate(key: &[u8]) -> Result<(), DomainError> {
    if key.is_empty()
        || key.len() > MAX_PARSE_LEN
        || key == SMALLEST_INTEGER
        || !key.iter().all(|&c| digit(c).is_ok())
    {
        return Err(DomainError::InvalidSortKey);
    }
    let (_, fraction) = split(key)?;
    if fraction.last() == Some(&ZERO) {
        return Err(DomainError::InvalidSortKey);
    }
    Ok(())
}

fn digit(c: u8) -> Result<usize, DomainError> {
    DIGITS
        .iter()
        .position(|&d| d == c)
        .ok_or(DomainError::InvalidSortKey)
}

/// Splits a key into its integer part and fraction.
fn split(key: &[u8]) -> Result<(&[u8], &[u8]), DomainError> {
    let len = match key.first() {
        Some(&head @ b'a'..=b'z') => usize::from(head - b'a') + 2,
        Some(&head @ b'A'..=b'Z') => usize::from(b'Z' - head) + 2,
        _ => return Err(DomainError::InvalidSortKey),
    };
    key.split_at_checked(len).ok_or(DomainError::InvalidSortKey)
}

fn before(high: &[u8]) -> Result<Vec<u8>, DomainError> {
    let (int, fraction) = split(high)?;
    if int == SMALLEST_INTEGER {
        return Ok([int, &midpoint(b"", Some(fraction))?].concat());
    }
    if !fraction.is_empty() {
        return Ok(int.to_vec());
    }
    decrement(int)?.ok_or(DomainError::SortKeyExhausted)
}

fn after(low: &[u8]) -> Result<Vec<u8>, DomainError> {
    let (int, fraction) = split(low)?;
    match increment(int)? {
        Some(next) => Ok(next),
        None => Ok([int, &midpoint(fraction, None)?].concat()),
    }
}

fn inside(low: &[u8], high: &[u8]) -> Result<Vec<u8>, DomainError> {
    let (low_int, low_fraction) = split(low)?;
    let (high_int, high_fraction) = split(high)?;
    if low_int == high_int {
        return Ok([low_int, &midpoint(low_fraction, Some(high_fraction))?].concat());
    }
    let next = increment(low_int)?.ok_or(DomainError::SortKeyExhausted)?;
    if next.as_slice() < high {
        return Ok(next);
    }
    Ok([low_int, &midpoint(low_fraction, None)?].concat())
}

/// A fraction strictly between fractions `low` and `high` (`None` = 1).
fn midpoint(low: &[u8], high: Option<&[u8]>) -> Result<Vec<u8>, DomainError> {
    if let Some(high) = high {
        let common = high
            .iter()
            .enumerate()
            .take_while(|&(i, &h)| low.get(i).copied().unwrap_or(ZERO) == h)
            .count();
        if common > 0 {
            let (prefix, high_rest) = high.split_at(common);
            let low_rest = low.get(common..).unwrap_or_default();
            return Ok([prefix, &midpoint(low_rest, Some(high_rest))?].concat());
        }
    }
    let low_digit = low.first().map_or(Ok(0), |&c| digit(c))?;
    let high_digit = high
        .and_then(<[u8]>::first)
        .map_or(Ok(BASE), |&c| digit(c))?;
    if high_digit > low_digit + 1 {
        return Ok(vec![DIGITS[(low_digit + high_digit).div_ceil(2)]]);
    }
    if let Some(high) = high
        && high.len() > 1
    {
        return Ok(vec![high[0]]);
    }
    let rest = midpoint(low.get(1..).unwrap_or_default(), None)?;
    Ok([&[DIGITS[low_digit]], rest.as_slice()].concat())
}

/// The next integer part, or `None` past the largest one.
fn increment(int: &[u8]) -> Result<Option<Vec<u8>>, DomainError> {
    let (&head, digits) = int.split_first().ok_or(DomainError::InvalidSortKey)?;
    let mut digits = digits.to_vec();
    for d in digits.iter_mut().rev() {
        let next = digit(*d)? + 1;
        if next < BASE {
            *d = DIGITS[next];
            return Ok(Some([&[head], digits.as_slice()].concat()));
        }
        *d = ZERO;
    }
    let head = match head {
        b'Z' => return Ok(Some(INTEGER_ZERO.to_vec())),
        b'z' => return Ok(None),
        h => h + 1,
    };
    if head > b'a' {
        digits.push(ZERO);
    } else {
        digits.pop();
    }
    Ok(Some([&[head], digits.as_slice()].concat()))
}

/// The previous integer part, or `None` below the smallest one.
fn decrement(int: &[u8]) -> Result<Option<Vec<u8>>, DomainError> {
    let (&head, digits) = int.split_first().ok_or(DomainError::InvalidSortKey)?;
    let mut digits = digits.to_vec();
    for d in digits.iter_mut().rev() {
        let current = digit(*d)?;
        if current > 0 {
            *d = DIGITS[current - 1];
            return Ok(Some([&[head], digits.as_slice()].concat()));
        }
        *d = TOP;
    }
    let head = match head {
        b'a' => return Ok(Some(vec![b'Z', TOP])),
        b'A' => return Ok(None),
        h => h - 1,
    };
    if head < b'Z' {
        digits.push(TOP);
    } else {
        digits.pop();
    }
    Ok(Some([&[head], digits.as_slice()].concat()))
}

/// The sort key that puts `moving` at `slot` of `column` (slots count `moving` itself when it
/// is in this column, as drawn). `None` when that is where it already is.
pub fn place<Id: Copy + PartialEq>(
    column: &[(Id, &SortKey)],
    moving: Id,
    slot: usize,
) -> Option<SortKey> {
    let mut slot = slot.min(column.len());
    if let Some(at) = column.iter().position(|(id, _)| *id == moving) {
        if slot == at || slot == at + 1 {
            return None;
        }
        if slot > at {
            slot -= 1;
        }
    }
    let others: Vec<&SortKey> = column
        .iter()
        .filter(|(id, _)| *id != moving)
        .map(|(_, key)| *key)
        .collect();
    let low = slot.checked_sub(1).map(|at| others[at]);
    // Equal keys (two clients appending at once) cannot take a key between them: skip past
    // the tie so the card lands right after it.
    let high = others[slot..]
        .iter()
        .copied()
        .find(|key| low.is_none_or(|low| *key > low));
    SortKey::between(low, high).ok()
}

/// The sort keys that put `moving`, in its order, before the one at `slot` of `others`, which are
/// in order and do not hold `moving`. Others that share a key with the one before the place get
/// new ones too, so that the place is there.
pub fn arrange<Id: Copy>(
    others: &[(Id, &SortKey)],
    moving: &[Id],
    slot: usize,
) -> Result<Vec<(Id, SortKey)>, DomainError> {
    let (before, after) = others.split_at(slot.min(others.len()));
    let mut low = before.last().map(|(_, key)| (*key).clone());
    let tied = after
        .iter()
        .take_while(|(_, key)| low.as_ref().is_some_and(|low| *key <= low))
        .count();
    let high = after.get(tied).map(|(_, key)| *key);
    let pushed = after[..tied].iter().map(|(id, _)| *id);
    let mut keys = Vec::with_capacity(moving.len() + tied);
    for id in moving.iter().copied().chain(pushed) {
        let key = SortKey::between(low.as_ref(), high)?;
        low = Some(key.clone());
        keys.push((id, key));
    }
    Ok(keys)
}

#[cfg(test)]
mod tests;
