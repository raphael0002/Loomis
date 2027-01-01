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
    #[error("not an email address")]
    InvalidEmail,
    #[error("a comment needs text")]
    EmptyComment,
    #[error("comment is too long")]
    CommentTooLong,
    #[error("a message needs text")]
    EmptyMessage,
    #[error("message is too long")]
    MessageTooLong,
    #[error("a poll cannot offer the same thing twice")]
    SameOptionTwice,
    #[error("small letters, digits and _, and not the name of a known emoji")]
    EmojiName,
    #[error("a view needs a name")]
    EmptyViewName,
    #[error("the view name is too long")]
    ViewNameTooLong,
    #[error("a filter has too many options")]
    FilterTooLarge,
    #[error("too many saved views")]
    TooManyViews,
    #[error("a name is needed")]
    EmptyName,
    #[error("the name is too long")]
    NameTooLong,
    #[error("a name fits on one line")]
    InvalidName,
    #[error("not a date")]
    InvalidDate,
    #[error("not a link between two tasks, or its gap is too long")]
    InvalidLink,
    #[error("a working week needs a working day of 1 to 24 hours")]
    InvalidWeek,
    #[error("too many labels on one issue")]
    TooManyLabels,
    #[error("estimate too large")]
    EstimateTooLarge,
    #[error("not a colour")]
    InvalidColor,
    #[error("not a duration")]
    InvalidDuration,
    #[error("the note is too long")]
    NoteTooLong,
    #[error("not an amount")]
    InvalidAmount,
    #[error("not an issue export")]
    InvalidExport,
    #[error("an export of too many rows or columns")]
    ExportTooLarge,
    #[error("not an https address")]
    InvalidUrl,
    #[error("not a number of weeks, months or years")]
    InvalidCadence,
    #[error("not the renewal that waits")]
    NotToRenew,
    #[error("not rules for files")]
    InvalidFileRules,
    #[error("not a name for this file")]
    InvalidFileName,
    #[error("not a name for a folder")]
    InvalidFolderName,
    #[error("a folder cannot be moved into itself")]
    FolderInItself,
    #[error("folders can be at most 8 deep")]
    FolderTooDeep,
    #[error("the folder is in the trash")]
    FolderGone,
    #[error("invalid version")]
    InvalidVersion,
}
