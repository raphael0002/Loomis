//! The open conversation: its header, its messages as a list that draws only what is in view, and
//! who is typing (`Inbox.dc.html:143-190`).
use crate::ui::Clickable as _;
use std::{
    iter,
    ops::Range,
    time::{Duration, Instant},
};

use domain::{ChannelId, ChannelKind, Day, MessageId, TYPING_MS, UserId};
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, Div, ExternalPaths, FollowMode, FontWeight,
    ListAlignment, ListOffset, ListState, Role, SharedString, Stateful, Window, div, prelude::*,
    transparent_black,
};
use protocol::{MessageRow, MessageScope, Op};

use super::{
    Chat, GONE, Room, Side, Who, Workspace, channel_label, channel_title,
    menus::{self, Kind},
    message,
    read::{self, Line},
    side, tool, who,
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
        call::limited,
        people::kit,
        planning::{moment, today},
        status,
    },
};

/// This close to the top, older messages are asked for.
const NEAR_TOP: usize = 6;
/// A message that has just come rises into place; later draws leave it still.
const FRESH: Duration = Duration::from_millis(400);

/// One list of messages on the screen.
pub(super) struct Log {
    pub(super) lines: Vec<Line>,
    pub(super) scroll: ListState,
    /// The model, "New" and the day the lines were made from.
    made_of: Option<(u64, Option<i64>, Day)>,
    fresh: Option<(MessageId, Instant)>,
    /// What stands under "New".
    news: Option<News>,
    /// The messages of others this person has not read.
    unread: usize,
}

/// What came since someone last looked.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct News {
    /// The line "New" is on.
    line: usize,
    count: usize,
    /// There is more that is not here yet.
    more: bool,
    since_ms: i64,
}

/// What of `messages` is new after number `read`, with "New" on one of `lines`; `older` when
/// there are messages before them.
fn news(
    lines: &[Line],
    messages: &[&MessageRow],
    read: i64,
    me: UserId,
    older: bool,
) -> Option<News> {
    let line = lines.iter().position(|line| *line == Line::New)?;
    let mut new = messages.iter().filter(|m| read::is_new(m, read, me));
    let first = new.next()?;
    Some(News {
        line,
        count: new.count() + 1,
        more: older && messages.iter().all(|m| m.number == 0 || m.number > read),
        since_ms: first.created_ms,
    })
}

impl Log {
    pub(super) fn new() -> Self {
        let scroll = ListState::new(0, ListAlignment::Top, px(400.));
        scroll.set_follow_mode(FollowMode::Tail);
        Self {
            lines: Vec::new(),
            scroll,
            made_of: None,
            fresh: None,
            news: None,
            unread: 0,
        }
    }

    /// Whether the newest message is in view.
    pub(super) fn at_end(&self) -> bool {
        self.scroll.is_following_tail() || self.scroll.is_scrolled_to_end() == Some(true)
    }

    pub(super) fn to_end(&self) {
        self.scroll.set_follow_mode(FollowMode::Tail);
    }

    pub(super) fn near_top(&self) -> bool {
        self.scroll.logical_scroll_top().item_ix < NEAR_TOP
    }

    /// Brings line `at` into view; the list stays there when new messages come.
    pub(super) fn reveal(&self, at: usize) {
        self.scroll.pause_following_tail();
        self.scroll.scroll_to_reveal_item(at);
    }

    /// Whether "New" is out of view over what shows; `None` until that is known.
    fn news_above(&self) -> Option<bool> {
        self.scroll.item_is_above_viewport(self.news?.line)
    }

    /// Whether "New" is on the screen.
    fn news_in_view(&self) -> bool {
        let below = |news: News| self.scroll.item_is_below_viewport(news.line);
        self.news_above() == Some(false) && self.news.and_then(below) == Some(false)
    }

    fn take(&mut self, lines: Vec<Line>, now: Instant) {
        let Some((gone, count)) = read::changed(&self.lines, &lines) else {
            return;
        };
        let last = |lines: &[Line]| lines.iter().rev().find_map(|line| line.message());
        let before = last(&self.lines);
        self.fresh = last(&lines)
            .filter(|last| before.is_some_and(|before| before != *last))
            .map(|last| (last, now));
        let hold = (!self.scroll.is_following_tail())
            .then(|| self.held(&gone, &lines))
            .flatten();
        self.scroll.splice(gone, count);
        if let Some(hold) = hold {
            self.scroll.scroll_to(hold);
        } else if self.scroll.is_following_tail() {
            // A short list's top is its first line; left there, the page that has just come would
            // seem scrolled to its top, and ask for the next one.
            self.to_end();
        }
        self.lines = lines;
    }

    /// Where the list stays when `lines` come in place of what it has at `gone`, unless it stays
    /// by itself.
    fn held(&self, gone: &Range<usize>, lines: &[Line]) -> Option<ListOffset> {
        let now = |id| lines.iter().position(|line| line.message() == Some(id));
        let top = self.scroll.logical_scroll_top();
        // Older messages go in under what stands at the top: with that in view, the message that
        // was first stays, or the next page would be near at once.
        let first = first_message(&self.lines).filter(|(at, _)| top.item_ix <= *at);
        if let Some((_, first)) = first
            && first_message(lines).is_some_and(|(_, id)| id != first)
            && let Some(at) = now(first)
        {
            let day = at.checked_sub(1).and_then(|above| lines.get(above));
            return Some(ListOffset {
                item_ix: at - usize::from(matches!(day, Some(Line::Day(_)))),
                offset_in_item: px(0.),
            });
        }
        let id = self.lines.get(top.item_ix)?.message();
        let id = id.filter(|_| gone.contains(&top.item_ix))?;
        let item_ix = now(id)?;
        Some(ListOffset { item_ix, ..top })
    }

    /// Whether `id` came just now, and so moves into its place.
    pub(super) fn rises(&self, id: MessageId, now: Instant) -> bool {
        (self.fresh).is_some_and(|(fresh, at)| fresh == id && now.duration_since(at) < FRESH)
    }

    /// Whether line `at` is the last message.
    pub(super) fn is_last(&self, at: usize) -> bool {
        at + 1 == self.lines.len()
    }
}

/// The first message under what stands over them all: the start, or a thread's own message.
fn first_message(lines: &[Line]) -> Option<(usize, MessageId)> {
    let over = |line: &Line| matches!(line, Line::Start | Line::Replies(_));
    let under = lines.iter().position(over)?;
    let mut lines = lines.iter().enumerate().skip(under);
    lines.find_map(|(at, line)| Some((at, line.message()?)))
}

impl Workspace {
    /// Keeps the lines of the conversation and of the thread as the model has them.
    pub(super) fn follow_logs(
        &mut self,
        version: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = cx.background_executor().now();
        let reading = self.reads(Side::Log, window);
        let Some(chat) = &mut self.chat else {
            return;
        };
        let Some(open) = chat.open else {
            return;
        };
        let model = self.engine.model();
        let member = model.room(open).is_some_and(|room| room.member);
        // What comes while nobody looks is new when they are back.
        if !(reading && chat.log.at_end()) && model.read_channel(open).is_some() {
            chat.new_after = chat.new_after.max(model.read_up_to(open));
        }
        let new_after = member.then_some(chat.new_after);
        let made_of = Some((version, new_after, today()));
        if chat.log.made_of != made_of {
            let messages = model.messages(open);
            let me = model.me();
            let lines = read::lines(&messages, new_after, me);
            let older = model.has_older_messages(&MessageScope::Channel { channel: open });
            chat.log.news = new_after.and_then(|read| news(&lines, &messages, read, me, older));
            let read = model.read_up_to(open);
            let unread = messages.iter().filter(|m| read::is_new(m, read, me));
            chat.log.unread = if member { unread.count() } else { 0 };
            chat.log.take(lines, now);
            chat.log.made_of = made_of;
        }
        if let Some(root) = chat.thread
            && chat.answers.made_of != made_of
        {
            match model.message(root) {
                Some(first) => {
                    let lines = read::thread_lines(first, &model.thread(root), model.me());
                    chat.answers.take(lines, now);
                    chat.answers.made_of = made_of;
                }
                None => chat.thread = None,
            }
        }
        if chat.log.news_in_view() {
            chat.new_seen = Some(chat.new_after);
        }
        let lost = chat.seek_message(&model);
        // At the end there is nowhere to go back to.
        if let Some((side, _)) = chat.came_from
            && chat.seek.is_none()
            && chat.wanted.is_none()
            && chat.log(side).at_end()
        {
            chat.came_from = None;
        }
        drop(model);
        if lost {
            self.show_toast(GONE, cx);
        }
        self.load_older_near_top(Side::Log);
        self.load_older_near_top(Side::Thread);
    }

    /// Redraws when the last person heard typing has been quiet for long enough.
    pub(super) fn follow_typing(&mut self, cx: &mut Context<Self>) {
        let typing = self.typing_now(Side::Log).len() + self.typing_now(Side::Thread).len();
        let Some(chat) = &mut self.chat else {
            return;
        };
        if typing == 0 {
            chat.typing = None;
        } else if chat.typing.is_none() {
            chat.typing = Some(cx.spawn(async move |this, cx| {
                let quiet = Duration::from_millis(TYPING_MS.unsigned_abs());
                cx.background_executor().timer(quiet).await;
                // The window may be gone; nothing to clear then.
                let _ = this.update(cx, |this, cx| {
                    if let Some(chat) = &mut this.chat {
                        chat.typing = None;
                    }
                    cx.notify();
                });
            }));
        }
    }

    fn typing_now(&self, side: Side) -> Vec<UserId> {
        let Some((channel, thread)) = self.writing_place(side) else {
            return Vec::new();
        };
        let now = client::now_ms();
        self.engine.model().typing(channel, thread, now)
    }

    /// The open channel is read to its end, and "New" is put away.
    fn mark_read(&mut self, cx: &mut Context<Self>) {
        let Some(open) = self.chat.as_ref().and_then(|chat| chat.open) else {
            return;
        };
        let op = self.engine.model().read_channel(open);
        if let Some(op) = op
            && !self.mutate(op, cx)
        {
            return;
        }
        let read = self.engine.model().read_up_to(open);
        if let Some(chat) = &mut self.chat {
            chat.kept_unread = false;
            chat.new_after = read;
            chat.new_seen = None;
        }
        cx.notify();
    }

    /// Goes up to "New", with the keyboard on the first message under it.
    fn go_to_news(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(chat) = &mut self.chat else {
            return;
        };
        let Some(news) = chat.log.news else {
            return;
        };
        chat.new_seen = Some(chat.new_after);
        chat.log.scroll.pause_following_tail();
        chat.log.scroll.scroll_to(ListOffset {
            item_ix: news.line,
            offset_in_item: px(0.),
        });
        let mut under = chat.log.lines.iter().skip(news.line);
        if let Some(first) = under.find_map(|line| line.message()) {
            chat.row((Side::Log, first), cx).focus(window, cx);
        }
        cx.notify();
    }

    /// Joins a public channel, so what is said there counts as unread.
    pub(in crate::views) fn join_channel(&mut self, channel: ChannelId, cx: &mut Context<Self>) {
        let user = self.engine.model().me();
        let op = Op::SetChannelMember {
            channel,
            user,
            on: true,
        };
        self.edit(vec![op], cx);
    }
}

impl Chat {
    /// Brings the message someone asked for into view once it is here; true when it never will be.
    fn seek_message(&mut self, model: &client::Model) -> bool {
        let (Some((side, id)), Some(channel)) = (self.seek, self.open) else {
            return false;
        };
        let log = self.log(side);
        if let Some(at) = log.lines.iter().position(|l| l.message() == Some(id)) {
            log.reveal(at);
            self.seek = None;
            return false;
        }
        let scope = match (side, self.thread) {
            (Side::Log, _) => Some(MessageScope::Channel { channel }),
            (Side::Thread, root) => root.map(|root| MessageScope::Thread { root }),
        };
        let comes =
            |scope: &MessageScope| !model.is_loaded(scope) || model.has_older_messages(scope);
        if scope.as_ref().is_some_and(comes) {
            return false;
        }
        self.seek = None;
        // With its thread closed nobody waits for it any more.
        scope.is_some()
    }
}

/// The conversation as its header shows it.
struct Title {
    name: String,
    line: String,
    kind: ChannelKind,
    sign: Icon,
    /// Its call shows over the messages.
    call: bool,
    /// Whom the phone calls.
    calls: Option<UserId>,
    other: Option<Who>,
    people: Vec<Who>,
    count: usize,
    pins: usize,
    /// What is heard of it, and whether that is nothing.
    heard: String,
    quiet: bool,
    member: bool,
}

fn title(model: &client::Model, chat: &Chat, channel: ChannelId) -> Option<Title> {
    let row = model.channel(channel)?;
    let other = model.direct_with(channel);
    let members = model.channel_members(channel);
    let line = match other {
        Some(other) => {
            let job = model.member(other).map_or("", |m| m.title.as_str());
            let now = status::line(&model.status(other));
            if job.is_empty() {
                now
            } else {
                format!("{job} · {now}")
            }
        }
        None => row.topic.clone(),
    };
    let faces = members.iter().take(3);
    Some(Title {
        name: channel_title(model, row),
        line,
        kind: row.kind,
        sign: kind_icon(row.kind, row.voice),
        call: row.voice || (row.kind == ChannelKind::Direct && !model.in_voice(channel).is_empty()),
        calls: other.filter(|user| model.voice_offered() && model.may_ring(channel, *user)),
        other: other.map(|user| who(model, &chat.slots, user)),
        people: faces.map(|user| who(model, &chat.slots, *user)).collect(),
        count: members.len(),
        pins: model.pins(channel).len(),
        heard: menus::heard_name(model, channel),
        quiet: model.is_quiet(channel),
        member: model.room(channel).is_some_and(|room| room.member),
    })
}

pub(super) const fn kind_icon(kind: ChannelKind, voice: bool) -> Icon {
    match kind {
        _ if voice => Icon::Voice,
        ChannelKind::Private => Icon::DatesLocked,
        ChannelKind::Public | ChannelKind::Client | ChannelKind::Direct => Icon::Hash,
    }
}

/// Faces in the strip over a voice channel; the rest is a number.
const FACES: usize = 6;

/// `face` with a ring around it while that person speaks. The ring's room is always there.
pub(super) fn ringed(face: Div, speaks: bool, page: &PageColors) -> Div {
    div()
        .flex_none()
        .rounded_full()
        .border_2()
        .border_color(if speaks {
            page.ok_fg
        } else {
            transparent_black().into()
        })
        .p(px(1.))
        .child(face)
}

/// Who is in the call of the open channel, and Join or Leave.
fn call(
    this: &Workspace,
    channel: ChannelId,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let speaking = this.calls.speaking(channel);
    let people: Vec<(UserId, Who)> = this.chat.as_ref().map_or_else(Vec::new, |chat| {
        let model = this.engine.model();
        let users = model.in_voice(channel).into_iter();
        users
            .map(|user| (user, who(&model, &chat.slots, user)))
            .collect()
    });
    let names: Vec<&str> = people.iter().map(|(_, who)| who.first()).collect();
    let text = match names.as_slice() {
        [] => "Nobody is in the call".to_owned(),
        [one] => format!("{one} is in the call"),
        [one, two] => format!("{one} and {two} are in the call"),
        more => format!("{} people are in the call", more.len()),
    };
    let text = {
        let model = this.engine.model();
        let call = model.call(channel);
        let since = call.and_then(|call| call.began_ms);
        let about = call.map(|call| call.about.clone());
        let more = [
            limited(&model, channel),
            since.map(|since| format!("since {}", moment(since))),
            about.filter(|about| !about.is_empty()),
        ];
        let parts = iter::once(text).chain(more.into_iter().flatten());
        parts.collect::<Vec<_>>().join(" \u{b7} ")
    };
    let faces = people.iter().take(FACES).map(|(user, who)| {
        let speaks = speaking.contains_key(user);
        let state = if speaks { ", speaking" } else { "" };
        div()
            .id(SharedString::from(format!("call-face-{user}")))
            .role(Role::Image)
            .aria_label(format!("{}{state}", who.name))
            .child(ringed(who.face(26., p), speaks, &page))
    });
    let more = people.len().saturating_sub(FACES);
    div()
        .id("chat-call")
        .debug_selector(|| "chat-call".to_owned())
        .role(Role::Group)
        .aria_label("Call")
        .flex_none()
        .min_h(px(56.))
        .pl(px(24.))
        .pr(px(16.))
        .py(px(9.))
        .flex()
        .items_center()
        .gap(px(12.))
        .border_b_1()
        .border_color(page.b1)
        .bg(page.soft)
        .when(!people.is_empty(), |row| {
            row.child(div().flex_none().flex().gap(px(2.)).children(faces).when(
                more > 0,
                |faces| {
                    faces.child(
                        div()
                            .pl(px(4.))
                            .self_center()
                            .text_size(px(12.5))
                            .text_color(page.mu)
                            .child(format!("+{more}")),
                    )
                },
            ))
        })
        .child(
            div()
                .id("chat-call-who")
                .role(Role::Status)
                .aria_label(text.clone())
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(13.))
                .text_color(page.tx2)
                .child(text),
        )
        .when(this.is_calling(channel), |row| {
            // No room for both: this leads back to the people.
            let press = |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
                this.toggle_call_chat(window, cx);
            };
            row.child(
                kit::button("chat-call-show", "Show the call", &page, press, cx)
                    .child("Show the call"),
            )
        })
        .child(this.join_button(channel, &page, cx))
}

/// What stands beside a channel's name when a client reads it too.
pub(super) fn client_pill(text: &'static str, page: &PageColors) -> Div {
    div()
        .flex_none()
        .h(px(20.))
        .px(px(7.))
        .rounded(px(6.))
        .bg(page.warn_bg)
        .text_color(page.warn_fg)
        .text_size(px(11.5))
        .font_weight(FontWeight::MEDIUM)
        .whitespace_nowrap()
        .flex()
        .items_center()
        .child(text)
}

/// The middle of the page: header, messages, who types, and the composer.
pub(super) fn pane(
    this: &mut Workspace,
    channel: ChannelId,
    room: Room,
    details: bool,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let (title, beside) = {
        let chat = this.chat.as_ref()?;
        let beside = (details || chat.thread.is_some()) && !room.floats;
        (title(&this.engine.model(), chat, channel)?, beside)
    };
    let label = format!("Conversation, {}", title.name);
    let wide = room.wide - if beside { side::WIDTH } else { 0. };
    let fits = fits(&title, room, wide);
    let head = header(&title, room, details, &fits, p, cx);
    let call = (title.call && room.call.is_none()).then(|| call(this, channel, p, cx));
    let log = log(this, Side::Log, p, cx)?;
    let typing = typing(this, Side::Log, p);
    let composer = this.writing(Side::Log, room.tight, p, window, cx);
    let over = tokens::page(p.mode).info_bg;
    Some(
        div()
            .id("chat-talk")
            .debug_selector(|| "chat-talk".to_owned())
            .role(Role::Group)
            .aria_label(label)
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .drag_over::<ExternalPaths>(move |pane, _, _, _| pane.bg(over))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                if let Some(place) = this.writing_place(Side::Log) {
                    this.attach_paths(place, paths.paths(), window, cx);
                }
            }))
            .child(head)
            .children(call)
            .child(log)
            .child(typing)
            .children(composer)
            .into_any_element(),
    )
}

/// From the conversation back to the list, with room for one of them.
pub(super) fn back(p: &Palette, cx: &mut Context<Workspace>) -> ui::Button {
    tool(
        "chat-back",
        "Back to the list",
        (Icon::ArrowLeft, 15.),
        p,
        |this, window, cx| {
            if let Some(chat) = &mut this.chat {
                chat.reading = false;
            }
            this.focus_chat(window, cx);
            cx.notify();
        },
        cx,
    )
    .size(px(32.))
    .ml(px(-12.))
}

/// What the header has room for, beside the name and what is always there.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is one part of the header that shows or not"
)]
struct Fits {
    search: bool,
    count: bool,
    /// "Client can see this" and not only "Client".
    words: bool,
    faces: bool,
}

/// Shares out a header `wide` px wide: the name keeps 96 px, the faces go first.
fn fits(title: &Title, room: Room, wide: f32) -> Fits {
    // A button and the gap before it.
    const BUTTON: f32 = 46.;
    // The 96 px, and what words and numbers beside it may take more than is reckoned here.
    const NAME: f32 = 112.;
    let group = title.other.is_none();
    let client = title.kind == ChannelKind::Client;
    let some = |there: bool, needs: f32| if there { needs } else { 0. };
    let mut left = wide
        - 40.
        - NAME
        - BUTTON * 2.
        - some(title.calls.is_some(), BUTTON)
        - some(title.pins > 0, 30.)
        - some(title.member, BUTTON)
        - some(room.single, 32.)
        - if group { 24. } else { 46. }
        - some(client, 56.);
    let mut take = |wanted: bool, needs: f32| {
        let fits = wanted && needs <= left;
        left -= some(fits, needs);
        fits
    };
    let search = take(!room.tight, BUTTON);
    let count = take(search && group, 78.);
    let words = take(client && !room.single, 90.);
    let faces = take(count && (words || !client), 52.);
    Fits {
        search,
        count,
        words,
        faces,
    }
}

fn header(
    title: &Title,
    room: Room,
    details: bool,
    fits: &Fits,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let bell = format!("Notifications, {}", title.heard.to_lowercase());
    div()
        .flex_none()
        .min_h(px(68.))
        .pl(px(24.))
        .pr(px(16.))
        .flex()
        .items_center()
        .gap(px(12.))
        .border_b_1()
        .border_color(page.b1)
        .when(room.single, |row| row.child(back(p, cx)))
        .children(
            title
                .other
                .as_ref()
                .map(|other| other.face_on(34., page.bg, p)),
        )
        .child(named(title, fits, &page, cx))
        .children(title.calls.map(|user| {
            let press = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
                this.call_person(user, window, cx);
            };
            let label = format!("Call {}", title.name);
            tool("chat-phone", label, (Icon::Phone, 15.), p, press, cx).size(px(34.))
        }))
        .when(fits.search, |row| {
            row.child(
                tool(
                    "chat-search",
                    "Search this channel",
                    (Icon::Search, 15.),
                    p,
                    Workspace::search_this_channel,
                    cx,
                )
                .size(px(34.)),
            )
        })
        .child(pins(title.pins, p, cx))
        .when(fits.count, |row| {
            row.child(members(title, fits.faces, p, cx))
        })
        .when(title.member, |row| {
            row.child(
                tool(
                    "chat-notify",
                    bell,
                    (Icon::Bell, 15.),
                    p,
                    |this, window, cx| this.open_chat_menu(Kind::Notify, None, window, cx),
                    cx,
                )
                .size(px(34.))
                .when(title.quiet, |bell| bell.opacity(0.55)),
            )
        })
        .child(
            tool(
                "chat-details",
                if details {
                    "Hide details"
                } else {
                    "Show details"
                },
                (Icon::List, 15.),
                p,
                Workspace::toggle_details,
                cx,
            )
            .size(px(34.)),
        )
}

/// Opens the pinned messages, and says how many there are.
fn pins(count: usize, p: &Palette, cx: &mut Context<Workspace>) -> AnyElement {
    let page = tokens::page(p.mode);
    let label = match count {
        0 => "Pinned messages, none".to_owned(),
        count => format!("Pinned messages, {count}"),
    };
    tool(
        "chat-pinned",
        label,
        (Icon::Pin, 15.),
        p,
        |this, window, cx| this.open_chat_menu(Kind::Pins, None, window, cx),
        cx,
    )
    .h(px(34.))
    .w_auto()
    .min_w(px(34.))
    .px(px(9.))
    .gap(px(6.))
    .when(count > 0, |button| {
        button.child(
            div()
                .text_size(px(12.5))
                .font_features(theme::tabular())
                .text_color(page.tx)
                .child(count.to_string()),
        )
    })
    .into_any_element()
}

/// Its name; a channel's opens its settings.
fn named(title: &Title, fits: &Fits, page: &PageColors, cx: &mut Context<Workspace>) -> Div {
    let name = div().min_w_0().truncate().child(title.name.clone());
    let name = if title.other.is_some() {
        name.into_any_element()
    } else {
        let label = format!("Settings of {}", title.name);
        let press = |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
            if let Some(channel) = this.chat.as_ref().and_then(|chat| chat.open) {
                this.edit_channel(channel, window, cx);
            }
        };
        let hov = page.hov;
        kit::pressable("chat-title-settings".into(), label.into(), press, cx)
            .min_w_0()
            .flex_shrink(1.)
            .mx(px(-6.))
            .px(px(5.))
            .rounded(px(7.))
            .border_1()
            .border_color(transparent_black())
            .hover(move |name| name.bg(hov))
            .text_size(px(16.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(name)
            .child(ui::icon(Icon::ChevronDown, 12., page.mu))
            .into_any_element()
    };
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(
            div()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(7.))
                .when(title.other.is_none(), |row| {
                    row.child(ui::icon(title.sign, 17., page.mu))
                })
                .child(
                    div()
                        .id("chat-title")
                        .debug_selector(|| "chat-title".to_owned())
                        .role(Role::Heading)
                        .aria_label(title.name.clone())
                        .min_w_0()
                        .flex()
                        .text_size(px(16.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(page.tx)
                        .child(name),
                )
                .when(title.kind == ChannelKind::Client, |row| {
                    let text = if fits.words {
                        "Client can see this"
                    } else {
                        "Client"
                    };
                    row.child(client_pill(text, page))
                }),
        )
        .when(!title.line.is_empty(), |column| {
            column.child(
                div()
                    .truncate()
                    .text_size(px(12.5))
                    .text_color(page.mu)
                    .child(title.line.clone()),
            )
        })
}

/// How many people there are, after up to three faces where they fit; opens the details, where
/// the people are.
fn members(title: &Title, faces: bool, p: &Palette, cx: &mut Context<Workspace>) -> AnyElement {
    let page = tokens::page(p.mode);
    let label = match title.count {
        1 => "1 member".to_owned(),
        count => format!("{count} members"),
    };
    let people = title.people.iter().enumerate().map(|(at, person)| {
        div()
            .rounded_full()
            .border_2()
            .border_color(page.bg)
            .when(at > 0, |face| face.ml(px(-7.)))
            .child(person.face(22., p))
    });
    div()
        .id("chat-members")
        .debug_selector(|| "chat-members".to_owned())
        .role(Role::Button)
        .aria_label(label)
        .tab_index(0)
        .flex_none()
        .h(px(34.))
        .pl(px(4.))
        .pr(px(9.))
        .rounded(px(10.))
        .border_1()
        .border_color(page.b1)
        .flex()
        .items_center()
        .gap(px(8.))
        .clickable()
        .hover(move |button| button.bg(page.hov))
        .focus_visible(|button| button.border_color(tokens::FOCUS_RING))
        .on_click(cx.listener(|this, _, _, cx| {
            if let Some(chat) = &mut this.chat {
                chat.thread = None;
                chat.details = Some(true);
            }
            cx.notify();
        }))
        .child(if faces {
            div()
                .debug_selector(|| "chat-members-faces".to_owned())
                .flex()
                .children(people)
        } else {
            div()
                .pl(px(5.))
                .child(ui::icon(Icon::NavMembers, 15., page.mu))
        })
        .child(
            div()
                .text_size(px(12.5))
                .text_color(page.tx)
                .child(title.count.to_string()),
        )
        .into_any_element()
}

/// The messages of `side`.
pub(super) fn log(
    this: &mut Workspace,
    side: Side,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    let chat = this.chat.as_ref()?;
    let log = chat.log(side);
    let (scroll, away) = (log.scroll.clone(), !log.at_end());
    let came = away && chat.came_from.is_some_and(|(from, _)| from == side);
    let unread = log.unread;
    let news = log.news.filter(|_| {
        side == Side::Log && chat.new_seen != Some(chat.new_after) && log.news_above() == Some(true)
    });
    let shown = scroll.clone();
    let (name, label) = match side {
        Side::Log => ("chat-log", "Messages"),
        Side::Thread => ("chat-thread-log", "Replies"),
    };
    let list = gpui_kit::list(
        scroll,
        cx.processor(move |this, at: usize, window, cx| message::line(this, side, at, window, cx)),
    )
    .size_full()
    .pt(px(16.))
    .pb(px(10.));
    Some(
        div()
            .flex_1()
            .min_h_0()
            .relative()
            .child(
                div()
                    .id(name)
                    .debug_selector(move || name.to_owned())
                    .role(Role::Log)
                    .aria_label(label)
                    .size_full()
                    .on_hover(cx.listener(move |this, over: &bool, window, cx| {
                        // A message's own buttons lie over the list and are not outside it.
                        let outside = !shown.viewport_bounds().contains(&window.mouse_position());
                        if let Some(chat) = &mut this.chat
                            && !over
                            && outside
                            && chat.hovered.take().is_some()
                        {
                            cx.notify();
                        }
                    }))
                    .child(list),
            )
            .children(news.map(|news| news_bar(news, p, cx)))
            .when(away, |pane| {
                pane.child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom(px(10.))
                        .flex()
                        .justify_center()
                        .gap(px(8.))
                        .when(came, |row| row.child(way_back(side, p, cx)))
                        .child(to_newest(side, unread, p, cx)),
                )
            }),
    )
}

/// A round button that lies over the messages. The caller adds what it does and shows.
fn over(name: &'static str, label: String, p: &Palette) -> gpui_kit::Stateful<Div> {
    let page = tokens::page(p.mode);
    div()
        .id(name)
        .debug_selector(move || name.to_owned())
        .role(Role::Button)
        .aria_label(label)
        .tab_index(0)
        .occlude()
        .h(px(32.))
        .px(px(12.))
        .rounded_full()
        .border_1()
        .border_color(page.b2)
        .bg(page.menu)
        .shadow(ui::hovered(p))
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(page.tx)
        .clickable()
        .hover(move |button| button.bg(page.hov))
        .focus_visible(|button| button.border_color(tokens::FOCUS_RING))
}

/// Back to the newest message, while it is out of view.
fn to_newest(
    side: Side,
    unread: usize,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let page = tokens::page(p.mode);
    let name = match side {
        Side::Log => "chat-newest",
        Side::Thread => "chat-thread-newest",
    };
    let label = match unread {
        0 => "Jump to the newest message".to_owned(),
        unread => format!("Jump to the newest message, {unread} new"),
    };
    let button = over(name, label, p)
        .on_click(cx.listener(move |this, _, window, cx| {
            if let Some(chat) = &mut this.chat {
                chat.log(side).to_end();
                chat.came_from = None;
            }
            this.write_message(side, window, cx);
        }))
        .child(ui::icon(Icon::ChevronDown, 13., page.tx2))
        .child("Jump to newest")
        .when(unread > 0, |button| {
            button.child(
                div()
                    .min_w(px(19.))
                    .h(px(19.))
                    .px(px(5.))
                    .rounded(px(10.))
                    .bg(page.acc_fill)
                    .text_color(gpui_kit::white())
                    .text_size(px(11.))
                    .font_features(theme::tabular())
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(unread.to_string()),
            )
        });
    crate::motion::pop_in((name, 1_usize), button)
}

/// Back to the message a reply or a pin was pressed on.
fn way_back(side: Side, p: &Palette, cx: &mut Context<Workspace>) -> impl IntoElement + use<> {
    let page = tokens::page(p.mode);
    let name = match side {
        Side::Log => "chat-way-back",
        Side::Thread => "chat-thread-way-back",
    };
    let button = over(name, "Back to where I was".to_owned(), p)
        .on_click(cx.listener(|this, _, window, cx| this.go_back_in_chat(window, cx)))
        .child(ui::icon(Icon::Back, 13., page.tx2))
        .child("Back to where I was");
    crate::motion::pop_in((name, 1_usize), button)
}

/// "12 new since 10:50 am", over the messages while "New" is further up, and Mark read.
fn news_bar(news: News, p: &Palette, cx: &mut Context<Workspace>) -> Div {
    let page = tokens::page(p.mode);
    let more = if news.more { "+" } else { "" };
    let since = message::when(news.since_ms);
    let text = format!("{}{more} new since {since}", news.count);
    let jump = over("chat-news", format!("{text}. Go to the first one"), p)
        .on_click(cx.listener(|this, _, window, cx| this.go_to_news(window, cx)))
        .child(ui::icon(Icon::ChevronUp, 13., page.tx2))
        .child(text);
    let read = over("chat-mark-read", "Mark read".to_owned(), p)
        .on_click(cx.listener(|this, _, window, cx| {
            this.mark_read(cx);
            this.write_message(Side::Log, window, cx);
        }))
        .child("Mark read");
    let bar = div().flex().gap(px(6.)).child(jump).child(read);
    div()
        .absolute()
        .left_0()
        .right_0()
        .top(px(10.))
        .flex()
        .justify_center()
        .child(crate::motion::pop_in("chat-news-in", bar))
}

/// What stands over the first message.
pub(super) fn start(this: &Workspace, p: &Palette) -> AnyElement {
    let page = tokens::page(p.mode);
    let Some((chat, channel)) = this.chat.as_ref().and_then(|c| Some((c, c.open?))) else {
        return div().into_any_element();
    };
    let quiet = |text: &'static str| {
        div()
            .id("chat-start")
            .role(Role::Label)
            .aria_label(text)
            .py(px(10.))
            .flex()
            .justify_center()
            .text_size(px(12.))
            .text_color(page.mu)
            .child(text)
            .into_any_element()
    };
    let model = this.engine.model();
    let scope = MessageScope::Channel { channel };
    let older = model.has_older_messages(&scope);
    let connected = this.engine.watch().borrow().connection == client::Connection::Online;
    if older && connected {
        return quiet("Loading older messages…");
    }
    if older {
        return quiet("Older messages show when Loomis is back online.");
    }
    if !model.is_loaded(&scope) {
        return quiet(if connected {
            "Loading messages…"
        } else {
            "You are offline. Messages show when Loomis is back online."
        });
    }
    // One line is this one.
    if chat.log.lines.len() > 1 {
        return div().into_any_element();
    }
    let Some(row) = model.channel(channel) else {
        return div().into_any_element();
    };
    let name = channel_title(&model, row);
    let (title, line) = if model.direct_with(channel).is_some() {
        let first = crate::views::conversation::first_name(&name);
        (
            format!("Say hello to {first}"),
            "Only the two of you can read this.",
        )
    } else {
        (
            format!("Welcome to {}", channel_label(&model, row)),
            "Share the first update, or add people from the details panel.",
        )
    };
    div()
        .id("chat-start")
        .role(Role::Label)
        .aria_label(format!("{title}. {line}"))
        .pt(px(8.))
        .px(px(24.))
        .pb(px(20.))
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            div()
                .text_size(px(18.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(page.tx)
                .child(title),
        )
        .child(div().text_size(px(13.5)).text_color(page.mu).child(line))
        .into_any_element()
}

/// "Rohan is typing", in a line that keeps its height.
pub(super) fn typing(this: &Workspace, side: Side, p: &Palette) -> AnyElement {
    let typing = this.typing_now(side);
    let names: Vec<String> = this.chat.as_ref().map_or_else(Vec::new, |chat| {
        let model = this.engine.model();
        let people = typing.iter().map(|user| who(&model, &chat.slots, *user));
        people.map(|who| who.first().to_owned()).collect()
    });
    let text = match names.as_slice() {
        [] => String::new(),
        [one] => format!("{one} is typing"),
        [one, two] => format!("{one} and {two} are typing"),
        [one, rest @ ..] => format!("{one} and {} others are typing", rest.len()),
    };
    let page = tokens::page(p.mode);
    let line = div()
        .flex_none()
        .h(px(24.))
        .px(px(26.))
        .flex()
        .items_center()
        .gap(px(8.))
        .text_size(px(12.))
        .text_color(page.mu);
    if text.is_empty() {
        return line.into_any_element();
    }
    let dots = (0..3_u8).map(|at| dot(at, &page));
    line.child(div().flex().items_center().gap(px(3.)).children(dots))
        .child(
            div()
                .id("chat-typing-text")
                .role(Role::Status)
                .aria_label(text.clone())
                .child(text),
        )
        .into_any_element()
}

/// One of the three dots that bounce in turn. With Reduce motion GPUI shows them at rest.
fn dot(at: u8, page: &PageColors) -> impl IntoElement + use<> {
    let late = f32::from(at) * 0.15 / 0.9;
    div()
        .size(px(5.))
        .rounded_full()
        .bg(page.mu)
        .relative()
        .with_animation(
            SharedString::from(format!("chat-dot-{at}")),
            Animation::new(Duration::from_millis(900)).repeat(),
            move |dot, t| {
                let t = (t - late).rem_euclid(1.);
                // Up and back in the first six tenths, then still.
                let up = if t < 0.6 {
                    (t / 0.6 * std::f32::consts::PI).sin()
                } else {
                    0.
                };
                dot.top(px(-3. * up))
            },
        )
}
