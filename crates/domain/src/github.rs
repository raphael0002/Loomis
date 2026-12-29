//! GitHub: which issues a branch, pull request or commit names, and how the default automations
//! move them.
use crate::{SortKey, StatusCategory};

/// Most issue references read from one branch, title, body or message.
pub(crate) const REFS_MAX: usize = 20;
/// Longest branch name `branch_name` suggests.
pub(crate) const BRANCH_MAX: usize = 60;
/// How much of one text is read for references: a key buried deeper is not a mention.
pub(crate) const SCAN_MAX: usize = 64 * 1024;

/// An issue named in GitHub text: "WEB-12", with `closes` when a closing word comes right before.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueRef {
    /// Upper case, as project keys are stored.
    pub key: String,
    pub number: u32,
    pub closes: bool,
}

/// What happened on GitHub to something linked to an issue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GitEvent {
    BranchCreated,
    /// Opened, reopened or marked ready (never while a draft).
    PullOpened,
    /// Merged into the default branch; `closes` when it names the issue with a closing word.
    PullMerged {
        closes: bool,
    },
    PullClosed,
}

/// Where an automation sends the issue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    /// The project's first In progress state.
    Start,
    /// A state named "In review", else the first In progress state.
    Review,
    /// The project's first Done state.
    Finish,
    /// Back to the state the pull request moved it from, if it is still where that put it.
    Revert,
}

/// Whether an automation may send an issue from one state to another, each given as its category
/// and its place in the project's workflow: never back to an earlier column of the same category,
/// such as from "Testing" to "In review".
pub fn forward(from: (StatusCategory, &SortKey), to: (StatusCategory, &SortKey)) -> bool {
    from.0 != to.0 || from.1 < to.1
}

/// Issues named in `text`, in order of first mention: a project key, a dash and a number, on
/// word bounds and in either case ("WEB-12", "web-12-fix-login"). A key named twice is one ref
/// that closes if either mention does. At most `REFS_MAX`, from the first `SCAN_MAX` bytes.
pub fn issue_refs(text: &str) -> Vec<IssueRef> {
    let text = &text[..text.floor_char_boundary(SCAN_MAX)];
    let bytes = text.as_bytes();
    let mut words: Vec<(usize, usize)> = Vec::new();
    let mut start = None;
    for (at, byte) in bytes.iter().enumerate() {
        match (byte.is_ascii_alphanumeric(), start) {
            (true, None) => start = Some(at),
            (false, Some(from)) => {
                words.push((from, at));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(from) = start {
        words.push((from, bytes.len()));
    }
    let mut refs: Vec<IssueRef> = Vec::new();
    for (i, pair) in words.windows(2).enumerate() {
        let ((key_from, key_to), (number_from, number_to)) = (pair[0], pair[1]);
        let key = text[key_from..key_to].to_ascii_uppercase();
        let digits = &text[number_from..number_to];
        let number = digits
            .parse::<u32>()
            .ok()
            .filter(|n| *n > 0 && digits.bytes().all(|b| b.is_ascii_digit()));
        let (true, Some(number)) = (
            number_from == key_to + 1 && bytes[key_to] == b'-' && crate::valid_key(&key),
            number,
        ) else {
            continue;
        };
        let closes = i
            .checked_sub(1)
            .is_some_and(|before| closing(&text[words[before].0..words[before].1]));
        if let Some(seen) = refs.iter_mut().find(|r| r.key == key && r.number == number) {
            seen.closes |= closes;
        } else if refs.len() < REFS_MAX {
            refs.push(IssueRef {
                key,
                number,
                closes,
            });
        }
    }
    refs
}

/// Issues a pull request names, with only its title and body able to close them: "fix/web-12" is
/// how people name branches, not a promise that merging finishes the issue.
pub fn pull_refs(title: &str, body: &str, branch: &str) -> Vec<IssueRef> {
    let mut refs = issue_refs(&format!("{title}\n{body}"));
    for found in issue_refs(branch) {
        if !refs
            .iter()
            .any(|r| r.key == found.key && r.number == found.number)
        {
            refs.push(IssueRef {
                closes: false,
                ..found
            });
        }
    }
    refs
}

fn closing(word: &str) -> bool {
    const WORDS: [&str; 9] = [
        "fix", "fixes", "fixed", "close", "closes", "closed", "resolve", "resolves", "resolved",
    ];
    WORDS.iter().any(|w| w.eq_ignore_ascii_case(word))
}

/// Where a pull request stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PullState {
    Open,
    /// Closed unmerged. It can still be edited and labelled.
    Closed,
    Merged,
}

/// A `pull_request` delivery as the automations read it.
#[derive(Debug, Clone, Copy)]
pub struct PullDelivery<'a> {
    /// As GitHub sends it: "opened", "closed", "edited"...
    pub action: &'a str,
    pub state: PullState,
    pub draft: bool,
    /// Its base is the repo's default branch.
    pub into_default: bool,
}

/// What `pull` means for an issue it names (`closes` when with a closing word, `new` when no
/// earlier delivery named it). `None` for edits, labels, pushes to the branch and anything else
/// that moves nothing, and for drafts until they are ready.
pub fn pull_event(pull: &PullDelivery<'_>, closes: bool, new: bool) -> Option<GitEvent> {
    match (pull.action, pull.state) {
        ("closed", PullState::Merged) => {
            pull.into_default.then_some(GitEvent::PullMerged { closes })
        }
        ("closed", _) => Some(GitEvent::PullClosed),
        ("opened" | "reopened" | "ready_for_review", _) if !pull.draft => {
            Some(GitEvent::PullOpened)
        }
        // Named only now, by an edit or because the repo was connected later.
        (_, PullState::Open) if new && !pull.draft => Some(GitEvent::PullOpened),
        _ => None,
    }
}

/// The default automation for `event` on an issue in `from`; finished and canceled issues
/// never move, and nothing moves backwards except a closed pull request's own revert.
pub fn automation(event: GitEvent, from: StatusCategory) -> Option<Move> {
    use StatusCategory::{Backlog, Canceled, Done, InProgress, Todo};
    match (event, from) {
        (_, Done | Canceled) | (GitEvent::BranchCreated, InProgress) => None,
        (GitEvent::BranchCreated, Backlog | Todo) => Some(Move::Start),
        (GitEvent::PullOpened, Backlog | Todo | InProgress) => Some(Move::Review),
        (GitEvent::PullMerged { closes }, Backlog | Todo | InProgress) => {
            closes.then_some(Move::Finish)
        }
        (GitEvent::PullClosed, Backlog | Todo | InProgress) => Some(Move::Revert),
    }
}

/// A branch name for an issue: "web-12-fix-login-redirect", lower case ASCII, at most
/// `BRANCH_MAX` bytes. Accented Latin letters lose their accents; anything else separates words.
pub fn branch_name(key: &str, number: u32, title: &str) -> String {
    // Latin-1 letters U+00C0..=U+00FF without accents; '-' marks × and ÷.
    const FOLD: &[u8; 64] = b"aaaaaaaceeeeiiiidnooooo-ouuuuytsaaaaaaaceeeeiiiidnooooo-ouuuuyty";
    let mut name = format!("{}-{number}", key.to_ascii_lowercase());
    let mut gap = true;
    for c in title.chars() {
        let folded = match c {
            'a'..='z' | '0'..='9' => Some(c),
            'A'..='Z' => Some(c.to_ascii_lowercase()),
            '\u{C0}'..='\u{FF}' => Some(char::from(FOLD[c as usize - 0xC0])).filter(|f| *f != '-'),
            _ => None,
        };
        match folded {
            Some(letter) => {
                if gap {
                    name.push('-');
                }
                name.push(letter);
                gap = false;
            }
            None => gap = true,
        }
    }
    name.truncate(BRANCH_MAX);
    let kept = name.trim_end_matches('-').len();
    name.truncate(kept);
    name
}

/// "owner/name" as GitHub allows them, from what someone typed or pasted: spaces, a
/// `https://github.com/` prefix and a `.git` suffix are dropped. `None` when it cannot be a repo.
pub fn repo_name(text: &str) -> Option<&str> {
    let text = text.trim();
    let text = text
        .strip_prefix("https://github.com/")
        .or_else(|| text.strip_prefix("github.com/"))
        .unwrap_or(text);
    let name = text
        .strip_suffix(".git")
        .unwrap_or(text)
        .trim_end_matches('/');
    let (owner, repo) = name.split_once('/')?;
    let owner_ok = (1..=39).contains(&owner.len())
        && owner
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-');
    let repo_ok = (1..=100).contains(&repo.len())
        && repo
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        && repo != "."
        && repo != "..";
    (owner_ok && repo_ok).then_some(name)
}

/// What a page on GitHub shows of a repo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GitPlace<'a> {
    /// A pull request, by its number.
    Pull(&'a str),
    Branch(&'a str),
    /// A commit, by its whole hash.
    Commit(&'a str),
}

/// The repo ("owner/name") and the pull request, branch or commit that a pasted GitHub address
/// is of. `None` for any other text.
pub fn git_address(text: &str) -> Option<(&str, GitPlace<'_>)> {
    let text = text.trim();
    let path = text.strip_prefix("https://").unwrap_or(text);
    let path = path.strip_prefix("github.com/")?;
    let path = path.split(['?', '#']).next()?.trim_end_matches('/');
    let mut parts = path.splitn(4, '/');
    let (owner, repo) = (parts.next()?, parts.next()?);
    let (kind, rest) = (parts.next()?, parts.next()?);
    let repo = repo_name(&path[..=owner.len() + repo.len()])?;
    let first = rest.split('/').next()?;
    let place = match kind {
        "pull" => {
            let number = first.parse::<u64>().ok().filter(|number| *number > 0)?;
            (number.to_string() == first).then_some(GitPlace::Pull(first))?
        }
        // An address writes odd letters as "%23": such a branch is found by its name instead.
        "tree" if !rest.contains(['%', ' ']) => GitPlace::Branch(rest),
        "commit" => {
            let hex = |b: u8| matches!(b, b'0'..=b'9' | b'a'..=b'f');
            (first.len() == 40 && first.bytes().all(hex)).then_some(GitPlace::Commit(first))?
        }
        _ => return None,
    };
    Some((repo, place))
}

/// When a connected repo's webhook last delivered and last failed, in milliseconds since 1970.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HookHealth {
    pub delivered_ms: Option<i64>,
    pub failed_ms: Option<i64>,
}

impl HookHealth {
    /// Whether the last thing heard is a failure.
    pub fn failing(self) -> bool {
        self.failed_ms > self.delivered_ms
    }

    /// Whether to write down that a delivery arrived (`good`) or failed at `now_ms`: once a
    /// minute each, as anyone may post junk to a hook and every write reaches the whole project;
    /// and at once when deliveries work again after a failure.
    pub fn worth_noting(self, good: bool, now_ms: i64) -> bool {
        const EVERY_MS: i64 = 60_000;
        let last = if good {
            self.delivered_ms
        } else {
            self.failed_ms
        };
        // A time still to come is a clock since set back.
        last.is_none_or(|last| !(0..EVERY_MS).contains(&now_ms.saturating_sub(last)))
            || (good && self.failing())
    }
}

/// A webhook secret: 32 to 128 visible ASCII characters.
pub fn valid_secret(secret: &str) -> bool {
    (32..=128).contains(&secret.len()) && secret.bytes().all(|b| b.is_ascii_graphic())
}

#[cfg(test)]
mod tests;
