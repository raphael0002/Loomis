//! A message's text as the app draws it: the formatting `client::format` reads, and in it the
//! people, tasks, messages and addresses that stand out.
use std::{
    cell::{RefCell, RefMut},
    collections::HashMap,
    sync::Arc,
};

use client::format;
use domain::{IssueId, MessageId, UserId, mention_handles};

use crate::{
    mentions::to_names,
    message::{Block, Span},
    screens::home::one_line,
};

/// How Loomis writes a link to a message.
const MESSAGE_LINK: &str = "loomis://message/";

/// What a text may name.
pub(crate) struct Known<P, T> {
    /// The first name behind a handle, and whether it is this person.
    pub(crate) person: P,
    /// The task behind a key.
    pub(crate) task: T,
    /// "@everyone" and "@here" tell people here.
    pub(crate) shout: bool,
}

impl<P, T> Known<P, T>
where
    P: Fn(&str) -> Option<(String, bool)>,
    T: Fn(&str) -> Option<IssueId>,
{
    pub(crate) fn read(&self, raw: &str) -> Vec<Block> {
        let blocks = format::read(raw).into_iter();
        blocks
            .map(|block| match block {
                format::Block::Text(spans) => Block::Text {
                    spans: self.spans(spans),
                },
                format::Block::Quote(spans) => Block::Quote {
                    spans: self.spans(spans),
                },
                format::Block::List { from, items } => Block::List {
                    from,
                    items: items.into_iter().map(|item| self.spans(item)).collect(),
                },
                format::Block::Code { language, text } => Block::Code { language, text },
            })
            .collect()
    }

    fn spans(&self, spans: Vec<format::Span>) -> Vec<Span> {
        let mut all = Vec::with_capacity(spans.len());
        for span in spans {
            let look = Span {
                text: String::new(),
                bold: span.bold,
                italic: span.italic,
                struck: span.struck,
                code: span.code,
                hidden: span.hidden,
                link: span.link,
                ..Span::default()
            };
            if look.code || look.link.is_some() {
                all.push(Span {
                    text: span.text,
                    ..look
                });
            } else {
                self.named(&span.text, &look, &mut all);
            }
        }
        all
    }

    /// Adds `text` in the look of `look`, cut where something in it stands out.
    fn named(&self, text: &str, look: &Span, all: &mut Vec<Span>) {
        let mut plain = String::new();
        let (mut rest, mut before) = (text, None);
        while let Some(c) = rest.chars().next() {
            let starts = !before.is_some_and(word);
            let found = match c {
                '@' if starts => self.mention(rest),
                'h' | 'l' if starts => link(rest),
                'A'..='Z' if starts => self.key(rest),
                _ => None,
            };
            let taken = if let Some((taken, span)) = found {
                if !plain.is_empty() {
                    all.push(Span {
                        text: std::mem::take(&mut plain),
                        ..look.clone()
                    });
                }
                all.push(Span {
                    bold: look.bold,
                    italic: look.italic,
                    struck: look.struck,
                    hidden: look.hidden,
                    ..span
                });
                taken
            } else {
                plain.push(c);
                c.len_utf8()
            };
            before = rest[..taken].chars().next_back();
            rest = &rest[taken..];
        }
        if !plain.is_empty() {
            all.push(Span {
                text: plain,
                ..look.clone()
            });
        }
    }

    fn mention(&self, rest: &str) -> Option<(usize, Span)> {
        let after = &rest[1..];
        let end = after.find(|c| !word(c) && !matches!(c, '.' | '-'));
        let written = &after[..end.unwrap_or(after.len())];
        let everyone = matches!(written.trim_end_matches('.'), "everyone" | "here");
        if self.shout && everyone {
            let text = format!("@{}", written.trim_end_matches('.'));
            let span = Span {
                person: true,
                me: true,
                text,
                ..Span::default()
            };
            return Some((span.text.len(), span));
        }
        let handle = mention_handles(&format!("@{written}")).pop()?;
        let (name, me) = (self.person)(&handle)?;
        let span = Span {
            text: format!("@{name}"),
            person: true,
            me,
            ..Span::default()
        };
        Some((handle.len() + 1, span))
    }

    fn key(&self, rest: &str) -> Option<(usize, Span)> {
        let dash = rest.find(|c: char| !(c.is_ascii_uppercase() || c.is_ascii_digit()))?;
        let digits = rest[dash..].strip_prefix('-')?;
        let digits = digits.bytes().take_while(u8::is_ascii_digit).count();
        let end = dash + 1 + digits;
        if digits == 0 || rest[end..].chars().next().is_some_and(word) {
            return None;
        }
        let span = Span {
            text: rest[..end].to_owned(),
            task: Some((self.task)(&rest[..end])?),
            ..Span::default()
        };
        Some((end, span))
    }
}

/// The handles in `raw` that are drawn as people: in code or an address they are only words.
pub(crate) fn drawn_handles(raw: &str) -> Vec<String> {
    let drawn = RefCell::new(Vec::new());
    let known = Known {
        person: |handle: &str| {
            drawn.borrow_mut().push(handle.to_owned());
            None
        },
        task: |_: &str| None,
        shout: false,
    };
    known.read(raw);
    drawn.into_inner()
}

/// A text as it was read, with what the names in it meant then.
pub(crate) struct Text {
    pub(crate) blocks: Vec<Block>,
    /// All of it in one line without its marks; hidden words stay hidden.
    pub(crate) line: String,
    shout: bool,
    people: Vec<(String, Option<(UserId, String)>)>,
    tasks: Vec<(String, Option<IssueId>)>,
}

impl Text {
    /// The tasks it names.
    pub(crate) fn tasks(&self) -> impl Iterator<Item = IssueId> {
        self.tasks.iter().filter_map(|(_, task)| *task)
    }
}

/// The texts of one round of drawing. One that was in the round before is not read again, unless
/// a name in it means something else now.
#[derive(Default)]
pub(crate) struct Texts {
    before: HashMap<String, Arc<Text>>,
    now: RefCell<HashMap<String, Arc<Text>>>,
}

impl Texts {
    /// Those of the next round. What this one did not draw is let go.
    pub(crate) fn next(self) -> Self {
        Self {
            before: self.now.into_inner(),
            now: RefCell::default(),
        }
    }

    pub(crate) fn read(
        &self,
        raw: &str,
        shout: bool,
        me: UserId,
        person: impl Fn(&str) -> Option<(UserId, String)>,
        task: impl Fn(&str) -> Option<IssueId>,
    ) -> Arc<Text> {
        let kept = self.now.borrow().get(raw).cloned();
        let kept = kept.or_else(|| self.before.get(raw).cloned());
        let same = |text: &Arc<Text>| {
            text.shout == shout
                && text.people.iter().all(|(name, was)| person(name) == *was)
                && text.tasks.iter().all(|(key, was)| task(key) == *was)
        };
        if let Some(text) = kept.filter(same) {
            let mut now = self.now.borrow_mut();
            now.entry(raw.to_owned())
                .or_insert_with(|| Arc::clone(&text));
            return text;
        }
        let (people, tasks) = (RefCell::default(), RefCell::default());
        let whom = |name: &str| {
            let found = person(name);
            let mut people: RefMut<'_, Vec<_>> = people.borrow_mut();
            people.push((name.to_owned(), found.clone()));
            found
        };
        let known = Known {
            person: |name: &str| whom(name).map(|(user, name)| (name, user == me)),
            task: |key: &str| {
                let found = task(key);
                let mut tasks: RefMut<'_, Vec<_>> = tasks.borrow_mut();
                tasks.push((key.to_owned(), found));
                found
            },
            shout,
        };
        let blocks = known.read(raw);
        let line = one_line(&format::plain(&to_names(raw, whom).0));
        let text = Arc::new(Text {
            blocks,
            line,
            shout,
            people: people.into_inner(),
            tasks: tasks.into_inner(),
        });
        let mut now = self.now.borrow_mut();
        now.insert(raw.to_owned(), Arc::clone(&text));
        text
    }
}

fn link(rest: &str) -> Option<(usize, Span)> {
    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    // Marks at the end belong to the sentence.
    let url = rest[..end].trim_end_matches(['.', ',', ';', ':', '!', '?', ')', '"', '\'']);
    let span = if let Some(id) = url.strip_prefix(MESSAGE_LINK) {
        Span {
            text: "a message".into(),
            message: Some(id.parse::<MessageId>().ok()?),
            ..Span::default()
        }
    } else {
        let host = url
            .strip_prefix("https://")
            .or_else(|| url.strip_prefix("http://"))?;
        if !host.starts_with(char::is_alphanumeric) {
            return None;
        }
        Span {
            text: url.to_owned(),
            link: Some(url.to_owned()),
            ..Span::default()
        }
    };
    Some((url.len(), span))
}

fn word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

#[cfg(test)]
mod tests;
