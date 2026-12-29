//! What this device remembers of how its person writes: a small file of words beside the profile's
//! other settings. Without the file everything works, and is asked or said once more next time.
use std::path::{Path, PathBuf};

const FILE: &str = "chat";
const QUIET: &str = "quiet-replies";
const TOLD: &str = "told-reply-keys";

#[derive(Default)]
pub(super) struct Habits {
    file: Option<PathBuf>,
    /// A reply tells nobody until its @ is switched on.
    pub(super) quiet: bool,
    /// They were told that R replies and H opens the thread.
    pub(super) told: bool,
}

impl Habits {
    pub(super) fn open(profile: Option<&Path>) -> Self {
        let file = profile.map(|dir| dir.join(FILE));
        let kept = file.as_deref().map(std::fs::read_to_string);
        let kept = kept.and_then(Result::ok).unwrap_or_default();
        let has = |word: &str| kept.split_whitespace().any(|kept| kept == word);
        Self {
            quiet: has(QUIET),
            told: has(TOLD),
            file,
        }
    }

    pub(super) fn keep(&self) {
        let words = [(self.quiet, QUIET), (self.told, TOLD)];
        let words: Vec<_> = (words.into_iter())
            .filter_map(|(on, word)| on.then_some(word))
            .collect();
        if let Some(file) = &self.file {
            // A disk that refuses it costs one more hint, no more.
            let _ = std::fs::write(file, words.join("\n"));
        }
    }
}

#[cfg(test)]
mod tests;
