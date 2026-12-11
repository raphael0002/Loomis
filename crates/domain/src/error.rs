//! Domain error type.

/// A rule or value the domain rejects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DomainError {
    #[error("invalid id")]
    InvalidId,
    #[error("invalid currency code")]
    InvalidCurrency,
    #[error("amounts are in different currencies")]
    CurrencyMismatch,
    #[error("amount out of range")]
    MoneyOverflow,
    #[error("invalid sort key")]
    InvalidSortKey,
    #[error("sort key bounds are not in order")]
    SortKeyOrder,
    #[error("no sort key exists beyond this bound")]
    SortKeyExhausted,
    #[error("invalid priority")]
    InvalidPriority,
    #[error("an issue needs a title")]
    EmptyTitle,
    #[error("issue title is too long")]
    TitleTooLong,
}
