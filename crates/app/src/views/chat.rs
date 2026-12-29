//! Chat on the Inbox (`Inbox.dc.html`): the channels and people on the left, the open
//! conversation, and a thread or the channel's details beside it. Messages is one of the Inbox's
//! three tabs; Activity stays the Inbox's own list, and Saved keeps messages for later.
use crate::keys::{self, hint};
use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    rc::Rc,
    time::Duration,
};

use domain::{ChannelId, IssueId, MessageId, NotificationId, Notify, UserId};
use gpui_kit::{
    AnyElement, Bounds, Div, Entity, FocusHandle, Focusable, FontWeight, KeyBinding, Pixels, Rgba,
    Role, SharedString, Stateful, Subscription, Task, Window, actions,
    component::input::{Input, InputEvent, InputState},
    div,
    prelude::*,
};
use protocol::{ChannelRow, MessageScope, Op};
use uuid::Uuid;

use super::{
    Workspace,
    aside::Kept,
    call::screen::{self, Aside},
    conversation,
    menu::Menu,
    people::kit::{self, Press},
    project_header::avatar_slots,
};
use crate::{
    components::segmented::{self, Size},
    icons::Icon,
    motion,
    scale::px,
    spots,
    theme::{self, Palette},
    ui::{
        self, Button,
        tokens::{self, PageColors},
    },
};

mod compose;
mod create;
mod decisions;
mod details;
mod forward;
mod groups;
mod habits;
mod hunt;
mod later;
mod list;
mod marks;
mod menus;
mod message;
mod pins;
mod poll;
mod read;
mod sheet;
mod side;
mod slash;
mod spoken;
mod talk;
mod text;

use compose::side_of;

pub(super) use compose::joins;
pub(super) use compose::{Place, may_shout, told};
pub(super) use create::Pick;
pub(super) use list::frame;
pub(super) use menus::popups;
pub(super) use message::{file_tile, shout_name, summary};
pub(super) use slash::Slash;

actions!(
    chat,
    [
        NewMessage,
        NewChannel,
        SearchMessages,
        WriteMessage,
        ToggleDetails,
        MessageMenu,
        MakeTask,
        SaveMessage,
        PinMessage,
        MarkDecision,
        ShareMessage,
        ReplyInThread,
        UnreadFromHere,
        CopyMessageLink,
        Bold,
        Italic,
        Strike,
        MarkCode,
        HideText,
        LinkText,
        OpenDecisions,
        EditLast
    ]
);

/// A message with the keyboard on it, not on the text being changed in it.
pub(super) const MESSAGE: &str = "Message && !Input && !SettingsDialog";
/// A composer with nothing in it: ↑ there edits the last message.
const EMPTY: &str = "ChatText EmptyComposer";

/// Under these widths the page drops a pane: the aside floats, the header sheds its extras, and
/// one pane shows at a time.
const FLOATS: f32 = 981.;
/// About a short message's height.
pub(super) const ROW: f32 = 52.;
const TIGHT: f32 = 720.;
const SINGLE: f32 = 640.;
/// The window is wide enough to show the details until someone closes them.
const ROOMY: f32 = 1_100.;

/// Said of a message the server has not got.
const GONE: &str = "That message is not here. It may have been deleted.";

pub(super) fn bindings() -> [KeyBinding; 7] {
    // Elsewhere Ctrl+B switches between list and board.
    let writes = Some("ChatText > Input");
    [
        KeyBinding::new("up", EditLast, Some("EmptyComposer > Input")),
        keys::bind("ctrl-b", Bold, writes),
        keys::bind("ctrl-i", Italic, writes),
        keys::bind("ctrl-shift-x", Strike, writes),
        keys::bind("ctrl-e", MarkCode, writes),
        keys::bind("ctrl-shift-h", HideText, writes),
        keys::bind("ctrl-shift-k", LinkText, writes),
    ]
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Tab {
    Messages,
    Activity,
    Saved,
}

impl Tab {
    /// Those of the Inbox. Messages has the page to itself, as Chat.
    const INBOX: [Self; 2] = [Self::Activity, Self::Saved];

    const fn name(self) -> &'static str {
        match self {
            Self::Messages => "Chat",
            Self::Activity => "Activity",
            Self::Saved => "Saved",
        }
    }
}

/// Which of the two lists of messages: the conversation, or the thread beside it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum Side {
    Log,
    Thread,
}

impl Side {
    const fn name(self) -> &'static str {
        match self {
            Self::Log => "log",
            Self::Thread => "thread",
        }
    }

    /// The size of a face beside its messages.
    const fn face(self) -> f32 {
        match self {
            Self::Log => 36.,
            Self::Thread => 30.,
        }
    }

    /// Left and right of its messages.
    const fn pad(self) -> f32 {
        match self {
            Self::Log => 24.,
            Self::Thread => 16.,
        }
    }
}

/// A message where it is shown: a thread's first one is in both lists.
type Spot = (Side, MessageId);

pub(super) struct Chat {
    tab: Tab,
    tabs: [FocusHandle; 2],
    open: Option<ChannelId>,
    /// With room for one pane, the conversation shows and not the list.
    reading: bool,
    thread: Option<MessageId>,
    /// Whether the details show; until someone says, they do where there is room.
    details: Option<bool>,
    search: Entity<InputState>,
    query: String,
    hunt: hunt::Hunt,
    _search: Subscription,
    closed: HashSet<list::Section>,
    /// The keyboard's places outside the messages, by name.
    places: HashMap<SharedString, FocusHandle>,
    rows: HashMap<Spot, FocusHandle>,
    listed: Option<(u64, Rc<list::Listed>)>,
    /// The messages a search found, and what they were made from.
    found: Option<(list::Sought, Rc<Vec<list::Brief>>)>,
    /// The channels on the screen, in order, for the arrows.
    shown: Vec<ChannelId>,
    slots: HashMap<UserId, ui::Face>,
    log: talk::Log,
    answers: talk::Log,
    /// The decision log, while it stands in the conversation's place.
    decisions: Option<decisions::DecisionLog>,
    /// The last message read when the channel was opened: "New" goes after it.
    new_after: i64,
    /// The `new_after` whose "New" has been in view, or was put away.
    new_seen: Option<i64>,
    /// They marked the open channel unread: looking at it does not read it again.
    kept_unread: bool,
    /// The last write that marked something read: one that could not be kept is not tried again.
    tried: Option<Op>,
    /// A message to bring into view once it is here.
    seek: Option<Spot>,
    wanted: Option<Wanted>,
    flash: Option<(MessageId, Task<()>)>,
    /// Where they were before a reply or a pin took them to its message.
    came_from: Option<Spot>,
    /// What the messages say, and the state of the model each was read from.
    readings: HashMap<MessageId, (u64, Rc<message::Reading>)>,
    /// The hidden parts they opened.
    opened: HashSet<message::Opened>,
    /// The replied-to messages the server was asked for, and those this draw asks for.
    asked: HashSet<MessageId>,
    asking: Vec<MessageId>,
    habits: habits::Habits,
    composers: HashMap<Place, compose::Composer>,
    /// Sent messages being changed; one out of sight waits like a draft.
    editing: HashMap<Spot, compose::Edit>,
    hovered: Option<Spot>,
    menu: Menu<menus::Kind>,
    pub(super) menu_at: Bounds<Pixels>,
    /// The message the open menu is about.
    target: Option<Spot>,
    back: Option<FocusHandle>,
    dialog: Option<create::Dialog>,
    forward: Option<forward::Dialog>,
    poll: Option<poll::Dialog>,
    voice: spoken::Voice,
    /// The emoji of the open menu.
    emoji: Option<menus::Emoji>,
    /// The details as last read, and what they were read from.
    aside: Option<(u64, ChannelId, Rc<details::Details>)>,
    /// What they keep between draws.
    details_kept: Kept,
    /// Every file of a conversation, while they are looked through.
    sheet: Option<sheet::Sheet>,
    /// The topic being written, and whose it is.
    topic: Option<(ChannelId, Entity<InputState>)>,
    /// The pins as last read, in the same way.
    pinned: Option<(u64, ChannelId, Rc<pins::Pins>)>,
    typing: Option<Task<()>>,
}

impl Chat {
    /// What closing the dialog that is open here would lose. An open menu closes first.
    pub(super) fn unsaved(&self, cx: &gpui_kit::App) -> Option<&'static str> {
        let channel = self.dialog.as_ref().is_some_and(|dialog| dialog.typed(cx));
        let note = self.forward.as_ref().is_some_and(|dialog| dialog.typed(cx));
        let poll = self.poll.as_ref().is_some_and(|dialog| dialog.typed(cx));
        if self.menu.kind().is_some() {
            None
        } else if channel || poll {
            Some("what you filled in")
        } else {
            note.then_some("your note")
        }
    }
}

/// What waits for this person: the badge on Inbox, and each tab's own.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(super) struct Counts {
    pub(super) activity: usize,
    /// Mentions, answers and direct messages: what the badge of Chat counts.
    pub(super) to_me: usize,
}

/// A message to go to that is not here yet.
#[derive(Clone, Copy)]
struct Wanted {
    id: MessageId,
    /// What told of it: read once the message shows.
    notice: Option<NotificationId>,
    /// The message the server was asked for: this one, or the first of its thread.
    asked: MessageId,
}

/// Counts, and the state of the model they were read from.
pub(super) type Counted = Cell<Option<(u64, Counts)>>;

/// Someone as the page shows them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Who {
    pub(super) name: String,
    pub(super) slot: Option<ui::Face>,
}

impl Who {
    pub(super) fn first(&self) -> &str {
        conversation::first_name(&self.name)
    }

    pub(super) fn face(&self, size: f32, p: &Palette) -> Div {
        ui::avatar(&self.name, self.slot, size, p)
    }

    /// The two colours of an avatar that is drawn some other way.
    pub(super) fn colours(&self, p: &Palette) -> (Rgba, Rgba) {
        self.slot.map_or((p.avatar, p.avatar_text), |face| {
            tokens::avatar(face.slot, p.mode)
        })
    }

    /// `face` on something that is not a card.
    fn face_on(&self, size: f32, behind: Rgba, p: &Palette) -> Div {
        ui::avatar_on(&self.name, self.slot, size, behind, p)
    }
}

fn who(model: &client::Model, slots: &HashMap<UserId, ui::Face>, user: UserId) -> Who {
    Who {
        name: model
            .member(user)
            .map_or_else(|| "Former member".to_owned(), |m| m.name.clone()),
        slot: slots.get(&user).copied(),
    }
}

/// Whether a direct conversation with `user` is there or can open.
fn may_message(model: &client::Model, user: UserId) -> bool {
    let open = domain::direct_channel(model.me(), user);
    let may = model.actor(None).zip(model.member(user));
    model.channel(open).is_some()
        || may.is_some_and(|(me, them)| domain::can_open_direct(&me, user, them.status))
}

/// "#design", "standup" for a voice channel, or the other person's name.
fn channel_label(model: &client::Model, channel: &ChannelRow) -> String {
    let title = channel_title(model, channel);
    if channel.voice || model.direct_with(channel.id).is_some() {
        title
    } else {
        format!("#{title}")
    }
}

/// The name of a channel, or the other person's.
pub(super) fn channel_title(model: &client::Model, channel: &ChannelRow) -> String {
    match model.direct_with(channel.id) {
        Some(other) => model
            .member(other)
            .map_or_else(|| "Former member".to_owned(), |m| m.name.clone()),
        None => channel.name.clone(),
    }
}

/// Where a message was written, in a sentence: "in design", "to you".
pub(super) fn place_name(model: &client::Model, channel: ChannelId) -> String {
    match model.channel(channel) {
        Some(row) if model.direct_with(channel).is_none() => format!("in {}", row.name),
        Some(_) => "in a direct message".to_owned(),
        None => "in a channel".to_owned(),
    }
}

/// An icon button of the chat, 30 px unless the caller says otherwise; menus open at it.
pub(super) fn tool(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    (icon, size): (Icon, f32),
    p: &Palette,
    press: impl Press,
    cx: &mut Context<Workspace>,
) -> Button {
    let id = id.into();
    let selector = id.to_string();
    ui::icon_button_sized(id, label, icon, size, p)
        .debug_selector(move || selector)
        .relative()
        .on_click(cx.listener(move |this, event, window, cx| {
            cx.stop_propagation();
            spots::click(event);
            press(this, window, cx);
        }))
        .child(spots::spot(None))
}

/// A new message's id, which holds when it was written.
fn message_id() -> MessageId {
    MessageId::from_uuid(Uuid::now_v7())
}

/// How much of the page there is room for.
#[derive(Clone, Copy)]
struct Room {
    /// One pane at a time.
    single: bool,
    tight: bool,
    /// The right side lies over the conversation.
    floats: bool,
    /// The conversation stands beside the call of its channel, or over it.
    call: Option<Aside>,
    /// For the conversation and what is beside it.
    wide: f32,
}

impl Chat {
    /// How many files are being sent for messages that are not sent yet.
    pub(super) fn files_on_the_way(&self) -> usize {
        let composers = self.composers.values();
        composers.map(compose::Composer::sending).sum()
    }

    pub(super) const fn details_kept(&self) -> &Kept {
        &self.details_kept
    }

    pub(super) const fn details_kept_mut(&mut self) -> &mut Kept {
        &mut self.details_kept
    }

    fn new(habits: habits::Habits, window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search messages"));
        let events = cx.subscribe_in(&search, window, |this, search, event, window, cx| {
            if let InputEvent::Change = event {
                let text = search.read(cx).value();
                this.hunt_typed(&text, window, cx);
            }
        });
        Self {
            tab: Tab::Messages,
            tabs: [(); 2].map(|()| cx.focus_handle().tab_stop(true)),
            open: None,
            reading: false,
            thread: None,
            details: None,
            search,
            query: String::new(),
            hunt: hunt::Hunt::default(),
            _search: events,
            closed: HashSet::from([list::Section::More]),
            places: HashMap::new(),
            rows: HashMap::new(),
            listed: None,
            found: None,
            shown: Vec::new(),
            slots: HashMap::new(),
            log: talk::Log::new(),
            answers: talk::Log::new(),
            decisions: None,
            new_after: 0,
            new_seen: None,
            kept_unread: false,
            tried: None,
            seek: None,
            wanted: None,
            flash: None,
            came_from: None,
            readings: HashMap::new(),
            opened: HashSet::new(),
            asked: HashSet::new(),
            asking: Vec::new(),
            habits,
            composers: HashMap::new(),
            editing: HashMap::new(),
            hovered: None,
            menu: Menu::new(),
            menu_at: Bounds::default(),
            target: None,
            aside: None,
            details_kept: Kept::new(cx),
            sheet: None,
            topic: None,
            pinned: None,
            back: None,
            dialog: None,
            forward: None,
            poll: None,
            voice: spoken::Voice::default(),
            emoji: None,
            typing: None,
        }
    }

    /// The keyboard's place called `name`.
    fn place(&mut self, name: impl Into<SharedString>, cx: &mut Context<Workspace>) -> FocusHandle {
        let place = self.places.entry(name.into());
        place.or_insert_with(|| cx.focus_handle()).clone()
    }

    fn row(&mut self, spot: Spot, cx: &mut Context<Workspace>) -> FocusHandle {
        let row = self.rows.entry(spot);
        row.or_insert_with(|| cx.focus_handle()).clone()
    }

    /// The message the keyboard is on, or on something in it.
    fn focused_message(&self, window: &Window, cx: &gpui_kit::App) -> Option<Spot> {
        let mut rows = self.rows.iter();
        rows.find(|(_, row)| row.contains_focused(window, cx))
            .map(|(spot, _)| *spot)
    }

    const fn log(&self, side: Side) -> &talk::Log {
        match side {
            Side::Log => &self.log,
            Side::Thread => &self.answers,
        }
    }
}

impl Workspace {
    /// Counts what waits, once for each state of the model: the sidebar asks on every draw.
    pub(super) fn waiting_counts(&self) -> Counts {
        let version = self.engine.watch().borrow().version;
        if let Some((at, counts)) = self.chat_counts.get()
            && at == version
        {
            return counts;
        }
        let model = self.engine.model();
        let mut counts = Counts {
            activity: model.unread() + model.unread_chat_notices(),
            ..Counts::default()
        };
        for (channel, unread) in model.unread_channels() {
            counts.to_me += if model.direct_with(channel).is_some() {
                // Answers in its threads are not among its messages.
                unread.messages.max(unread.to_me)
            } else {
                unread.to_me
            };
        }
        drop(model);
        self.chat_counts.set(Some((version, counts)));
        counts
    }

    /// Draws again once a mute runs out: nothing else tells that it did.
    pub(super) fn follow_mutes(&mut self, cx: &mut Context<Self>) {
        let version = self.engine.watch().borrow().version;
        if self.mutes.as_ref().is_some_and(|(at, _)| *at == version) {
            return;
        }
        let first = {
            let model = self.engine.model();
            let directs = model.directs().into_iter().map(|(row, _)| row);
            let rows = model.channels().into_iter().chain(directs);
            rows.filter_map(|row| model.muted_until(row.id)).min()
        };
        let wait = first.map(|end| {
            let left = u64::try_from(end.saturating_sub(client::now_ms())).unwrap_or(0);
            cx.spawn(async move |this, cx| {
                let timer = cx.background_executor().timer(Duration::from_millis(left));
                timer.await;
                // The window may be gone, and its lists with it.
                let _ = this.update(cx, |this, cx| {
                    this.mutes = None;
                    this.chat_counts.set(None);
                    if let Some(chat) = &mut this.chat {
                        chat.listed = None;
                        chat.aside = None;
                    }
                    cx.notify();
                });
            })
        });
        self.mutes = Some((version, wait));
    }

    /// Whether Messages or Saved shows.
    pub(super) fn chat_shown(&self) -> bool {
        self.inbox.is_some() && (self.chat.as_ref()).is_some_and(|chat| chat.tab != Tab::Activity)
    }

    /// Whether the page is Chat.
    pub(super) fn on_chat(&self) -> bool {
        self.inbox.is_some() && (self.chat.as_ref()).is_some_and(|chat| chat.tab == Tab::Messages)
    }

    /// Whether the page is the Inbox: Activity or Saved.
    pub(super) fn on_inbox(&self) -> bool {
        self.inbox.is_some() && !self.on_chat()
    }

    /// The Inbox or Chat opens, on `tab`.
    pub(super) fn ready_chat(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        if self.chat.is_none() {
            self.chat = Some(Chat::new(self.chat_habits(), window, cx));
        }
        self.show_chat_tab(tab, window, cx);
        if let Some(chat) = &self.chat {
            if chat.decisions.is_some() {
                self.engine.open_decisions();
            } else {
                self.engine.open_chat(chat.open, chat.thread);
            }
        }
    }

    fn chat_habits(&self) -> habits::Habits {
        habits::Habits::open(self.profile_dir())
    }

    /// The Inbox opened on Messages or Saved: the open channel's row has the keyboard.
    pub(super) fn focus_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.follow_chat(window, cx);
        let single = self.room(window).single;
        let Some(chat) = &mut self.chat else {
            return;
        };
        match chat.open {
            Some(open) if chat.tab == Tab::Messages && !(single && chat.reading) => {
                chat.place(list::row_name(open), cx).focus(window, cx);
            }
            _ => {
                if let Some(inbox) = &self.inbox {
                    inbox.focus.focus(window, cx);
                }
            }
        }
    }

    /// The Inbox closed: nothing is on the screen any more.
    pub(super) fn leave_chat(&mut self) {
        // What stops it is no longer on the screen.
        self.quiet_voice();
        if let Some(chat) = &mut self.chat {
            chat.menu.close();
            chat.dialog = None;
            chat.forward = None;
            chat.poll = None;
            chat.emoji = None;
            chat.hovered = None;
            chat.wanted = None;
            self.engine.open_chat(None, None);
        }
    }

    pub(super) fn show_chat_tab(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        let Some(chat) = &mut self.chat else {
            return;
        };
        if chat.tab == tab {
            return;
        }
        chat.tab = tab;
        chat.wanted = None;
        chat.reading = false;
        chat.search
            .clone()
            .update(cx, |search, cx| search.set_value("", window, cx));
        self.end_hunt();
        cx.notify();
    }

    /// Shows `channel`; the cursor goes to its composer.
    pub(super) fn open_channel(
        &mut self,
        channel: ChannelId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.inbox.is_none() {
            self.open_chat(window, cx);
        }
        self.turn_to(channel, cx);
        if let Some(chat) = &mut self.chat {
            chat.reading = true;
        }
        self.write_message(Side::Log, window, cx);
    }

    /// The channel on the screen.
    pub(super) fn channel_shown(&self) -> Option<ChannelId> {
        self.inbox.as_ref()?;
        let chat = self.chat.as_ref()?;
        chat.open.filter(|_| chat.tab == Tab::Messages)
    }

    /// The voice channel on the screen.
    pub(super) fn open_voice(&self) -> Option<ChannelId> {
        let open = self.open_conversation()?;
        let model = self.engine.model();
        let voice = model.channel(open).is_some_and(|row| row.voice);
        voice.then_some(open)
    }

    /// The channel or direct conversation on the page.
    pub(super) fn open_conversation(&self) -> Option<ChannelId> {
        self.inbox.as_ref()?;
        self.chat.as_ref()?.open
    }

    /// The conversation on the screen is `channel`'s.
    fn turn_to(&mut self, channel: ChannelId, cx: &mut Context<Self>) {
        // A topic half written is not lost.
        self.keep_topic(cx);
        let new_after = self.engine.model().read_up_to(channel);
        let Some(chat) = &mut self.chat else {
            return;
        };
        if chat.tab == Tab::Activity {
            chat.tab = Tab::Messages;
        }
        if chat.open == Some(channel) {
            return;
        }
        chat.decisions = None;
        chat.open = Some(channel);
        chat.topic = None;
        // The settings are those of the channel under them.
        chat.dialog.take_if(|dialog| dialog.editing.is_some());
        chat.details_kept.start_over();
        chat.thread = None;
        chat.hovered = None;
        chat.seek = None;
        chat.wanted = None;
        chat.tried = None;
        chat.new_after = new_after;
        chat.new_seen = None;
        chat.kept_unread = false;
        chat.came_from = None;
        chat.readings.clear();
        chat.opened.clear();
        chat.rows.clear();
        chat.log = talk::Log::new();
        self.close_idle_edits(cx);
        self.engine.open_chat(Some(channel), None);
        cx.notify();
    }

    /// Opens the thread under `message`, or under the message it answers.
    fn open_answers(&mut self, message: MessageId, window: &mut Window, cx: &mut Context<Self>) {
        let root = {
            let model = self.engine.model();
            model.message(message).map(|m| m.thread.unwrap_or(m.id))
        };
        let (Some(root), Some(chat)) = (root, &mut self.chat) else {
            return;
        };
        if chat.thread != Some(root) {
            chat.thread = Some(root);
            chat.answers = talk::Log::new();
            self.engine.open_chat(chat.open, Some(root));
            self.close_idle_edits(cx);
        }
        self.write_message(Side::Thread, window, cx);
        cx.notify();
    }

    fn close_answers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(chat) = &mut self.chat else {
            return;
        };
        if let Some(root) = chat.thread.take() {
            self.engine.open_chat(chat.open, None);
            // Back to the message the thread is under, if it is still drawn.
            match chat.rows.get(&(Side::Log, root)) {
                Some(row) => row.focus(window, cx),
                None => self.write_message(Side::Log, window, cx),
            }
        }
        cx.notify();
    }

    /// Shows a message where it was written, and marks it for a moment.
    pub(super) fn go_to_message(
        &mut self,
        id: MessageId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.go_to(id, None, window, cx);
    }

    /// As [`Self::go_to_message`], for what `notice` tells of: it counts as read once the message
    /// shows. A message that is not here is asked for, with the first of its thread, and shows
    /// when it comes.
    pub(super) fn go_to(
        &mut self,
        id: MessageId,
        notice: Option<NotificationId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let was = self.chat.as_mut().and_then(|chat| chat.wanted.take());
        let (found, missing, absent) = {
            let model = self.engine.model();
            let found = model.message(id).map(|m| (m.channel, m.thread));
            let parts = [Some(id), found.and_then(|(_, thread)| thread)];
            let mut parts = parts.into_iter().flatten();
            let missing = parts.find(|id| model.message(*id).is_none());
            let absent = missing.is_some_and(|id| model.is_absent(id));
            (found, missing, absent)
        };
        if let Some(asked) = missing {
            let again = was.is_some_and(|was| was.asked == asked);
            if again && absent {
                return self.show_toast(GONE, cx);
            }
            if self.engine.watch().borrow().connection != client::Connection::Online {
                let text = "That message is not on this computer. Try again when you are online.";
                return self.show_toast(text, cx);
            }
            if !again {
                self.engine.load_messages(vec![asked]);
            }
            if let Some(chat) = &mut self.chat {
                chat.wanted = Some(Wanted { id, notice, asked });
            }
            return;
        }
        let Some((channel, thread)) = found else {
            return;
        };
        if let Some(notice) = notice {
            let ids = vec![notice];
            self.mutate(Op::ReadNotifications { ids, read: true }, cx);
        }
        let closed = {
            let model = self.engine.model();
            match model.channel(channel) {
                Some(row) if row.archived => {
                    let name = channel_title(&model, row);
                    Some(format!("That message is in #{name}, which is archived."))
                }
                Some(_) => None,
                None => Some(GONE.to_owned()),
            }
        };
        if let Some(why) = closed {
            return self.show_toast(why, cx);
        }
        self.turn_to(channel, cx);
        let side = thread.map_or(Side::Log, |_| Side::Thread);
        let single = self.room(window).single;
        if let Some(chat) = &mut self.chat {
            if single && side == Side::Log {
                // The thread and the details would lie over it.
                chat.thread = None;
                chat.details = chat.details.map(|_| false);
            }
            chat.reading = true;
            chat.seek = Some((side, id));
        }
        match thread {
            Some(root) => self.open_answers(root, window, cx),
            None => self.write_message(Side::Log, window, cx),
        }
        self.flash(id, cx);
    }

    /// Goes from the message at `from` to the one it is about; the way back stays open.
    fn jump_from(
        &mut self,
        from: Spot,
        to: MessageId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(chat) = &mut self.chat else {
            return;
        };
        let mut lines = chat.log(from.0).lines.iter();
        if lines.any(|line| line.message() == Some(to)) {
            self.show_in((from.0, to), window, cx);
        } else {
            self.go_to_message(to, window, cx);
        }
        if let Some(chat) = &mut self.chat {
            chat.came_from = Some(from);
        }
    }

    /// Shows a message that is in the list of its side, with the keyboard on it.
    fn show_in(&mut self, spot: Spot, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(chat) = &mut self.chat {
            chat.seek = Some(spot);
            chat.row(spot, cx).focus(window, cx);
        }
        self.flash(spot.1, cx);
    }

    /// Back to where a reply or a pin was pressed.
    fn go_back_in_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let from = self.chat.as_mut().and_then(|chat| chat.came_from.take());
        if let Some(from) = from {
            self.show_in(from, window, cx);
        }
    }

    /// Goes to the message someone asked for once it is here, or says that it never will be.
    pub(super) fn follow_wanted(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(wanted) = self.chat.as_ref().and_then(|chat| chat.wanted) {
            self.go_to(wanted.id, wanted.notice, window, cx);
        }
    }

    fn flash(&mut self, id: MessageId, cx: &mut Context<Self>) {
        let done = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(message::FLASH).await;
            // The window may be gone; nothing to clear then.
            let _ = this.update(cx, |this, cx| {
                if let Some(chat) = &mut this.chat {
                    chat.flash = None;
                }
                cx.notify();
            });
        });
        if let Some(chat) = &mut self.chat {
            chat.flash = Some((id, done));
        }
        cx.notify();
    }

    /// Opens the direct conversation with `user`, making it if there is none yet.
    pub(super) fn message_person(
        &mut self,
        user: UserId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (channel, known) = {
            let model = self.engine.model();
            let channel = domain::direct_channel(model.me(), user);
            (channel, model.channel(channel).is_some())
        };
        let opens = known || (self.can_write(cx) && self.mutate(Op::OpenDirect { user }, cx));
        if !opens {
            return;
        }
        self.open_channel(channel, window, cx);
    }

    /// Whether this person may open a direct conversation with `user`.
    pub(super) fn may_message(&self, user: UserId) -> bool {
        may_message(&self.engine.model(), user)
    }

    /// Everything the page draws from follows the model: called before each draw.
    fn follow_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let version = self.engine.watch().borrow().version;
        let Some(chat) = &mut self.chat else {
            return;
        };
        if chat.listed.as_ref().is_none_or(|(at, _)| *at != version) {
            let model = self.engine.model();
            chat.slots = avatar_slots(&model);
            chat.listed = Some((version, Rc::new(list::read(&model, &chat.slots))));
        }
        let gone = |channel: ChannelId| {
            let model = self.engine.model();
            model.channel(channel).is_none_or(|row| row.archived)
        };
        if chat.open.is_some_and(gone) {
            chat.open = None;
        }
        if chat.decisions.is_some() {
            self.follow_decisions(version, window, cx);
        } else if chat.open.is_none() {
            let first = chat.listed.as_ref().and_then(|(_, listed)| listed.first());
            chat.reading &= first.is_some();
            if let Some(first) = first {
                self.turn_to(first, cx);
            }
        }
        self.follow_logs(version, window, cx);
        self.follow_typing(cx);
    }

    /// Whether `message` is on the screen already.
    pub(super) fn sees(&self, message: &protocol::MessageRow, window: &Window) -> bool {
        let chat = self.chat.as_ref();
        let place = chat.map(|chat| (chat.open, chat.thread));
        if let Some(root) = message.thread {
            self.reads(Side::Thread, window) && place.is_some_and(|p| p.1 == Some(root))
        } else {
            let open = place.is_some_and(|p| p.0 == Some(message.channel));
            open && self.reads(Side::Log, window)
        }
    }

    /// Whether `side` is on the screen of a window in front.
    fn reads(&self, side: Side, window: &Window) -> bool {
        window.is_window_active() && self.on_screen(side, window)
    }

    /// With room for one pane the thread, the details and the task sheet each cover the messages;
    /// the decision log always does.
    fn on_screen(&self, side: Side, window: &Window) -> bool {
        let single = self.room(window).single;
        let open = self.chat.as_ref().and_then(|chat| chat.open);
        self.chat_shown()
            && !(single && self.panel.is_some())
            && !open.is_some_and(|channel| self.call_covers(channel))
            && (self.chat.as_ref()).is_some_and(|chat| match side {
                Side::Log => {
                    let covered = chat.thread.is_some() || self.asked_details();
                    chat.open.is_some() && (!single || (chat.reading && !covered))
                }
                Side::Thread => chat.thread.is_some() && (!single || chat.reading),
            })
    }

    /// The write that marks what is on the screen as read, down to its end.
    fn reading_op(&self, window: &Window) -> Option<Op> {
        let chat = self.chat.as_ref()?;
        let model = self.engine.model();
        if self.reads(Side::Log, window) && !chat.kept_unread && chat.log.at_end() {
            let open = chat.open?;
            if let Some(op) = model.read_channel(open) {
                return Some(op);
            }
            let ids = model.missed_calls(open);
            if !ids.is_empty() {
                return Some(Op::ReadNotifications { ids, read: true });
            }
        }
        let thread = chat.thread.filter(|_| self.reads(Side::Thread, window))?;
        let notices = model.chat_notices().into_iter();
        let ids: Vec<NotificationId> = notices
            .filter(|n| n.thread == Some(thread) && !model.notice_read(n))
            .map(|n| n.id)
            .take(domain::READ_BATCH_MAX)
            .collect();
        (!ids.is_empty()).then_some(Op::ReadNotifications { ids, read: true })
    }

    fn room(&self, window: &Window) -> Room {
        let width = self.page_width(window);
        let single = width < SINGLE;
        Room {
            single,
            tight: width < TIGHT,
            floats: width < FLOATS,
            call: None,
            wide: width - if single { 0. } else { list::WIDTH },
        }
    }

    /// The messages that page up and page down move through.
    pub(super) fn chat_log(&self) -> Option<gpui_kit::ListState> {
        let chat = self.chat.as_ref()?;
        if let Some(log) = &chat.decisions {
            return Some(log.scroll.clone());
        }
        chat.open?;
        Some(chat.log(Side::Log).scroll.clone())
    }

    fn details_shown(&self, window: &Window) -> bool {
        let asked = self.chat.as_ref().and_then(|chat| chat.details);
        let open = self.chat.as_ref().and_then(|chat| chat.open);
        // Beside a call they only come when someone asks for them.
        if open.is_some_and(|channel| self.call_aside(channel, 0.).is_some()) {
            return asked == Some(true);
        }
        let wide = crate::scale::design(window.viewport_size().width) >= ROOMY;
        asked.unwrap_or_else(|| wide && !self.room(window).floats)
    }

    fn toggle_details(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let shown = self.details_shown(window);
        // The decision log has none.
        if let Some(chat) = self.chat.as_mut().filter(|chat| chat.open.is_some()) {
            // A thread stands in their place: the button brings them back.
            let covered = chat.thread.take().is_some();
            chat.details = Some(covered || !shown);
            self.engine.open_chat(chat.open, None);
        }
        cx.notify();
    }

    /// The cursor goes to the composer under `side`; where there is none, the list has the keyboard.
    fn write_message(&mut self, side: Side, window: &mut Window, cx: &mut Context<Self>) {
        let place = self.writing_place(side);
        let place = place.filter(|place| !self.call_covers(place.0));
        match place.filter(|place| self.writes(*place) == Some((true, false))) {
            Some(place) => {
                let input = self.composer(place, window, cx).input.clone();
                input.update(cx, |input, cx| input.focus(window, cx));
            }
            None => self.focus_chat(window, cx),
        }
        cx.notify();
    }

    /// The cursor in the field of the open channel, where there is one.
    pub(super) fn write_to_channel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.write_message(Side::Log, window, cx);
    }

    /// Whether this person may write in `channel` as they are, without joining it first.
    pub(super) fn may_write_in(&self, channel: ChannelId) -> bool {
        self.writes((channel, None)) == Some((true, false))
    }

    /// Names `user` in the message being written to `channel`.
    pub(super) fn mention_in(
        &mut self,
        channel: ChannelId,
        user: UserId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let handle = {
            let model = self.engine.model();
            let member = model.member(user);
            member.and_then(|member| domain::mention_handle(&member.email))
        };
        if let Some(handle) = handle {
            self.add_to_composer((channel, None), &format!("@{handle} "), true, window, cx);
        }
    }

    /// `user` as the chat and its calls show them.
    pub(super) fn who_is(&self, model: &client::Model, user: UserId) -> Who {
        match &self.chat {
            Some(chat) => who(model, &chat.slots, user),
            None => who(model, &HashMap::new(), user),
        }
    }

    /// Where the composer under `side` writes to.
    fn writing_place(&self, side: Side) -> Option<Place> {
        let chat = self.chat.as_ref()?;
        let channel = chat.open?;
        match side {
            Side::Log => Some((channel, None)),
            Side::Thread => Some((channel, Some(chat.thread?))),
        }
    }

    /// Esc on Messages or Saved, the innermost thing first; false when nothing was open.
    pub(super) fn dismiss_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.close_chat_popup(window, cx) {
            return true;
        }
        if !self.chat_shown() {
            return false;
        }
        if self.leave_talk(window, cx)
            || self.leave_topic(window, cx)
            || self.cancel_edit(window, cx)
            || self.cancel_reply_here(window, cx)
            || self.dismiss_decision_search(window, cx)
        {
            return true;
        }
        let room = self.room(window);
        let details = self.details_shown(window);
        let called = self.chat.as_ref().and_then(|chat| chat.open);
        if called.is_some_and(|channel| self.is_calling(channel)) && self.shrink_call() {
            return true;
        }
        let Some(chat) = &mut self.chat else {
            return false;
        };
        let searching = chat.search.focus_handle(cx).is_focused(window);
        if searching || !chat.query.is_empty() || chat.hunt.narrow.any() {
            chat.search
                .clone()
                .update(cx, |search, cx| search.set_value("", window, cx));
            self.end_hunt();
            self.focus_chat(window, cx);
            return true;
        }
        let place = chat.open.map(|channel| (channel, None));
        let writes = place.and_then(|place| chat.composers.get(&place));
        let writing = writes.is_some_and(|c| c.input.focus_handle(cx).is_focused(window));
        // Wherever the focus is, but out of the text beside it first.
        if chat.thread.is_some() && (!writing || room.floats) {
            self.close_answers(window, cx);
            return true;
        }
        // The decision log has none.
        if details && room.floats && chat.open.is_some() {
            chat.details = Some(false);
            return true;
        }
        if room.single && chat.reading {
            chat.reading = false;
            self.focus_chat(window, cx);
            return true;
        }
        if writing {
            // Out of the text, onto the newest message; the draft stays.
            return self.focus_last_message(Side::Log, window, cx);
        }
        false
    }

    /// J and K, the arrows: through the channels, or through the messages from one of them.
    pub(super) fn step_chat(
        &mut self,
        (rows, columns): (isize, isize),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(chat) = &mut self.chat else {
            return;
        };
        let on = chat.focused_message(window, cx);
        let listed = (chat.shown.iter()).any(|id| {
            let row = chat.places.get(&list::row_name(*id));
            row.is_some_and(|row| row.is_focused(window))
        });
        if chat.decisions.is_some() && !listed && columns == 0 {
            self.step_decision(rows, window, cx);
            return;
        }
        match (on, columns) {
            (Some(spot), 0) => self.step_message(spot, rows, window, cx),
            (Some((Side::Thread, _)), -1) | (None, 1) => {
                self.focus_last_message(Side::Log, window, cx);
            }
            (Some((Side::Log, _)), -1) => self.focus_chat(window, cx),
            (Some((Side::Log, _)), 1) if chat.thread.is_some() => {
                self.focus_last_message(Side::Thread, window, cx);
            }
            (None, 0) => self.step_channel(rows, window, cx),
            _ => {}
        }
    }

    fn step_message(
        &mut self,
        (side, id): Spot,
        rows: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(chat) = &mut self.chat else {
            return;
        };
        let log = chat.log(side);
        let Some(at) = log.lines.iter().position(|l| l.message() == Some(id)) else {
            return;
        };
        let next = if rows < 0 {
            (0..at).rev().find(|at| log.lines[*at].message().is_some())
        } else {
            (at + 1..log.lines.len()).find(|at| log.lines[*at].message().is_some())
        };
        let Some((at, id)) = next.and_then(|at| Some((at, log.lines[at].message()?))) else {
            return;
        };
        // In view first, so the message is drawn when it takes the keyboard.
        log.scroll.scroll_to_reveal_item(at);
        chat.row((side, id), cx).focus(window, cx);
        cx.notify();
    }

    /// True when there was a message to go to.
    fn focus_last_message(
        &mut self,
        side: Side,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(chat) = &mut self.chat else {
            return false;
        };
        let last = chat.log(side).lines.iter().rev().find_map(|l| l.message());
        let Some(last) = last else {
            return false;
        };
        chat.log(side).to_end();
        chat.row((side, last), cx).focus(window, cx);
        cx.notify();
        true
    }
}

/// What the keys do on Messages and Saved, and on a message.
pub(super) fn actions(root: Stateful<Div>, cx: &mut Context<Workspace>) -> Stateful<Div> {
    macro_rules! on_message {
        ($root:expr, $($action:ident => $act:ident),*) => {
            $root$(.on_action(cx.listener(|this, _: &$action, window, cx| {
                this.act_on_focused(menus::Act::$act, window, cx);
            })))*
        };
    }
    let root = on_message!(root, MakeTask => Task, SaveMessage => Save, PinMessage => Pin,
        MarkDecision => Decide, ShareMessage => Share, CopyMessageLink => CopyLink,
        ReplyInThread => Thread, UnreadFromHere => Unread);
    root.on_action(cx.listener(|this, _: &NewMessage, window, cx| {
        this.new_message(window, cx);
    }))
    .on_action(cx.listener(|this, _: &NewChannel, window, cx| this.new_channel(window, cx)))
    .on_action(cx.listener(|this, _: &SearchMessages, window, cx| {
        this.show_tab_for_search(window, cx);
    }))
    .on_action(cx.listener(|this, _: &WriteMessage, window, cx| {
        if let Some(chat) = &mut this.chat {
            chat.reading = true;
        }
        this.write_message(Side::Log, window, cx);
    }))
    .on_action(cx.listener(|this, _: &ToggleDetails, window, cx| this.toggle_details(window, cx)))
    .on_action(cx.listener(|this, _: &MessageMenu, window, cx| {
        this.open_message_menu(window, cx);
    }))
    .on_action(cx.listener(|this, _: &EditLast, window, cx| this.edit_last(window, cx)))
    .on_action(cx.listener(|this, _: &Bold, window, cx| {
        this.format_text(marks::Format::Bold, window, cx);
    }))
    .on_action(cx.listener(|this, _: &Italic, window, cx| {
        this.format_text(marks::Format::Italic, window, cx);
    }))
    .on_action(cx.listener(|this, _: &Strike, window, cx| {
        this.format_text(marks::Format::Struck, window, cx);
    }))
    .on_action(cx.listener(|this, _: &MarkCode, window, cx| {
        this.format_text(marks::Format::Code, window, cx);
    }))
    .on_action(cx.listener(|this, _: &HideText, window, cx| {
        this.format_text(marks::Format::Hidden, window, cx);
    }))
    .on_action(cx.listener(|this, _: &LinkText, window, cx| {
        this.format_text(marks::Format::Link, window, cx);
    }))
    .on_action(cx.listener(|this, _: &OpenDecisions, window, cx| {
        this.open_decision_log(window, cx);
    }))
}

/// What the keys of a comment do on a message; the task sheet hears them everywhere else.
fn message_keys(root: Stateful<Div>, cx: &mut Context<Workspace>) -> Stateful<Div> {
    use super::{DeleteComment, EditComment, ReactToComment, ReplyToComment};
    macro_rules! on_message {
        ($root:expr, $($action:ident => $act:ident),*) => {
            $root$(.on_action(cx.listener(|this, _: &$action, window, cx| {
                this.act_on_focused(menus::Act::$act, window, cx);
            })))*
        };
    }
    on_message!(root, ReplyToComment => Reply, ReactToComment => React, EditComment => Edit,
        DeleteComment => Delete)
}

/// The list's head: the title with Mark everything read and New, search, and the Inbox's two tabs.
pub(super) fn head(
    this: &mut Workspace,
    search: &Entity<InputState>,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    let counts = this.waiting_counts();
    let chat = this.chat.as_ref()?;
    let (tab, tabs) = (chat.tab, chat.tabs.clone());
    let activity = tab == Tab::Activity;
    let messages = tab == Tab::Messages;
    let title = page_name(tab);
    let may_start = messages && this.may_start();
    Some({
        let page = tokens::page(p.mode);
        div()
            .pt(px(20.))
            .px(px(16.))
            .pb(px(12.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .h(px(32.))
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(
                        div()
                            .id("inbox-title")
                            .role(Role::Heading)
                            .aria_label(title)
                            .flex_1()
                            .text_size(px(20.))
                            .line_height(px(28.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(page.tx)
                            .child(title),
                    )
                    .child(
                        tool(
                            "inbox-read-all",
                            hint("Mark everything read, Shift+U"),
                            (Icon::Check, 15.),
                            p,
                            |this, _, cx| this.read_everything(cx),
                            cx,
                        )
                        .size(px(32.)),
                    )
                    .when(may_start, |row| {
                        row.child(
                            tool(
                                "chat-new",
                                "New message or channel",
                                (Icon::Edit, 15.),
                                p,
                                Workspace::open_new_menu,
                                cx,
                            )
                            .size(px(32.)),
                        )
                    }),
            )
            .child(search_field(
                search,
                "inbox-search",
                if activity {
                    "Search inbox"
                } else {
                    "Search messages"
                },
                &page,
            ))
            .children(hunt::chips(this, p, cx))
            .when(!messages, |head| {
                head.child(tab_row(&tabs, tab, counts, p, cx))
            })
    })
}

const fn page_name(tab: Tab) -> &'static str {
    match tab {
        Tab::Messages => "Chat",
        Tab::Activity | Tab::Saved => "Inbox",
    }
}

fn search_field(
    search: &Entity<InputState>,
    name: &'static str,
    label: &'static str,
    page: &PageColors,
) -> Div {
    div()
        .debug_selector(move || name.to_owned())
        .h(px(36.))
        .px(px(12.))
        .flex()
        .items_center()
        .gap(px(9.))
        .rounded(px(10.))
        .border_1()
        .border_color(page.b2)
        .bg(page.card)
        .child(ui::icon(Icon::Search, 15., page.mu))
        .child(
            div().flex_1().min_w_0().child(
                Input::new(search)
                    .aria_label(label)
                    .appearance(false)
                    .p_0()
                    .text_size(px(13.)),
            ),
        )
}

fn tab_row(
    focus: &[FocusHandle; 2],
    now: Tab,
    counts: Counts,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let tabs = Tab::INBOX.into_iter().zip(focus).map(|(tab, focus)| {
        let name = tab.name();
        let count = if tab == Tab::Activity {
            counts.activity
        } else {
            0
        };
        let label = match count {
            0 => name.to_owned(),
            count => format!("{name}, {count} unread"),
        };
        let id = SharedString::from(format!("inbox-tab-{name}"));
        segmented::tab(id, label, tab == now, focus, Size::Large, p.mode)
            .flex_1()
            .px(px(6.))
            .gap(px(7.))
            .on_click(cx.listener(move |this, _, window, cx| this.show_chat_tab(tab, window, cx)))
            .child(name)
            .when(count > 0, |tab| {
                tab.child(
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::NORMAL)
                        .font_features(theme::tabular())
                        .text_color(page.mu)
                        .child(count.to_string()),
                )
            })
    });
    let tabs: Vec<_> = tabs.collect();
    segmented::track("inbox-tabs", "Inbox", Size::Large, p.mode).children(tabs)
}

/// Messages or Saved: the list, the conversation, and what stands beside it.
pub(super) fn render(
    this: &mut Workspace,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    if !this.chat_shown() {
        return None;
    }
    this.follow_chat(window, cx);
    let tried = this.chat.as_ref().and_then(|chat| chat.tried.clone());
    if let Some(op) = this
        .reading_op(window)
        .filter(|op| tried.as_ref() != Some(op))
    {
        if let Some(chat) = &mut this.chat {
            chat.tried = Some(op.clone());
        }
        // A write cannot start in the middle of a draw.
        cx.defer_in(window, move |this, _, cx| {
            this.mutate(op, cx);
        });
    }
    let room = this.room(window);
    let (reading, open, thread) = {
        let chat = this.chat.as_ref()?;
        (chat.reading, chat.open, chat.thread)
    };
    let beside = !room.single || reading;
    let list = (!room.single || !reading).then(|| list::pane(this, room, p, window, cx));
    let aside = open
        .filter(|_| beside)
        .and_then(|channel| this.call_aside(channel, room.wide));
    let call = aside
        .filter(|aside| *aside != Aside::Instead)
        .and_then(|_| screen::page(this, p, window, cx));
    if aside == Some(Aside::Closed) {
        let parts = call.into_iter().collect();
        return Some(whole(this, list.flatten(), parts, cx));
    }
    let details = this.details_shown(window);
    let room = if call.is_some() {
        Room {
            single: false,
            tight: true,
            floats: true,
            call: aside,
            wide: screen::CHAT,
        }
    } else {
        room
    };
    let talk = match open {
        Some(channel) if !room.single || reading => talk::pane(
            this,
            channel,
            room,
            details && thread.is_none(),
            p,
            window,
            cx,
        ),
        None if !room.single || reading => {
            decisions::pane(this, room, p, cx).or_else(|| Some(nothing_open(p)))
        }
        _ => None,
    };
    let side = open.filter(|_| beside).and_then(|channel| match thread {
        Some(first) => side::thread(this, channel, first, room, p, window, cx),
        None if details && (!room.single || this.asked_details()) => {
            details::details(this, channel, room, p, cx)
        }
        None => None,
    });
    let Some(call) = call else {
        let parts = talk.into_iter().chain(side).collect();
        return Some(whole(this, list.flatten(), parts, cx));
    };
    let page = tokens::page(p.mode);
    let messages = div()
        .relative()
        .w(px(screen::CHAT))
        .h_full()
        .flex()
        .overflow_hidden()
        .border_l_1()
        .border_color(page.b1)
        .bg(page.bg)
        .children(talk)
        .children(side);
    let messages = motion::sheet_in("call-messages", messages);
    let place = if aside == Some(Aside::Over) {
        let place = div().absolute().top_0().bottom_0().right_0();
        place.occlude().shadow(ui::lifted(p))
    } else {
        div().flex_none().h_full()
    };
    let parts = vec![call, place.child(messages).into_any_element()];
    Some(whole(this, list.flatten(), parts, cx))
}

/// The page itself, which its keys belong to.
fn whole(
    this: &Workspace,
    list: Option<AnyElement>,
    parts: Vec<AnyElement>,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let focus = this.inbox.as_ref().map(|inbox| &inbox.focus);
    let name = page_name(this.chat.as_ref().map_or(Tab::Messages, |chat| chat.tab));
    message_keys(
        div()
            .id("inbox")
            .key_context("Inbox")
            .when_some(focus, InteractiveElement::track_focus)
            .role(Role::Region)
            .aria_label(name),
        cx,
    )
    .flex_1()
    .min_w_0()
    .h_full()
    .flex()
    .relative()
    .overflow_hidden()
    .children(list)
    .children(parts)
    .into_any_element()
}

fn nothing_open(p: &Palette) -> AnyElement {
    let page = tokens::page(p.mode);
    div()
        .flex_1()
        .flex()
        .items_center()
        .justify_center()
        .child(kit::nothing(
            "No conversation yet",
            "Start one with New message or channel.",
            &page,
        ))
        .into_any_element()
}

impl Workspace {
    fn asked_details(&self) -> bool {
        self.chat.as_ref().and_then(|chat| chat.details) == Some(true)
    }

    fn show_tab_for_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(chat) = &mut self.chat else {
            return;
        };
        if chat.tab == Tab::Activity {
            return;
        }
        if chat.tab == Tab::Messages && self.search_decisions(window, cx) {
            return;
        }
        let Some(chat) = &mut self.chat else {
            return;
        };
        chat.reading = false;
        chat.search
            .update(cx, |search, cx| search.focus(window, cx));
        cx.notify();
    }

    /// Whether this person may start a conversation or a channel at all: guests only answer.
    fn may_start(&self) -> bool {
        let actor = self.engine.model().actor(None);
        actor.is_some_and(|actor| domain::can_start_chats(&actor))
    }

    /// Everything counts as read: every channel, and everything in Activity. Reading has no Undo.
    pub(super) fn read_everything(&mut self, cx: &mut Context<Self>) {
        let ops: Vec<Op> = {
            let model = self.engine.model();
            let read = model.unread_channels().into_keys();
            let mut ops: Vec<Op> = read.filter_map(|id| model.read_channel(id)).collect();
            let tasks = model.inbox().into_iter().filter(|row| !row.read);
            let chat = model.chat_notices().into_iter();
            let chat = chat.filter(|row| !model.notice_read(row));
            let weeks = model.week_notices().filter(|row| !row.read);
            let ids: Vec<NotificationId> = tasks
                .map(|row| row.id)
                .chain(chat.map(|row| row.id))
                .chain(weeks.map(|row| row.id))
                .collect();
            ops.extend(
                ids.chunks(domain::READ_BATCH_MAX)
                    .map(|ids| Op::ReadNotifications {
                        ids: ids.to_vec(),
                        read: true,
                    }),
            );
            ops
        };
        // The same words with nothing left unread.
        if ops.is_empty() || self.send(ops, cx) {
            self.show_toast("Everything is marked read", cx);
        }
    }

    fn set_channel_notify(&mut self, channel: ChannelId, notify: Notify, cx: &mut Context<Self>) {
        self.edit(vec![Op::SetChannelNotify { channel, notify }], cx);
    }

    /// Nothing is heard of `channel` until then; `None` ends that.
    fn mute_channel(&mut self, channel: ChannelId, until_ms: Option<i64>, cx: &mut Context<Self>) {
        let Some(step) = self.edit(vec![Op::MuteChannel { channel, until_ms }], cx) else {
            return;
        };
        let said = if until_ms.is_some() {
            menus::heard_name(&self.engine.model(), channel)
        } else {
            "You hear this channel again".to_owned()
        };
        self.show_undo(said, step, cx);
    }

    /// Shows `issue` in the sheet over the conversation.
    pub(super) fn open_task(
        &mut self,
        issue: IssueId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let project = self.engine.model().issue(issue).map(|row| row.project);
        let Some(project) = project else {
            return self.show_toast("That task is not here any more.", cx);
        };
        if self.selected != Some(project) {
            self.selected = Some(project);
            self.reset_view();
        }
        self.open_panel(issue, window, cx);
    }

    /// Asks for older messages when the top of a list is near.
    fn load_older_near_top(&self, side: Side) {
        let Some(chat) = &self.chat else {
            return;
        };
        let scope = match (side, chat.open, chat.thread) {
            (Side::Log, Some(channel), _) => MessageScope::Channel { channel },
            (Side::Thread, _, Some(root)) => MessageScope::Thread { root },
            _ => return,
        };
        let near = chat.seek.is_some_and(|(at, _)| at == side) || chat.log(side).near_top();
        if near && self.engine.model().has_older_messages(&scope) {
            self.engine.load_older_messages(&scope);
        }
    }
}

#[cfg(test)]
mod tests;
