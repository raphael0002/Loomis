//! What somebody types to find words inside files.

/// Letters and digits it takes before there is anything to look for.
const LEAST: usize = 2;
const MOST: usize = 200;
/// Words looked for at once.
const WORDS_MOST: usize = 10;

/// What was typed, as the search takes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileWords {
    /// Whole words, `"words in this order"` and `-words that must not be there`.
    pub whole: String,
    /// The word still being typed: its beginning is enough.
    pub last: Option<String>,
}

/// Reads what was typed; `None` while it is too little to look for, or says only what must not be
/// there.
pub fn file_words(typed: &str) -> Option<FileWords> {
    let mut typed: String = typed.trim_start().chars().take(MOST).collect();
    if typed.split_whitespace().nth(WORDS_MOST).is_some() {
        let words: Vec<_> = typed.split_whitespace().take(WORDS_MOST).collect();
        typed = words.join(" ");
    }
    let counts = |word: &str| word.chars().filter(|c| c.is_alphanumeric()).count();
    let wanted = |word: &str| !word.starts_with('-') && counts(word) > 0;
    if counts(&typed) < LEAST || !typed.split_whitespace().any(wanted) {
        return None;
    }
    let quoted = typed.matches('"').count() % 2 == 1;
    let (before, end) = typed
        .rsplit_once(char::is_whitespace)
        .unwrap_or(("", &typed));
    let last = !quoted && !end.is_empty() && end.chars().all(char::is_alphanumeric);
    Some(if last {
        FileWords {
            whole: before.trim().to_owned(),
            last: Some(end.to_owned()),
        }
    } else {
        FileWords {
            whole: typed.trim_end().to_owned(),
            last: None,
        }
    })
}

#[cfg(test)]
mod tests;
