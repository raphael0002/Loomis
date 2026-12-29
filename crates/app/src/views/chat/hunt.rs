//! Looking for messages: words, whose they are, where, with files, and before which day. The
//! server looks through everything this person may read; until it answers, and without a
//! connection, the messages on this computer are what there is.
use std::{ops::Range, time::Duration};

use domain::{ChannelId, Day, UserId};
use gpui_kit::{
    AnyElement, Div, FontWeight, HighlightStyle, Rgba, SharedString, StyledText, Task, Window, div,
    prelude::*,
};
use protocol::{MessageRow, MessageSearch, MessagesFound};

use super::{Workspace, channel_title, create::Pick};
use crate::{
    icons::Icon,
    scale::px,
    theme::Palette,
    ui::{
        self,
        tokens::{self, PageColors},
    },
    views::{
        panel::Aim,
        people::kit,
        picker::{Picker, Value},
        planning::{date_text, ms_at, plain, today},
        project_header::avatar_slots,
    },
};

/// How long typing rests before the server is asked.
const TYPING: Duration = Duration::from_millis(220);
/// Characters before the first found word, so that it is in the two lines a row has.
const LEAD: usize = 24;

/// What narrows a search besides its words.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(super) struct Narrow {
    pub(super) from: Option<UserId>,
    pub(super) channel: Option<ChannelId>,
    pub(super) files: bool,
    pub(super) before: Option<Day>,
}

impl Narrow {
    pub(super) fn any(&self) -> bool {
        *self != Self::default()
    }

    /// Whether a message on this computer passes.
    pub(super) fn lets(&self, message: &MessageRow) -> bool {
        let before = self.before.and_then(|day| ms_at(day, 0));
        self.from.is_none_or(|from| message.author == from)
            && self
                .channel
                .is_none_or(|channel| message.channel == channel)
            && (!self.files || !message.files.is_empty())
            && before.is_none_or(|before| message.created_ms < before)
    }
}

/// Where the server is with what was asked last.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(super) enum Look {
    /// Nothing was asked: there is too little to look for.
    #[default]
    Idle,
    Out,
    Here,
    /// There was no answer.
    Lost,
}

#[derive(Default)]
pub(super) struct Hunt {
    pub(super) narrow: Narrow,
    pub(super) look: Look,
    /// What the server found, the newest first.
    pub(super) found: Vec<MessageRow>,
    pub(super) more: bool,
    asking: Option<Task<()>>,
}

/// What `text` asks for beside its words, once such a word is whole: "from:", "in:", "before:"
/// and "has:file". And the text without it.
fn asked_by(text: &str) -> Option<(Chip, String)> {
    let kept = text.trim_end();
    let word = kept.rsplit(char::is_whitespace).next()?;
    let chip = match word.to_lowercase().as_str() {
        "from:" => Chip::From,
        "in:" => Chip::In,
        "before:" => Chip::Before,
        "has:file" | "has:files" => Chip::Files,
        _ => return None,
    };
    Some((chip, kept[..kept.len() - word.len()].to_owned()))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Chip {
    From,
    In,
    Files,
    Before,
}

/// Where words of `text` begin as one of `query` does.
fn marks(text: &str, query: &str) -> Vec<Range<usize>> {
    let wanted: Vec<String> = query
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect();
    let mut found = Vec::new();
    let mut from = None;
    let ends = text.char_indices().chain([(text.len(), ' ')]);
    for (at, c) in ends {
        match (from, c.is_alphanumeric()) {
            (None, true) => from = Some(at),
            (Some(start), false) => {
                let word = text[start..at].to_lowercase();
                if wanted.iter().any(|w| word.starts_with(w.as_str())) {
                    found.push(start..at);
                }
                from = None;
            }
            _ => {}
        }
    }
    found
}

/// `text` from a little before the first word of `query` in it, with those words in `ink`.
pub(super) fn line(text: &str, query: &str, ink: Rgba) -> StyledText {
    let style = HighlightStyle {
        color: Some(ink.into()),
        font_weight: Some(FontWeight::SEMIBOLD),
        ..HighlightStyle::default()
    };
    let first = marks(text, query).first().map_or(0, |mark| mark.start);
    let near = text[..first].char_indices().rev().nth(LEAD);
    let text = match near {
        // From the word that begins there.
        Some((at, _)) => {
            let word = text[at..first].find(' ').map_or(at, |space| at + space + 1);
            format!("…{}", &text[word..])
        }
        None => text.to_owned(),
    };
    let marks: Vec<_> = (marks(&text, query).into_iter())
        .map(|mark| (mark, style))
        .collect();
    StyledText::new(text).with_highlights(marks)
}

impl Workspace {
    fn hunt_mut(&mut self) -> Option<&mut Hunt> {
        Some(&mut self.chat.as_mut()?.hunt)
    }

    /// The words changed: a filter among them becomes one, and the rest is looked for.
    pub(super) fn hunt_typed(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(chat) = &mut self.chat else {
            return;
        };
        let asked = asked_by(text).filter(|_| chat.tab == super::Tab::Messages);
        let words = asked.as_ref().map_or(text, |(_, rest)| rest);
        let query = words.trim().to_lowercase();
        if query == chat.query && asked.is_none() {
            return;
        }
        chat.query = query;
        if let Some((chip, rest)) = asked {
            chat.search
                .clone()
                .update(cx, |search, cx| search.set_value(rest, window, cx));
            self.press_chip(chip, window, cx);
        }
        self.look(cx);
    }

    /// Asks the server for what is looked for now. What it said before stays until it answers.
    fn look(&mut self, cx: &mut Context<Self>) {
        self.look_from(0, cx);
    }

    fn look_from(&mut self, skip: usize, cx: &mut Context<Self>) {
        cx.notify();
        let Some(chat) = &mut self.chat else {
            return;
        };
        let (narrow, text) = (chat.hunt.narrow, chat.query.clone());
        chat.hunt.asking = None;
        let enough = domain::file_words(&text).is_some()
            || text.is_empty() && (narrow.from.is_some() || narrow.files);
        if !enough || chat.tab != super::Tab::Messages {
            chat.hunt = Hunt {
                narrow,
                ..Hunt::default()
            };
            return;
        }
        chat.hunt.look = Look::Out;
        let asked = MessageSearch {
            text,
            channel: narrow.channel,
            from: narrow.from,
            files: narrow.files,
            before_ms: narrow.before.and_then(|day| ms_at(day, 0)),
            skip: u32::try_from(skip).unwrap_or(u32::MAX),
        };
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TYPING).await;
            let answer = this.update(cx, |this, _| {
                this.engine.ask(async move |auth, token, workspace| {
                    auth.message_search(&token, workspace, &asked).await
                })
            });
            let Ok(answer) = answer else {
                return;
            };
            let found = answer.await.ok().and_then(Result::ok);
            // The window may be gone, and nobody waits for the answer then.
            let _ = this.update(cx, |this, cx| {
                if let Some(hunt) = this.hunt_mut() {
                    hunt.answered(skip, found);
                }
                cx.notify();
            });
        });
        if let Some(hunt) = self.hunt_mut() {
            hunt.asking = Some(task);
        }
    }

    pub(super) fn look_further(&mut self, cx: &mut Context<Self>) {
        let here = self.hunt_mut().map_or(0, |hunt| hunt.found.len());
        self.look_from(here, cx);
    }

    fn narrow(&mut self, change: impl FnOnce(&mut Narrow), cx: &mut Context<Self>) {
        if let Some(hunt) = self.hunt_mut() {
            change(&mut hunt.narrow);
        }
        self.look(cx);
    }

    /// Looks in the open channel only.
    pub(super) fn search_this_channel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.chat.as_ref().and_then(|chat| chat.open);
        self.narrow(|narrow| narrow.channel = open, cx);
        self.show_tab_for_search(window, cx);
    }

    /// Nothing is looked for any more.
    pub(super) fn end_hunt(&mut self) {
        if let Some(chat) = &mut self.chat {
            chat.query.clear();
            chat.hunt = Hunt::default();
        }
    }

    fn press_chip(&mut self, chip: Chip, window: &mut Window, cx: &mut Context<Self>) {
        match chip {
            Chip::Files => self.narrow(|narrow| narrow.files = !narrow.files, cx),
            Chip::From => self.pick_writer(window, cx),
            Chip::In => self.pick_place(window, cx),
            Chip::Before => {
                self.show_picker(Aim::Chat(Pick::Before), window, cx, |window, cx| {
                    Picker::new("Before", Vec::new(), None, window, cx).dated(None, Value::Due, cx)
                });
            }
        }
    }

    fn pick_writer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (choices, slots) = {
            let model = self.engine.model();
            let mut people: Vec<_> = model.members().collect();
            people.sort_by(|a, b| a.name.cmp(&b.name));
            let choices: Vec<_> = (people.into_iter())
                .map(|m| plain(m.name.clone(), Value::Assignee(Some(m.user))))
                .collect();
            (choices, avatar_slots(&model))
        };
        self.show_picker(Aim::Chat(Pick::Writer), window, cx, |window, cx| {
            Picker::new("From", choices, None, window, cx).faces(slots)
        });
    }

    fn pick_place(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let choices: Vec<_> = {
            let model = self.engine.model();
            let mut places: Vec<_> = (model.channels().into_iter())
                .filter(|row| !row.archived)
                .map(|row| (channel_title(&model, row), row.id))
                .collect();
            places.sort();
            let places = places.into_iter();
            places
                .map(|(name, id)| plain(name, Value::Channel(id)))
                .collect()
        };
        self.show_picker(Aim::Chat(Pick::Place), window, cx, |window, cx| {
            Picker::new("In", choices, None, window, cx)
        });
    }

    /// What a chip's picker answered.
    pub(super) fn hunt_picked(
        &mut self,
        value: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The button that asked is a chip now.
        if let Some(chat) = &self.chat {
            let search = chat.search.clone();
            search.update(cx, |search, cx| search.focus(window, cx));
        }
        self.narrow(
            |narrow| match value {
                Value::Assignee(from) => narrow.from = from,
                Value::Channel(channel) => narrow.channel = Some(channel),
                Value::Due(day) => narrow.before = day,
                _ => {}
            },
            cx,
        );
    }
}

impl Hunt {
    fn answered(&mut self, skip: usize, found: Option<MessagesFound>) {
        self.asking = None;
        let Some(found) = found else {
            self.look = Look::Lost;
            return;
        };
        self.found.truncate(skip);
        self.found.extend(found.messages);
        self.more = found.more;
        self.look = Look::Here;
    }

    /// What the list tells of itself.
    pub(super) fn note(&self) -> Option<&'static str> {
        match self.look {
            Look::Idle => Some("Type a little more to look through every message."),
            Look::Out => Some("Looking through every message…"),
            Look::Here => None,
            Look::Lost => Some("No connection. These are the messages on this computer."),
        }
    }
}

/// The filters under the search field, those that are set with a way to take them out.
pub(super) fn chips(this: &Workspace, p: &Palette, cx: &mut Context<Workspace>) -> Option<Div> {
    let chat = this.chat.as_ref()?;
    let narrow = chat.hunt.narrow;
    if chat.tab != super::Tab::Messages || chat.query.is_empty() && !narrow.any() {
        return None;
    }
    let page = tokens::page(p.mode);
    let model = this.engine.model();
    let from = narrow.from.map(|user| {
        let name = model.member(user).map(|member| member.name.clone());
        format!("From {}", name.unwrap_or_else(|| "someone".to_owned()))
    });
    let place = narrow.channel.map(|id| {
        let name = model.channel(id).map(|row| channel_title(&model, row));
        format!("In {}", name.unwrap_or_else(|| "a channel".to_owned()))
    });
    let before = (narrow.before).map(|day| format!("Before {}", date_text(day, today())));
    let files = narrow.files.then(|| "Has files".to_owned());
    let chips = [
        (Chip::From, "From", Icon::User, from),
        (Chip::In, "In", Icon::Hash, place),
        (Chip::Files, "Has files", Icon::Attach, files),
        (Chip::Before, "Before", Icon::Calendar, before),
    ];
    drop(model);
    let chips = chips.map(|(which, name, icon, set)| chip(which, (name, icon), set, &page, cx));
    Some(div().flex().flex_wrap().gap(px(6.)).children(chips))
}

fn chip(
    which: Chip,
    (name, icon): (&'static str, Icon),
    set: Option<String>,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let id = SharedString::from(format!(
        "chat-hunt-{}",
        name.to_lowercase().replace(' ', "-")
    ));
    if let Some(text) = set {
        let take_out = move |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
            this.narrow(
                |narrow| match which {
                    Chip::From => narrow.from = None,
                    Chip::In => narrow.channel = None,
                    Chip::Files => narrow.files = false,
                    Chip::Before => narrow.before = None,
                },
                cx,
            );
        };
        return kit::chip(id, (&text, &text), page, take_out, cx).into_any_element();
    }
    let press = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
        this.press_chip(which, window, cx);
    };
    kit::button(
        id,
        format!("Only: {}", name.to_lowercase()),
        page,
        press,
        cx,
    )
    .h(px(28.))
    .px(px(9.))
    .rounded(px(8.))
    .child(ui::icon(icon, 12., page.mu))
    .child(name)
    .into_any_element()
}

#[cfg(test)]
mod tests;
