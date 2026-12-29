//! What was found in the chats.
use std::ops::Range;

use domain::{Actor, Room, UserId, can_close_poll, can_vote, poll_open};
use protocol::{MessageRow, MessageSearch, MessagesFound};

use super::View;
use crate::message::{FoundMessage, FoundMessages, Piece, Poll, PollChoice};

/// How many letters stand before the first word that was looked for.
const LEAD: usize = 24;

/// Whether `asked` says enough to look for: some words, or someone's messages, or files.
pub(crate) fn enough(asked: &MessageSearch) -> bool {
    let blank = asked.text.trim().is_empty();
    domain::file_words(&asked.text).is_some() || blank && (asked.from.is_some() || asked.files)
}

impl View<'_> {
    /// What the server found, or without an answer what is on this phone.
    pub(crate) fn found_messages(
        &self,
        asked: &MessageSearch,
        found: Option<MessagesFound>,
    ) -> FoundMessages {
        let offline = found.is_none();
        let found = found.unwrap_or_default();
        let rows: Vec<&MessageRow> = if offline {
            self.kept_here(asked)
        } else {
            found.messages.iter().collect()
        };
        let items = rows.into_iter().filter_map(|row| {
            let channel = self.model.channel(row.channel)?;
            Some(FoundMessage {
                place: self.place(channel, row.thread, row.id),
                author: self.person(row.author),
                text: pieces(&self.found_text(row), &asked.text),
                created_ms: row.created_ms,
            })
        });
        FoundMessages {
            items: items.collect(),
            more: found.more,
            offline,
            idle: false,
        }
    }

    /// The poll under a message; `me` in its chat, unless that can only be read.
    pub(super) fn poll(&self, row: &MessageRow, me: Option<(&Actor, Room)>) -> Option<Poll> {
        let poll = row.poll.as_deref().filter(|_| !row.deleted)?;
        let mine = self.model.my_vote(poll);
        let open = poll_open(poll.closed, poll.ends_ms, client::now_ms());
        let name = |user: &UserId| {
            if *user == self.model.me() {
                "You".to_owned()
            } else {
                self.first(*user)
            }
        };
        let choices = poll
            .options
            .iter()
            .zip(0u8..)
            .map(|(option, at)| PollChoice {
                text: option.text.clone(),
                votes: option.votes,
                mine: mine.contains(&at),
                names: if poll.secret {
                    Vec::new()
                } else {
                    option.users.iter().map(name).collect()
                },
            });
        Some(Poll {
            choices: choices.collect(),
            many: poll.many,
            secret: poll.secret,
            voters: poll.voters,
            open,
            ends_ms: poll.ends_ms,
            can_vote: open && me.is_some_and(|(me, room)| can_vote(me, room)),
            can_end: open && me.is_some_and(|(me, room)| can_close_poll(me, room, row.author)),
        })
    }

    fn kept_here(&self, asked: &MessageSearch) -> Vec<&MessageRow> {
        // The next part of what the server found cannot come from here.
        if asked.skip > 0 {
            return Vec::new();
        }
        let directs = self.model.directs().into_iter().map(|(row, _)| row);
        let channels = self.model.channels().into_iter().chain(directs);
        let mut rows: Vec<_> = channels
            .filter(|channel| asked.channel.is_none_or(|only| only == channel.id))
            .flat_map(|channel| self.model.messages(channel.id))
            .filter(|row| !row.deleted && row.event.is_none())
            .filter(|row| asked.from.is_none_or(|from| row.author == from))
            .filter(|row| !asked.files || !row.files.is_empty())
            .filter(|row| asked.before_ms.is_none_or(|before| row.created_ms < before))
            .filter(|row| holds(&self.found_text(row), &asked.text))
            .collect();
        rows.sort_by_key(|row| std::cmp::Reverse((row.created_ms, row.id)));
        rows
    }

    /// The words of a message, or without any what its files are called.
    fn found_text(&self, row: &MessageRow) -> String {
        if row.files.is_empty() || !row.text.is_empty() {
            return self.said(row);
        }
        let names: Vec<_> = row.files.iter().map(|file| file.name.as_str()).collect();
        names.join(", ")
    }
}

fn wanted(query: &str) -> Vec<String> {
    query
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// Where words of `text` begin as one of `wanted` does, and with which.
fn marks(text: &str, wanted: &[String]) -> Vec<(Range<usize>, usize)> {
    let mut found = Vec::new();
    let mut from = None;
    for (at, c) in text.char_indices().chain([(text.len(), ' ')]) {
        match (from, c.is_alphanumeric()) {
            (None, true) => from = Some(at),
            (Some(start), false) => {
                let word = text[start..at].to_lowercase();
                let which = wanted.iter().position(|w| word.starts_with(w.as_str()));
                found.extend(which.map(|which| (start..at, which)));
                from = None;
            }
            _ => {}
        }
    }
    found
}

/// Whether every word of `query` begins a word of `text`.
fn holds(text: &str, query: &str) -> bool {
    let wanted = wanted(query);
    (0..wanted.len()).all(|which| !marks(text, &wanted[which..=which]).is_empty())
}

/// `text` from a little before the first word of `query` in it, with those words apart.
fn pieces(text: &str, query: &str) -> Vec<Piece> {
    let wanted = wanted(query);
    let first = marks(text, &wanted).first().map_or(0, |(at, _)| at.start);
    let near = text[..first].char_indices().rev().nth(LEAD);
    let text = near.map_or_else(
        || text.to_owned(),
        // From the word that begins there.
        |(at, _)| {
            let word = text[at..first].find(' ').map_or(at, |space| at + space + 1);
            format!("…{}", &text[word..])
        },
    );
    let mut pieces = Vec::new();
    let mut done = 0;
    let mut cut = |to: usize, hit| {
        if to > done {
            let text = text[done..to].to_owned();
            pieces.push(Piece { text, hit });
            done = to;
        }
    };
    for (mark, _) in marks(&text, &wanted) {
        cut(mark.start, false);
        cut(mark.end, true);
    }
    cut(text.len(), false);
    pieces
}

#[cfg(test)]
mod tests;
