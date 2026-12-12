//! Local search for Ctrl+K: projects, saved views and issues the user can see, best first.
use std::{cmp::Reverse, collections::HashMap};

use domain::{IssueId, ProjectId, ViewId, WorkflowStateId};

use super::Model;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    Project(ProjectId),
    View(ViewId),
    Issue(IssueId),
}

/// Words before the state in "move WEB-5 to done" or "web-5 set as done".
const FILLER: [&str; 5] = ["to", "set", "mark", "as", "status"];

impl Model {
    /// Every word of `query` must appear in an item's text; items where every word starts a
    /// word come first. Within a rank: projects, views, then issues newest first. An issue key
    /// (`web-12`) puts that issue at the top. Archived items are left out.
    pub fn search(&self, query: &str, limit: usize) -> Vec<Hit> {
        let words = words(query);
        if words.is_empty() {
            return Vec::new();
        }
        let keyed = words.iter().find_map(|word| self.issue_by_key(word));
        let keys: HashMap<ProjectId, &str> = self
            .projects()
            .filter(|p| !p.archived)
            .map(|p| (p.id, p.key.as_str()))
            .collect();
        let mut found = Vec::new();
        for project in self.projects().filter(|p| !p.archived) {
            if let Some(rank) = rank(&words, &format!("{} {}", project.key, project.name)) {
                found.push((rank, 0, Reverse(0), Hit::Project(project.id)));
            }
        }
        for view in self.views() {
            if !view.archived
                && keys.contains_key(&view.project)
                && let Some(rank) = rank(&words, &view.name)
            {
                found.push((rank, 1, Reverse(0), Hit::View(view.id)));
            }
        }
        // ponytail: a linear scan that lowercases each title per keystroke; ~2 ms at 10k
        // issues. Cache lowercased titles per model version if the 30 ms budget gets tight.
        for issue in self.issues() {
            let Some(key) = keys.get(&issue.project) else {
                continue;
            };
            if issue.archived || keyed == Some(issue.id) {
                continue;
            }
            let text = match issue.number {
                0 => issue.title.clone(),
                number => format!("{key}-{number} {}", issue.title),
            };
            if let Some(rank) = rank(&words, &text) {
                found.push((rank, 2, Reverse(issue.number), Hit::Issue(issue.id)));
            }
        }
        found.sort_by_key(|&(rank, kind, newest, _)| (rank, kind, newest));
        keyed
            .map(Hit::Issue)
            .into_iter()
            .chain(found.into_iter().map(|(.., hit)| hit))
            .take(limit)
            .collect()
    }

    /// "move WEB-5 to in progress", "web-5 done": an issue key plus the name, or the start of
    /// the name, of one of its project's states.
    pub fn move_intent(&self, query: &str) -> Option<(IssueId, WorkflowStateId)> {
        let words = words(query);
        let (at, issue) = words
            .iter()
            .enumerate()
            .find_map(|(at, word)| Some((at, self.issue_by_key(word)?)))?;
        let project = self.issue(issue)?.project;
        let rest: Vec<&str> = words
            .iter()
            .enumerate()
            .filter(|&(i, word)| i != at && word != "move")
            .map(|(_, word)| word.as_str())
            .collect();
        let states: Vec<(String, WorkflowStateId)> = self
            .states()
            .filter(|s| s.project == project)
            .map(|s| (s.name.to_lowercase().replace(' ', ""), s.id))
            .collect();
        // "to do" is the Todo state before it is "to" + the start of "Done".
        let joined = rest.concat();
        if let Some(&(_, state)) = states.iter().find(|(name, _)| *name == joined) {
            return Some((issue, state));
        }
        let wanted: String = rest
            .iter()
            .skip_while(|word| FILLER.contains(word))
            .copied()
            .collect();
        if wanted.is_empty() {
            return None;
        }
        let mut starts = states.iter().filter(|(name, _)| name.starts_with(&wanted));
        match (starts.next(), starts.next()) {
            (Some(&(_, state)), None) => Some((issue, state)),
            _ => None,
        }
    }

    /// The live issue a word like `web-12` names.
    fn issue_by_key(&self, word: &str) -> Option<IssueId> {
        let (key, number) = word.rsplit_once('-')?;
        // 0 is a pending issue that has no number yet.
        let number: u32 = number.parse().ok().filter(|n| *n != 0)?;
        let project = self
            .projects()
            .find(|p| !p.archived && p.key.eq_ignore_ascii_case(key))?
            .id;
        self.issues()
            .find(|i| i.project == project && i.number == number && !i.archived)
            .map(|i| i.id)
    }
}

fn words(query: &str) -> Vec<String> {
    query.split_whitespace().map(str::to_lowercase).collect()
}

/// 0 when every word starts a word of `text`, 1 when every word is somewhere in it.
fn rank(words: &[String], text: &str) -> Option<u8> {
    let text = text.to_lowercase();
    let mut rank = 0;
    for word in words {
        let mut at = text
            .match_indices(word.as_str())
            .map(|(at, _)| at)
            .peekable();
        at.peek()?;
        let starts = at.any(|at| {
            !text[..at]
                .chars()
                .next_back()
                .is_some_and(char::is_alphanumeric)
        });
        if !starts {
            rank = 1;
        }
    }
    Some(rank)
}
