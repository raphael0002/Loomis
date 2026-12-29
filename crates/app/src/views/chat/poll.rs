//! Polls: the dialog that asks one, and how it stands under its question.
use std::collections::HashMap;

use client::now_ms;
use domain::{
    DomainError, MessageId, POLL_OPTION_MAX, POLL_OPTIONS_MAX, POLL_OPTIONS_MIN, POLL_QUESTION_MAX,
    UserId, can_close_poll, can_vote, poll_open, poll_options, poll_question,
};
use gpui_kit::{
    AnyElement, Context, Div, Entity, Focusable, FontWeight, Role, SharedString, Stateful,
    Subscription, Toggled, Window,
    component::input::{InputEvent, InputState},
    div,
    prelude::*,
    relative, transparent_black,
};
use protocol::{MessageRow, Op};

use super::{
    Place, Side, Spot, Workspace,
    create::{field, labelled, setting},
    later::{When, at_text},
    side_of, who,
};
use crate::{
    icons::Icon,
    scale::px,
    theme::{self, Palette},
    ui::{
        self,
        tokens::{self, PageColors},
    },
    views::{
        confirm::{self, Question},
        people::kit,
    },
};

pub(super) struct Dialog {
    ends: kit::Ends,
    place: Place,
    question: Entity<InputState>,
    /// The last one is empty until there are as many as there can be.
    options: Vec<Entity<InputState>>,
    many: bool,
    secret: bool,
    ends_ms: Option<i64>,
    wrong: Option<SharedString>,
    events: Vec<Subscription>,
}

impl Dialog {
    /// Whether closing it would lose something written.
    pub(super) fn typed(&self, cx: &gpui_kit::App) -> bool {
        let mut fields = std::iter::once(&self.question).chain(&self.options);
        fields.any(|field| !field.read(cx).value().trim().is_empty())
    }
}

/// An option under its question.
struct Choice {
    text: String,
    votes: u32,
    mine: bool,
    /// "Ada, Ben and 2 more", unless nobody learns it.
    names: String,
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "each is one independent thing about the poll"
)]
pub(super) struct Shown {
    choices: Vec<Choice>,
    many: bool,
    open: bool,
    voters: u32,
    may_vote: bool,
    may_end: bool,
    /// "3 votes · Names are hidden · Ends tomorrow at 9:00 am".
    line: String,
}

/// How the poll under `message` stands for this person.
pub(super) fn read(
    model: &client::Model,
    slots: &HashMap<UserId, ui::Face>,
    message: &MessageRow,
) -> Option<Shown> {
    let poll = message.poll.as_ref().filter(|_| !message.deleted)?;
    let mine = model.my_vote(poll);
    let open = poll_open(poll.closed, poll.ends_ms, now_ms());
    let names = |users: &[UserId]| {
        let name = |user: &UserId| {
            if *user == model.me() {
                "You".to_owned()
            } else {
                who(model, slots, *user).name
            }
        };
        super::message::names_of(users.iter().map(name).collect())
    };
    let choices = poll.options.iter().zip(0u8..).map(|(option, at)| Choice {
        text: option.text.clone(),
        votes: option.votes,
        mine: mine.contains(&at),
        names: if poll.secret {
            String::new()
        } else {
            names(&option.users)
        },
    });
    let mut parts = vec![match poll.voters {
        0 => "No votes yet".to_owned(),
        1 => "1 person voted".to_owned(),
        count => format!("{count} people voted"),
    }];
    if poll.many && open {
        parts.push("Choose as many as you like".to_owned());
    }
    if poll.secret {
        parts.push("Names are hidden".to_owned());
    }
    match poll.ends_ms {
        _ if !open => parts.push("Ended".to_owned()),
        Some(at) => parts.push(format!("Ends {}", at_text(at))),
        None => {}
    }
    let actor = model.actor(None).zip(model.room(message.channel));
    Some(Shown {
        choices: choices.collect(),
        many: poll.many,
        open,
        voters: poll.voters,
        may_vote: open && actor.is_some_and(|(actor, room)| can_vote(&actor, room)),
        may_end: open
            && actor.is_some_and(|(actor, room)| can_close_poll(&actor, room, message.author)),
        line: parts.join(" \u{b7} "),
    })
}

impl Shown {
    pub(super) fn label(&self) -> String {
        let choices = self.choices.iter().map(|choice| {
            let mine = if choice.mine { ", your choice" } else { "" };
            format!("{}, {}{mine}", choice.text, votes(choice.votes))
        });
        let choices: Vec<_> = choices.collect();
        format!("Poll. {}. {}", choices.join(". "), self.line)
    }
}

fn votes(count: u32) -> String {
    match count {
        1 => "1 vote".to_owned(),
        count => format!("{count} votes"),
    }
}

impl Workspace {
    fn polling(&mut self) -> Option<&mut Dialog> {
        self.chat.as_mut()?.poll.as_mut()
    }

    fn poll_option(
        at: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<InputState>, Subscription) {
        let hint = format!("Option {}", at + 1);
        let option = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        let events = cx.subscribe_in(&option, window, |this, _, event, window, cx| match event {
            InputEvent::Change => this.poll_changed(window, cx),
            InputEvent::PressEnter { .. } => window.focus_next(cx),
            InputEvent::Focus | InputEvent::Blur => {}
        });
        (option, events)
    }

    /// Asks for a question and its options, for `side`'s conversation.
    pub(super) fn open_poll(&mut self, side: Side, window: &mut Window, cx: &mut Context<Self>) {
        let Some(place) = self.writing_place(side) else {
            return;
        };
        let question =
            cx.new(|cx| InputState::new(window, cx).placeholder("What do you want to know?"));
        let mut events =
            vec![cx.subscribe_in(
                &question,
                window,
                |this, _, event, window, cx| match event {
                    InputEvent::Change => this.poll_changed(window, cx),
                    InputEvent::PressEnter { .. } => window.focus_next(cx),
                    InputEvent::Focus | InputEvent::Blur => {}
                },
            )];
        let mut options = Vec::new();
        for at in 0..POLL_OPTIONS_MIN {
            let (option, heard) = Self::poll_option(at, window, cx);
            options.push(option);
            events.push(heard);
        }
        let ends = kit::Ends {
            first: question.focus_handle(cx),
            ..kit::Ends::new(cx)
        };
        let back = window.focused(cx);
        question.update(cx, |question, cx| question.focus(window, cx));
        if let Some(chat) = &mut self.chat {
            chat.menu.close();
            chat.back = back;
            chat.poll = Some(Dialog {
                ends,
                place,
                question,
                options,
                many: false,
                secret: false,
                ends_ms: None,
                wrong: None,
                events,
            });
        }
        cx.notify();
    }

    /// Keeps an empty option at the end while there may be more.
    fn poll_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.polling() else {
            return;
        };
        dialog.wrong = None;
        let count = dialog.options.len();
        let full = |option: &Entity<InputState>| !option.read(cx).value().trim().is_empty();
        if count < POLL_OPTIONS_MAX && dialog.options.iter().all(full) {
            let (option, heard) = Self::poll_option(count, window, cx);
            if let Some(dialog) = self.polling() {
                dialog.options.push(option);
                dialog.events.push(heard);
            }
        }
        cx.notify();
    }

    pub(super) fn end_poll_at(&mut self, at: Option<i64>, cx: &mut Context<Self>) {
        if let Some(dialog) = self.polling() {
            dialog.ends_ms = at;
            cx.notify();
        }
    }

    fn save_poll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.chat.as_ref().and_then(|chat| chat.poll.as_ref()) else {
            return;
        };
        let question = dialog.question.read(cx).value();
        let options = dialog.options.iter().map(|option| option.read(cx).value());
        let options: Vec<_> = options.collect();
        let checked = match (poll_question(&question), poll_options(&options)) {
            (Err(DomainError::EmptyMessage), _) => Err("Write a question.".to_owned()),
            (Err(_), _) => Err(format!(
                "A question can have at most {POLL_QUESTION_MAX} letters."
            )),
            (_, Err(DomainError::EmptyName)) => Err("Write at least two options.".to_owned()),
            (_, Err(DomainError::SameOptionTwice)) => Err("Two options say the same.".to_owned()),
            (_, Err(_)) => Err(format!(
                "An option can have at most {POLL_OPTION_MAX} letters."
            )),
            (Ok(question), Ok(options)) => Ok((question.to_owned(), options)),
        };
        let past = dialog.ends_ms.is_some_and(|at| at <= now_ms());
        let checked = match checked {
            Ok(_) if past => Err("The end is over already. Choose another.".to_owned()),
            checked => checked,
        };
        let (question, options) = match checked {
            Ok(checked) => checked,
            Err(wrong) => {
                if let Some(dialog) = self.polling() {
                    dialog.wrong = Some(wrong.into());
                }
                return cx.notify();
            }
        };
        let place = dialog.place;
        let op = Op::PostPoll {
            id: super::message_id(),
            channel: place.0,
            thread: place.1,
            question,
            options,
            many: dialog.many,
            secret: dialog.secret,
            ends_ms: dialog.ends_ms,
        };
        if !self.can_write(cx) || !self.mutate(op, cx) {
            return;
        }
        self.close_chat_popup(window, cx);
        if let Some(chat) = &self.chat {
            chat.log(side_of(place)).to_end();
        }
    }

    /// Chooses option `at` of poll `id`, or takes the choice back.
    fn vote(&mut self, id: MessageId, at: u8, cx: &mut Context<Self>) {
        let chosen = {
            let model = self.engine.model();
            let poll = model.message(id).and_then(|message| message.poll.as_ref());
            let Some(poll) = poll else {
                return;
            };
            let mut chosen = model.my_vote(poll);
            if chosen.contains(&at) {
                chosen.retain(|other| *other != at);
            } else if poll.many {
                chosen.push(at);
                chosen.sort_unstable();
            } else {
                chosen = vec![at];
            }
            chosen
        };
        self.mutate(Op::Vote { id, chosen }, cx);
    }

    fn ask_to_end_poll(id: MessageId, window: &mut Window, cx: &mut Context<Self>) {
        let question = Question {
            title: "End this poll?".to_owned(),
            text: "Nobody can vote any more. The result stays. This cannot be undone.".to_owned(),
            verb: "End poll",
            icon: Icon::Bars,
        };
        let yes = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            this.mutate(Op::ClosePoll { id }, cx);
        };
        confirm::ask(question, yes, window, cx);
    }
}

/// The options under a poll's question, with their votes.
pub(super) fn card(
    shown: &Shown,
    (side, id): Spot,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let best = shown.choices.iter().map(|choice| choice.votes).max();
    let rows = shown.choices.iter().zip(0u8..).map(|(choice, at)| {
        let wins = !shown.open && choice.votes > 0 && Some(choice.votes) == best;
        option_row(shown, (choice, at, wins), (side, id), &page, cx)
    });
    let rows: Vec<_> = rows.collect();
    let end = shown.may_end.then(|| {
        let key = SharedString::from(format!("chat-poll-end-{}-{id}", side.name()));
        let press = move |_: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
            Workspace::ask_to_end_poll(id, window, cx);
        };
        kit::pressable(key, "End poll".into(), press, cx)
            .debug_selector(|| "chat-poll-end".to_owned())
            .px(px(6.))
            .rounded(px(6.))
            .border_1()
            .border_color(transparent_black())
            .text_size(px(12.))
            .text_color(page.tx2)
            .hover(|button| button.bg(page.hov))
            .child("End poll")
    });
    div()
        .w_full()
        .max_w(px(480.))
        .p(px(10.))
        .rounded(px(12.))
        .border_1()
        .border_color(page.b1)
        .bg(page.card)
        .flex()
        .flex_col()
        .gap(px(6.))
        .children(rows)
        .child(
            div()
                .px(px(4.))
                .pt(px(2.))
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(12.))
                .text_color(page.mu)
                .child(div().flex_1().min_w_0().child(shown.line.clone()))
                .children(end),
        )
}

fn option_row(
    shown: &Shown,
    (choice, at, wins): (&Choice, u8, bool),
    (side, id): Spot,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    // A u32 of people fits a f32 closely enough for a bar.
    #[expect(clippy::cast_precision_loss, reason = "the length of a bar")]
    let share = choice.votes as f32 / shown.voters.max(1) as f32;
    let mut label = format!("{}, {}", choice.text, votes(choice.votes));
    if !choice.names.is_empty() {
        label.extend([": ", &choice.names]);
    }
    let fill = if choice.mine { page.acc_fill } else { page.b4 };
    let mark = div()
        .size(px(16.))
        .flex_none()
        .rounded(if shown.many { px(5.) } else { px(8.) })
        .border_1()
        .border_color(if choice.mine { page.acc_fill } else { page.b4 })
        .when(choice.mine, |mark| mark.bg(page.acc_fill))
        .flex()
        .items_center()
        .justify_center()
        .when(choice.mine, |mark| {
            mark.child(ui::icon(Icon::Check, 11., page.onpri))
        });
    let weight = if wins || choice.mine {
        FontWeight::MEDIUM
    } else {
        FontWeight::NORMAL
    };
    let (hov, edge) = (page.hov, tokens::FOCUS_RING);
    div()
        .id(SharedString::from(format!(
            "chat-poll-{}-{id}-{at}",
            side.name()
        )))
        .debug_selector(move || format!("chat-poll-option-{at}"))
        .role(if shown.many {
            Role::CheckBox
        } else {
            Role::RadioButton
        })
        .aria_label(label)
        .aria_toggled(Toggled::from(choice.mine))
        .px(px(8.))
        .py(px(7.))
        .rounded(px(9.))
        .border_1()
        .border_color(transparent_black())
        .flex()
        .flex_col()
        .gap(px(6.))
        .when(shown.may_vote, |row| {
            row.tab_index(0)
                .cursor_pointer()
                .hover(move |row| row.bg(hov))
                .active(|row| row.opacity(tokens::PRESSED))
                .focus_visible(move |row| row.border_color(edge))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.vote(id, at, cx);
                }))
        })
        .child(
            div()
                .flex()
                .items_start()
                .gap(px(9.))
                .text_size(px(13.5))
                .text_color(page.tx)
                .child(div().pt(px(2.)).child(mark))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .font_weight(weight)
                        .child(choice.text.clone()),
                )
                .child(
                    div()
                        .flex_none()
                        .text_size(px(12.))
                        .font_features(theme::tabular())
                        .text_color(page.mu)
                        .child(choice.votes.to_string()),
                ),
        )
        .child(
            div()
                .h(px(4.))
                .ml(px(25.))
                .rounded_full()
                .bg(page.hov)
                .child(div().h_full().w(relative(share)).rounded_full().bg(fill)),
        )
        .when(!choice.names.is_empty(), |row| {
            row.child(
                div()
                    .ml(px(25.))
                    .truncate()
                    .text_size(px(12.))
                    .text_color(page.mu)
                    .child(choice.names.clone()),
            )
        })
}

/// How the poll being made is answered.
fn rules(dialog: &Dialog, page: &PageColors, cx: &mut Context<Workspace>) -> [AnyElement; 2] {
    let many = |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
        if let Some(dialog) = this.polling() {
            dialog.many = !dialog.many;
            cx.notify();
        }
    };
    let secret = |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
        if let Some(dialog) = this.polling() {
            dialog.secret = !dialog.secret;
            cx.notify();
        }
    };
    let many = setting(
        ("poll-many", dialog.many),
        ("Several answers", "People can choose more than one option."),
        page,
        many,
        cx,
    );
    let secret = setting(
        ("poll-secret", dialog.secret),
        (
            "Hide names",
            "Everyone sees the numbers, nobody sees who chose what.",
        ),
        page,
        secret,
        cx,
    );
    [many.into_any_element(), secret.into_any_element()]
}

/// The dialog that makes a poll, over the page.
pub(super) fn layer(
    this: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let p = theme::palette(cx);
    let page = tokens::page(p.mode);
    let dialog = this.chat.as_ref()?.poll.as_ref()?;
    let question = field(&dialog.question, "Question", false, &page, window, cx);
    let options = dialog
        .options
        .iter()
        .map(|option| field(option, "Option", false, &page, window, cx).into_any_element());
    let options: Vec<_> = options.collect();
    let ends = dialog
        .ends_ms
        .map_or_else(|| "When I end it".to_owned(), at_text);
    let pick = |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
        this.ask_when(When::PollEnd, window, cx);
    };
    let clear = dialog.ends_ms.map(|_| {
        let press = |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
            this.end_poll_at(None, cx);
        };
        kit::button("poll-no-end", "No end time", &page, press, cx).child("No end time")
    });
    let foot = div()
        .flex()
        .justify_end()
        .gap(px(8.))
        .child(kit::button("poll-cancel", "Cancel", &page, kit::close, cx).child("Cancel"))
        .child(
            kit::primary("poll-save", "Ask", &page, Workspace::save_poll, cx)
                .track_focus(&dialog.ends.last)
                .child("Ask"),
        );
    let fields = div()
        .flex()
        .flex_col()
        .gap(px(14.))
        .child(labelled("Question", question))
        .child(labelled(
            "Options",
            div().flex().flex_col().gap(px(6.)).children(options),
        ))
        .children(rules(dialog, &page, cx))
        .child(labelled(
            "Ends",
            div()
                .flex()
                .gap(px(8.))
                .child(kit::select("poll-ends", "Ends", ends, &page, pick, cx))
                .children(clear),
        ))
        .children(
            dialog
                .wrong
                .clone()
                .map(|wrong| ui::field_error("poll-wrong", wrong, &p)),
        );
    let body = div()
        .min_h_0()
        .p(px(20.))
        .flex()
        .flex_col()
        .gap(px(16.))
        .child(
            div()
                .id("poll-title")
                .role(Role::Heading)
                .aria_label("New poll")
                .flex_none()
                .text_size(px(17.))
                .font_weight(FontWeight::SEMIBOLD)
                .child("New poll"),
        )
        .child(
            crate::components::scroller::Scroller::new(
                "poll-fields",
                Role::Group,
                "The poll",
                page.menu,
            )
            .max_h(px(520.))
            .child(fields),
        )
        .child(foot);
    let shown = kit::Dialog {
        id: "poll-dialog",
        label: "New poll".into(),
        width: 440.,
        top: 0.1,
        stays: true,
    };
    Some(shown.show(&dialog.ends, body, &page, window, cx))
}
