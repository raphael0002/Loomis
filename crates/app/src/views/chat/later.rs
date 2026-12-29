//! What comes back by itself: messages sent at a time, and messages someone wants to be told of
//! again.
use std::rc::Rc;

use client::now_ms;
use domain::{Day, LATER_MAX_MS, MessageId, Moment, parse_clock, parse_moment};
use gpui_kit::{
    AnyElement, ClipboardItem, Context, Div, FontWeight, Role, SharedString, Window, div,
    prelude::*, transparent_black,
};
use protocol::{Op, ScheduledMessageRow};

use super::{Place, Tab, Workspace, create::Pick, place_name, side_of, tool};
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
        picker::{Picker, Typed, Value},
        planning::{clock_at, day_and_minute, day_at, day_text, ms_at, plain, today},
    },
};

/// What a day and a time are picked for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::views) enum When {
    /// The message being written there.
    Send(Place),
    /// One that waits already.
    Resend(MessageId),
    Remind(MessageId),
    /// The end of the poll being made.
    PollEnd,
}

/// The quick answers; each says a moment as it could be typed.
const QUICK: [&str; 4] = [
    "In 1 hour",
    "In 3 hours",
    "Tomorrow at 9:00 am",
    "Monday at 9:00 am",
];

/// When `text` is, in milliseconds since 1970, if that is still to come.
fn moment_ms(text: &str) -> Option<i64> {
    let now = now_ms();
    let at = match parse_moment(text, day_and_minute())? {
        Moment::After(minutes) => minutes.checked_mul(60_000)?.checked_add(now)?,
        Moment::On(day, minute) => ms_at(day, minute)?,
    };
    (at > now && at - now < LATER_MAX_MS).then_some(at)
}

/// "tomorrow at 9:00 am".
pub(super) fn at_text(ms: i64) -> String {
    format!("{} at {}", day_text(day_at(ms), today()), clock_at(ms))
}

/// What is typed or picked, on the day chosen in the month.
fn on_day(text: &str, day: Day) -> String {
    let chosen = day != today();
    match (text.is_empty(), chosen) {
        (true, true) => day.to_string(),
        (true, false) => "in 1 hour".to_owned(),
        (false, true) if parse_clock(text).is_some() => format!("{day} at {text}"),
        _ => text.to_owned(),
    }
}

impl When {
    const fn title(self) -> &'static str {
        match self {
            Self::Send(_) | Self::Resend(_) => "Send at, such as \u{201c}fri 3pm\u{201d}",
            Self::Remind(_) => "Remind me at, such as \u{201c}fri 3pm\u{201d}",
            Self::PollEnd => "Ends at, such as \u{201c}fri 3pm\u{201d}",
        }
    }

    const fn verb(self) -> &'static str {
        match self {
            Self::Send(_) | Self::Resend(_) => "Send",
            Self::Remind(_) => "Remind me",
            Self::PollEnd => "End it",
        }
    }
}

impl Workspace {
    /// Asks for a day and a time.
    pub(super) fn ask_when(&mut self, when: When, window: &mut Window, cx: &mut Context<Self>) {
        let first = today();
        let typed = Typed {
            offer: Rc::new(move |text| {
                let at = moment_ms(text)?;
                Some(format!("{} {}", when.verb(), at_text(at)))
            }),
            hint: "Type a day and a time.",
        };
        let choices = QUICK.into_iter().zip(0..);
        let choices = choices.map(|(name, at)| plain(name, Value::Minutes(at)));
        let choices = choices.collect();
        // The poll being made stays under its picker, which closes every other popup.
        let poll = self.chat.as_mut().and_then(|chat| chat.poll.take());
        self.show_picker(Aim::Chat(Pick::When(when)), window, cx, |window, cx| {
            Picker::new(when.title(), choices, None, window, cx)
                .typed(typed)
                .on_moment(first, Rc::new(move |day| day >= first), on_day, cx)
        });
        if let Some(chat) = &mut self.chat {
            chat.poll = poll;
        }
    }

    pub(super) fn when_typed(
        &mut self,
        when: When,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(at) = moment_ms(text) else {
            return self.show_toast("Choose a time that is still to come.", cx);
        };
        match when {
            When::Send(place) => self.send_later(place, at, window, cx),
            When::Resend(id) => self.move_scheduled(id, at, cx),
            When::Remind(id) => self.remind(id, Some(at), cx),
            When::PollEnd => self.end_poll_at(Some(at), cx),
        }
    }

    /// Asks when the message being written goes, if it can wait.
    pub(super) fn ask_to_send_later(
        &mut self,
        place: Place,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.words_to_wait(place, cx).is_some() {
            self.ask_when(When::Send(place), window, cx);
        }
    }

    /// The message being written, when it is words alone.
    fn words_to_wait(&mut self, place: Place, cx: &mut Context<Self>) -> Option<Op> {
        let op = self.written(place, cx)?;
        let alone = matches!(&op, Op::PostMessage { files, card: None, reply_to: None, .. }
            if files.is_empty());
        if matches!(&op, Op::PostMessage { shout: Some(_), .. }) {
            let text = "@everyone and @here only work in a message sent now.";
            self.show_toast(text, cx);
            return None;
        }
        if !alone {
            let text = "Only words can wait. Take off the files, the task or the reply first.";
            self.show_toast(text, cx);
            return None;
        }
        Some(op)
    }

    fn send_later(
        &mut self,
        place: Place,
        send_ms: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Op::PostMessage {
            id,
            channel,
            thread,
            text,
            mentions,
            ..
        }) = self.words_to_wait(place, cx)
        else {
            return;
        };
        let op = Op::ScheduleMessage {
            id,
            channel,
            thread,
            text,
            mentions,
            send_ms,
        };
        self.post(place, op, window, cx);
        if self.engine.model().scheduled_message(id).is_some() {
            self.show_toast(format!("It is sent {}", at_text(send_ms)), cx);
        }
    }

    fn scheduled(&self, id: MessageId) -> Option<ScheduledMessageRow> {
        self.engine.model().scheduled_message(id).cloned()
    }

    fn move_scheduled(&mut self, id: MessageId, send_ms: i64, cx: &mut Context<Self>) {
        let Some(row) = self.scheduled(id) else {
            return;
        };
        let op = Op::ScheduleMessage {
            id,
            channel: row.channel,
            thread: row.thread,
            text: row.text,
            mentions: row.mentions,
            send_ms,
        };
        if let Some(step) = self.edit(vec![op], cx) {
            self.show_undo(format!("It is sent {}", at_text(send_ms)), step, cx);
        }
    }

    fn send_scheduled_now(&mut self, id: MessageId, cx: &mut Context<Self>) {
        let Some(row) = self.scheduled(id) else {
            return;
        };
        let op = Op::PostMessage {
            id,
            channel: row.channel,
            thread: row.thread,
            text: row.text,
            mentions: row.mentions,
            files: Vec::new(),
            card: None,
            share: None,
            reply_to: None,
            quiet: false,
            shout: None,
        };
        if self.mutate(op, cx) {
            self.show_toast("Sent", cx);
        }
    }

    /// Puts a waiting message back where it was written.
    fn rewrite_scheduled(&mut self, id: MessageId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.scheduled(id) else {
            return;
        };
        if !self.send(vec![Op::UnscheduleMessage { id }], cx) {
            return;
        }
        let place = (row.channel, row.thread);
        if self.engine.model().channel(row.channel).is_none() {
            cx.write_to_clipboard(ClipboardItem::new_string(row.text));
            let text = "You are no longer in that conversation. What you wrote is copied: paste \
                        it somewhere else.";
            return self.show_toast(text, cx);
        }
        match row.thread {
            Some(first) => self.go_to_message(first, window, cx),
            None => self.open_channel(row.channel, window, cx),
        }
        self.add_to_composer(place, &row.text, true, window, cx);
        self.show_toast("It is not sent by itself any more.", cx);
    }

    fn drop_scheduled(&mut self, id: MessageId, cx: &mut Context<Self>) {
        self.mark_message(Op::UnscheduleMessage { id }, "It will not be sent", cx);
    }

    pub(super) fn remind(&mut self, id: MessageId, at_ms: Option<i64>, cx: &mut Context<Self>) {
        let Some(step) = self.edit(vec![Op::RemindOfMessage { id, at_ms }], cx) else {
            return;
        };
        let said = at_ms.map_or_else(
            || "Reminder removed".to_owned(),
            |at| format!("You are reminded {}", at_text(at)),
        );
        self.show_undo(said, step, cx);
    }
}

/// Over the composer of `place`: how many messages wait to go there.
pub(super) fn waiting_line(
    this: &Workspace,
    place: Place,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    let page = tokens::page(p.mode);
    let count = {
        let model = this.engine.model();
        let waiting = model.scheduled_messages().into_iter();
        waiting
            .filter(|row| (row.channel, row.thread) == place)
            .count()
    };
    let text = match count {
        0 => return None,
        1 => "1 message is sent later".to_owned(),
        count => format!("{count} messages are sent later"),
    };
    let side = side_of(place).name();
    let show = |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
        this.show_chat_tab(Tab::Saved, window, cx);
    };
    Some(
        div()
            .px(px(4.))
            .pb(px(8.))
            .flex()
            .items_center()
            .gap(px(7.))
            .text_size(px(12.5))
            .text_color(page.mu)
            .child(ui::icon(Icon::Clock, 13., page.mu))
            .child(text)
            .child(
                kit::pressable(
                    SharedString::from(format!("chat-waiting-{side}")),
                    "Show what is sent later".into(),
                    show,
                    cx,
                )
                .px(px(6.))
                .rounded(px(6.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(page.tx)
                .hover(|link| link.bg(page.hov))
                .child("Show"),
            ),
    )
}

/// A waiting message in the Saved tab, with what can be done with it.
pub(super) fn scheduled_row(
    this: &Workspace,
    row: &ScheduledMessageRow,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(p.mode);
    let id = row.id;
    let place = place_name(&this.engine.model(), row.channel);
    let when = if row.failed {
        "Could not be sent".to_owned()
    } else {
        at_text(row.send_ms)
    };
    let ink = if row.failed { page.bad_fg } else { page.mu };
    let label = format!("To be sent {place}, {when}: {}", row.text);
    div()
        .id(SharedString::from(format!("chat-later-row-{id}")))
        .debug_selector(|| "chat-later-row".to_owned())
        .role(Role::ListItem)
        .aria_label(label)
        .p(px(9.))
        .rounded(px(10.))
        .border_1()
        .border_color(transparent_black())
        .hover(|row| row.bg(page.hov))
        .flex()
        .flex_col()
        .gap(px(3.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(page.tx)
                        .child(format!("You {place}")),
                )
                .child(
                    div()
                        .flex_none()
                        .text_size(px(11.5))
                        .text_color(ink)
                        .child(when),
                ),
        )
        .child(
            div()
                .text_size(px(12.5))
                .line_height(gpui_kit::relative(1.45))
                .text_color(page.mu)
                .line_clamp(2)
                .text_ellipsis()
                .child(row.text.clone()),
        )
        .child(row_tools(id, p, cx))
        .into_any_element()
}

fn row_tools(id: MessageId, p: &Palette, cx: &mut Context<Workspace>) -> Div {
    let key = |part: &str| SharedString::from(format!("chat-later-{part}-{id}"));
    let now = tool(
        key("now"),
        "Send it now",
        (Icon::SendUp, 13.),
        p,
        move |this, _, cx| this.send_scheduled_now(id, cx),
        cx,
    );
    let time = tool(
        key("time"),
        "Change the time",
        (Icon::Clock, 13.),
        p,
        move |this, window, cx| this.ask_when(When::Resend(id), window, cx),
        cx,
    );
    let edit = tool(
        key("edit"),
        "Change what it says",
        (Icon::Edit, 13.),
        p,
        move |this, window, cx| this.rewrite_scheduled(id, window, cx),
        cx,
    );
    let drop = tool(
        key("drop"),
        "Do not send it",
        (Icon::Trash, 13.),
        p,
        move |this, _, cx| this.drop_scheduled(id, cx),
        cx,
    );
    let tools = vec![now, time, edit, drop];
    let tools = tools.into_iter().map(|tool| tool.size(px(26.)));
    div().ml(px(-6.)).flex().gap(px(2.)).children(tools)
}

/// Over a part of the Saved tab.
pub(super) fn part_title(name: &'static str, page: &PageColors) -> Div {
    div()
        .px(px(10.))
        .pt(px(10.))
        .pb(px(4.))
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(page.mu)
        .child(name)
}
