//! Money as integer minor units plus an ISO 4217 currency code. No floats.
use std::{fmt, str::FromStr};

use crate::DomainError;

/// ISO 4217 alphabetic code: exactly three ASCII uppercase letters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Currency([u8; 3]);

impl Currency {
    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.0).unwrap_or_default()
    }
}

impl FromStr for Currency {
    type Err = DomainError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.as_bytes() {
            &[a, b, c] if [a, b, c].iter().all(u8::is_ascii_uppercase) => Ok(Self([a, b, c])),
            _ => Err(DomainError::InvalidCurrency),
        }
    }
}

impl fmt::Display for Currency {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// An amount in minor units (cents for USD) of one currency.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Money {
    minor: i64,
    currency: Currency,
}

impl Money {
    pub const fn new(minor: i64, currency: Currency) -> Self {
        Self { minor, currency }
    }

    pub const fn minor(self) -> i64 {
        self.minor
    }

    pub const fn currency(self) -> Currency {
        self.currency
    }

    pub fn checked_add(self, other: Self) -> Result<Self, DomainError> {
        self.combine(other, i64::checked_add)
    }

    pub fn checked_sub(self, other: Self) -> Result<Self, DomainError> {
        self.combine(other, i64::checked_sub)
    }

    /// Sums amounts of one currency. Accumulates in `i128`, so only the final total must fit.
    pub fn sum(
        currency: Currency,
        items: impl IntoIterator<Item = Self>,
    ) -> Result<Self, DomainError> {
        let mut total = 0_i128;
        for item in items {
            if item.currency != currency {
                return Err(DomainError::CurrencyMismatch);
            }
            total = total
                .checked_add(i128::from(item.minor))
                .ok_or(DomainError::MoneyOverflow)?;
        }
        let minor = i64::try_from(total).map_err(|_| DomainError::MoneyOverflow)?;
        Ok(Self::new(minor, currency))
    }

    fn combine(self, other: Self, op: fn(i64, i64) -> Option<i64>) -> Result<Self, DomainError> {
        if self.currency != other.currency {
            return Err(DomainError::CurrencyMismatch);
        }
        let minor = op(self.minor, other.minor).ok_or(DomainError::MoneyOverflow)?;
        Ok(Self::new(minor, self.currency))
    }
}

#[cfg(test)]
mod tests;
