//! The left side: channels and people with what is unread, what a search finds, and Saved
//! (`Inbox.dc.html:85-141`).
use crate::ui::Clickable as _;
use std::{collections::HashMap, rc::Rc};

use client::{Shelf, shelf_of};
use domain::{ChannelId, ChannelKind, MessageId, Shows, UserId};
use gpui_kit::{
    AnyElement, Div, FontWeight, MouseButton, MouseDownEvent, Role, SharedString, Stateful, Window,
    component::tooltip::Tooltip, div, prelude::*, transparent_black,
};
use protocol::{MessageRow, ScheduledMessageRow};

use super::{
    Room, Tab, Who, Workspace, channel_title, decisions, groups, head, hunt,
    later::{at_text, part_title, scheduled_row},
    menus::{Act, Kind},
    place_name,
    talk::{client_pill, kind_icon, ringed},
    tool, who,
};
use crate::{
    icons::Icon,
    motion,
    scale::px,
    theme::{self, Palette},
    ui::{
        self,
        tokens::{self, PageColors},
    },
    views::{
        call::{carry, limited, live},
        people::kit,
        planning::{clock_at, date_text, day_at, today},
        status,
    },
};

/// Most messages a search shows.
const FOUND: usize = 50;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum Section {
    Channels,
    Directs,
    /// Public channels this person is not in.
    More,
    Voice,
    /// Where this person keeps channels themself.
    Own(Shelf),
}

impl Section {
    fn key(self) -> String {
        match self {
            Self::Channels => "0".to_owned(),
            Self::Directs => "1".to_owned(),
            Self::More => "2".to_owned(),
            Self::Voice => "3".to_owned(),
            Self::Own(Shelf::Favourites) => "favourites".to_owned(),
            Self::Own(Shelf::Group(id)) => id.to_string(),
        }
    }

    const fn shelf(self) -> Option<Shelf> {
        match self {
            Self::Own(of) => Some(of),
            _ => None,
        }
    }
}

/// A channel or a person in the list.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is one independent thing the row says"
)]
#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    id: ChannelId,
    name: String,
    kind: ChannelKind,
    /// The other person of a direct channel, and their status in words.
    other: Option<(Who, String)>,
    unread: usize,
    /// There are more unread than this device holds.
    more: bool,
    /// Some of it is meant for this person.
    to_me: bool,
    muted: bool,
    /// Something they began to write there waits on this device.
    draft: bool,
    voice: bool,
    /// Who is in its call.
    talking: Vec<(UserId, Who)>,
    /// "3/10" where the call is limited.
    limit: Option<String>,
    full: bool,
    /// What the call is about.
    about: String,
}

impl Entry {
    fn label(&self) -> String {
        let mut label = self.name.clone();
        match &self.other {
            Some((_, status)) => label.extend([", ", status]),
            None if self.kind == ChannelKind::Client => {
                label.push_str(", a client can see this channel");
            }
            None if self.kind == ChannelKind::Private => label.push_str(", private"),
            None => {}
        }
        if self.voice {
            label.push_str(", voice channel");
        }
        match self.talking.len() {
            0 => {}
            1 => label.push_str(", 1 person in the call"),
            count => label.extend([", ", &count.to_string(), " people in the call"]),
        }
        if self.full {
            label.push_str(", full");
        }
        if !self.about.is_empty() {
            label.extend([", about ", &self.about]);
        }
        if self.muted {
            label.push_str(", muted");
        }
        if self.draft {
            label.push_str(", unsent text");
        }
        if self.unread > 0 {
            label.extend([", ", &self.count(), " unread"]);
        }
        label
    }

    fn count(&self) -> String {
        format!("{}{}", self.unread, if self.more { "+" } else { "" })
    }
}

/// Everything the list shows, read once for each state of the model.
#[derive(Debug, Default)]
pub(super) struct Listed {
    channels: Vec<Entry>,
    directs: Vec<Entry>,
    more: Vec<Entry>,
    voice: Vec<Entry>,
    /// The favourites, then this person's groups, each with its name.
    own: Vec<(Shelf, String, Vec<Entry>)>,
    /// The channel last written in: the one to open first.
    newest: Option<ChannelId>,
}

impl Listed {
    pub(super) fn first(&self) -> Option<ChannelId> {
        let sections = self.sections();
        let mut all = sections.flat_map(|section| self.of(section));
        self.newest.or_else(|| all.next().map(|entry| entry.id))
    }

    /// The parts of the list from the top.
    fn sections(&self) -> impl Iterator<Item = Section> {
        let own = self.own.iter().map(|(shelf, ..)| Section::Own(*shelf));
        own.chain([
            Section::Channels,
            Section::Voice,
            Section::Directs,
            Section::More,
        ])
    }

    fn name(&self, section: Section) -> String {
        match section {
            Section::Channels => "Channels".to_owned(),
            Section::Directs => "Direct messages".to_owned(),
            Section::More => "More channels".to_owned(),
            Section::Voice => "Voice".to_owned(),
            Section::Own(spot) => {
                let own = self.own.iter().find(|(of, ..)| *of == spot);
                own.map_or_else(String::new, |(_, name, _)| name.clone())
            }
        }
    }

    fn of(&self, section: Section) -> &[Entry] {
        match section {
            Section::Channels => &self.channels,
            Section::Directs => &self.directs,
            Section::More => &self.more,
            Section::Voice => &self.voice,
            Section::Own(spot) => {
                let own = self.own.iter().find(|(of, ..)| *of == spot);
                own.map_or(&[], |(.., entries)| entries)
            }
        }
    }
}

pub(super) fn read(model: &client::Model, slots: &HashMap<UserId, ui::Face>) -> Listed {
    let unread = model.unread_channels();
    let entry = |row: &protocol::ChannelRow| {
        let waits = unread.get(&row.id).copied().unwrap_or_default();
        let other = model.direct_with(row.id);
        Entry {
            id: row.id,
            name: channel_title(model, row),
            kind: row.kind,
            other: other.map(|user| {
                let status = status::line(&model.status(user));
                (who(model, slots, user), status)
            }),
            unread: waits.messages.max(waits.to_me),
            more: waits.more,
            to_me: waits.to_me > 0 || other.is_some(),
            muted: model.is_quiet(row.id),
            draft: model.has_draft(row.id),
            voice: row.voice,
            talking: (model.in_voice(row.id).into_iter())
                .map(|user| (user, who(model, slots, user)))
                .collect(),
            limit: limited(model, row.id),
            full: row.voice && model.in_voice(row.id).len() >= domain::call_places(row.call_places),
            about: (model.call(row.id)).map_or_else(String::new, |call| call.about.clone()),
        }
    };
    let mut listed = Listed::default();
    let layout = model.channel_layout();
    let kept = |channels: &[ChannelId]| -> Vec<Entry> {
        let rows = channels.iter().filter_map(|id| model.channel(*id));
        rows.filter(|row| !row.archived).map(entry).collect()
    };
    let favourites = kept(&layout.favourites);
    listed.own.extend(
        (!favourites.is_empty()).then(|| (Shelf::Favourites, "Favourites".to_owned(), favourites)),
    );
    let groups = layout.groups.iter();
    let groups = groups.map(|g| (Shelf::Group(g.id), g.name.clone(), kept(&g.channels)));
    listed.own.extend(groups);
    for row in model.channels() {
        if shelf_of(layout, row.id).is_some() {
            continue;
        }
        let member = model.room(row.id).is_some_and(|room| room.member);
        let to = if row.voice {
            &mut listed.voice
        } else if member {
            &mut listed.channels
        } else {
            &mut listed.more
        };
        to.push(entry(row));
    }
    let directs = model.directs().into_iter();
    listed.directs = directs
        .filter(|(row, _)| shelf_of(layout, row.id).is_none())
        .map(|(row, _)| entry(row))
        .collect();
    let written = model.last_written();
    let own = listed.own.iter().flat_map(|(.., entries)| entries);
    let own = own.filter(|entry| entry.kind != ChannelKind::Direct);
    let newest = listed.channels.iter().chain(&listed.voice).chain(own);
    let newest = newest.max_by_key(|entry| written.get(&entry.id).copied());
    listed.newest = newest.map(|entry| entry.id);
    listed
}

/// The name of a channel's row among the keyboard's places.
pub(super) fn row_name(channel: ChannelId) -> SharedString {
    format!("channel-{channel}").into()
}

impl Workspace {
    /// ↑ and ↓ in the list: the next channel shows at once.
    pub(super) fn step_channel(
        &mut self,
        rows: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(chat) = &mut self.chat else {
            return;
        };
        let shown = chat.shown.clone();
        let focused = shown.iter().position(|id| {
            let row = chat.places.get(&row_name(*id));
            row.is_some_and(|row| row.is_focused(window))
        });
        let open = || shown.iter().position(|id| Some(*id) == chat.open);
        let next = match focused.or_else(open) {
            Some(at) => at.saturating_add_signed(rows),
            None => 0,
        };
        let Some(next) = shown.get(next.min(shown.len().saturating_sub(1))) else {
            return;
        };
        chat.place(row_name(*next), cx).focus(window, cx);
        if chat.tab == Tab::Messages {
            self.turn_to(*next, cx);
        }
    }

    fn fold_section(&mut self, section: Section, cx: &mut Context<Self>) {
        if let Some(chat) = &mut self.chat
            && !chat.closed.remove(&section)
        {
            chat.closed.insert(section);
        }
        cx.notify();
    }
}

/// The pane: the shared head, then the list, what the search finds, or Saved.
pub(super) fn pane(
    this: &mut Workspace,
    room: Room,
    p: &Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let chat = this.chat.as_ref()?;
    let (search, tab, query) = (chat.search.clone(), chat.tab, chat.query.clone());
    let narrow = chat.hunt.narrow;
    let head = head(this, &search, p, cx)?;
    let body = match tab {
        Tab::Saved => saved(this, &query, p, cx),
        _ if query.is_empty() && !narrow.any() => channels(this, p, window, cx),
        _ => found(this, &query, p, window, cx),
    };
    let label = match tab {
        Tab::Saved => "Saved messages",
        _ => "Channels and people",
    };
    let page = tokens::page(p.mode);
    Some(
        frame(room.single, &page)
            .child(head)
            .child(
                div()
                    .id("chat-list")
                    .debug_selector(|| "chat-list".to_owned())
                    .role(Role::List)
                    .aria_label(label)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(8.))
                    .pb(px(16.))
                    .children(body),
            )
            .into_any_element(),
    )
}

/// How wide it is beside the conversation.
pub(super) const WIDTH: f32 = 296.;

/// The pane's box: beside the conversation, or the whole page.
pub(in crate::views) fn frame(single: bool, page: &PageColors) -> Div {
    div()
        .map(|pane| {
            if single {
                pane.flex_1()
            } else {
                pane.w(px(WIDTH)).flex_none().border_r_1()
            }
        })
        .relative()
        .min_w_0()
        .h_full()
        .flex()
        .flex_col()
        .border_color(page.b1)
        .bg(page.pane)
}

fn channels(
    this: &mut Workspace,
    p: &Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Vec<AnyElement> {
    let may_start = this.may_start();
    let carries = this.carries_someone();
    let voice = this.engine.model().voice_offered();
    let Some(chat) = &mut this.chat else {
        return Vec::new();
    };
    let Some(listed) = chat.listed.as_ref().map(|(_, listed)| Rc::clone(listed)) else {
        return Vec::new();
    };
    let mut shown = Vec::new();
    let mut parts = Vec::new();
    let dragging = cx.has_active_drag() && !carries;
    let favourites = Section::Own(Shelf::Favourites);
    // A first favourite needs a place to be dropped on.
    let first = (dragging && !listed.sections().any(|s| s == favourites)).then_some(favourites);
    for section in first.into_iter().chain(listed.sections()) {
        let entries = listed.of(section);
        let stays = match section {
            Section::Own(_) => true,
            Section::Channels | Section::Directs => may_start,
            Section::Voice => may_start && voice,
            Section::More => false,
        };
        if entries.is_empty() && !stays {
            continue;
        }
        let open = !chat.closed.contains(&section);
        // A closed section still shows what waits, and where one is.
        let rows: Vec<&Entry> = entries
            .iter()
            .filter(|entry| {
                let busy = entry.unread > 0 || !entry.talking.is_empty();
                open || busy || chat.open == Some(entry.id)
            })
            .collect();
        shown.extend(rows.iter().map(|entry| entry.id));
        parts.push((section, open, rows));
    }
    chat.shown = shown;
    let stop = tab_stop(chat, window);
    let open = chat.open;
    let decisions = decisions::entry(this, p, cx);
    let sections = parts.into_iter().map(|(section, unfolded, rows)| {
        let rows: Vec<AnyElement> = rows
            .into_iter()
            .map(|entry| {
                let on = Some(entry.id) == open;
                row(this, entry, (section, on), stop == Some(entry.id), p, cx)
            })
            .collect();
        let name = match section {
            Section::Own(Shelf::Favourites) => "Favourites".to_owned(),
            _ => listed.name(section),
        };
        let empty = rows.is_empty() && section.shelf().is_some() && unfolded;
        let hint = empty.then(|| groups::hint(&tokens::page(p.mode)));
        let head = section_head(section, &name, unfolded, may_start, p, cx);
        let part = div().pb(px(10.)).child(head).children(rows).children(hint);
        groups::takes(part, &section.key(), (section.shelf(), None), p, cx).into_any_element()
    });
    decisions
        .map(IntoElement::into_any_element)
        .into_iter()
        .chain(sections)
        .collect()
}

/// The rows' one Tab stop: the one with the keyboard, else the open channel's, else the first.
fn tab_stop(chat: &super::Chat, window: &Window) -> Option<ChannelId> {
    let focused = chat.shown.iter().find(|id| {
        let row = chat.places.get(&row_name(**id));
        row.is_some_and(|row| row.is_focused(window))
    });
    let open = || chat.shown.iter().find(|id| Some(**id) == chat.open);
    focused.or_else(open).or(chat.shown.first()).copied()
}

fn section_head(
    section: Section,
    name: &str,
    open: bool,
    may_start: bool,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let selector = SharedString::from(format!("chat-section-{}", section.key()));
    let (key, fold) = (selector.to_string(), format!("chat-fold-{}", section.key()));
    div()
        .h(px(30.))
        .pl(px(10.))
        .pr(px(6.))
        .flex()
        .items_center()
        .child(
            div()
                .id(selector)
                .debug_selector(move || key)
                .role(Role::Button)
                .aria_label(name.to_owned())
                .min_w_0()
                .aria_expanded(open)
                .tab_index(0)
                .h(px(24.))
                .ml(px(-5.))
                .px(px(4.))
                .rounded(px(6.))
                .border_1()
                .border_color(transparent_black())
                .flex()
                .items_center()
                .gap(px(5.))
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(page.mu)
                .clickable()
                .hover(move |button| button.text_color(page.tx2))
                .focus_visible(|button| button.border_color(tokens::FOCUS_RING))
                .on_click(cx.listener(move |this, _, _, cx| this.fold_section(section, cx)))
                .child(div().min_w_0().truncate().child(name.to_owned()))
                .child(motion::fold(SharedString::from(fold), open, 11., page.mu)),
        )
        .child(div().flex_1())
        .when_some(section.shelf(), |head, shelf| {
            let Shelf::Group(id) = shelf else {
                return head;
            };
            let more = tool(
                SharedString::from(format!("chat-group-{id}")),
                format!("Change the group {name}"),
                (Icon::More, 14.),
                p,
                move |this, window, cx| {
                    this.open_chat_menu(Kind::Group(id), None, window, cx);
                },
                cx,
            );
            head.child(more.size(px(24.)))
        })
        .when(
            may_start && !matches!(section, Section::More | Section::Own(_)),
            |head| {
                let (id, label) = match section {
                    Section::Directs => ("chat-new-direct", "New message"),
                    Section::Voice => ("chat-new-voice", "New voice channel"),
                    _ => ("chat-new-channel", "New channel"),
                };
                head.child(
                    tool(
                        id,
                        label,
                        (Icon::PlusThin, 14.),
                        p,
                        move |this, window, cx| {
                            if section == Section::Directs {
                                this.new_message(window, cx);
                            } else {
                                this.make_channel(section == Section::Voice, window, cx);
                            }
                        },
                        cx,
                    )
                    .size(px(24.)),
                )
            },
        )
}

/// What a row says after its name: words not sent yet, that it is muted, a call going on.
fn signs(entry: &Entry, open: bool, page: &PageColors) -> [Option<Div>; 3] {
    // The open one shows the text itself.
    let draft = (entry.draft && !open).then(|| {
        div()
            .debug_selector(|| "channel-draft".to_owned())
            .flex_none()
            .child(ui::icon(Icon::Edit, 12., page.mu))
    });
    let muted = entry.muted.then(|| {
        div()
            .flex_none()
            .text_size(px(11.5))
            .text_color(page.mu)
            .child("Muted")
    });
    let calls = (entry.other.is_some() && !entry.talking.is_empty()).then(|| {
        div()
            .debug_selector(|| "channel-calls".to_owned())
            .flex_none()
            .child(ui::icon(Icon::Phone, 13., page.ok_fg))
    });
    [draft, muted, calls]
}

fn row(
    this: &mut Workspace,
    entry: &Entry,
    (section, open): (Section, bool),
    stop: bool,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let Some(chat) = &mut this.chat else {
        return div().into_any_element();
    };
    let focus = chat.place(row_name(entry.id), cx).tab_stop(stop);
    let speaking = this.calls.speaking(entry.id);
    let people = entry.talking.iter();
    let talking: Vec<_> = people
        .map(|(user, who)| {
            let now = (speaking.contains_key(user), this.shows_in(*user, entry.id));
            let carried = this.carried(*user, entry.id, who);
            carry::carries(talker((*user, entry.id), who, now, p, cx), carried, cx)
        })
        .collect();
    let (id, voice) = (entry.id, entry.voice);
    let selector = format!("channel-{}", entry.name);
    let page = tokens::page(p.mode);
    let unread = entry.unread > 0;
    let behind = if open { page.on } else { page.pane };
    let tip = (entry.other.as_ref()).map(|(_, status)| SharedString::from(status.clone()));
    div()
        .when(voice, |part| {
            let part = part.border_1().border_color(transparent_black());
            carry::lands(part, id, &page, cx)
        })
        .child(
            div()
                .id(row_name(id))
                .debug_selector(move || selector)
                .role(Role::ListItem)
                .aria_label(entry.label())
                .aria_selected(open)
                .track_focus(&focus)
                .h(px(if entry.other.is_some() { 38. } else { 34. }))
                // 9 inside a 1 px frame: the design's 10, the frame turning into the ring.
                .pl(px(9.))
                .pr(px(7.))
                .rounded(px(9.))
                .border_1()
                .border_color(transparent_black())
                .flex()
                .items_center()
                .gap(px(9.))
                .clickable()
                .when(open, |row| row.bg(page.on))
                .when(!open, |row| row.hover(move |row| row.bg(page.hov)))
                .focus_visible(|row| row.border_color(tokens::FOCUS_RING))
                .when_some(tip, |row, tip| {
                    row.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                })
                .map(|row| with_menu(row, id, cx))
                .on_drag(
                    groups::Dragged {
                        id,
                        name: entry.name.clone(),
                    },
                    |dragged, _, _, cx| cx.new(|_| dragged.clone()),
                )
                .map(|row| match section.shelf() {
                    Some(shelf) => groups::over(row, (shelf, id), &page, cx),
                    None => row,
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    if voice {
                        this.go_to_voice(id, window, cx);
                    } else {
                        this.open_channel(id, window, cx);
                    }
                }))
                .child(match &entry.other {
                    Some((who, _)) => who.face_on(24., behind, p).into_any_element(),
                    None => ui::icon(kind_icon(entry.kind, entry.voice), 15., page.mu).into_any_element(),
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(13.5))
                        .font_weight(match (unread, open) {
                            (true, _) => FontWeight::SEMIBOLD,
                            (false, true) => FontWeight::MEDIUM,
                            (false, false) => FontWeight::NORMAL,
                        })
                        .text_color(if unread || open { page.tx } else { page.tx3 })
                        .child(entry.name.clone()),
                )
                .when(entry.kind == ChannelKind::Client, |row| {
                    row.child(client_pill("Client", &page).h(px(18.)).text_size(px(11.)))
                })
                .children(signs(entry, open, &page).into_iter().flatten())
                .children(places(entry, &page))
                .when(unread, |row| row.child(badge(entry, &page)))
                .when(voice, |row| row.child(only_chat(entry, p, cx))),
        )
        .children(about(entry, &page))
        .children(talking)
        .into_any_element()
}

/// A right click on the row offers what can be done with the channel, where it was pressed.
fn with_menu(row: Stateful<Div>, channel: ChannelId, cx: &Context<Workspace>) -> Stateful<Div> {
    let open = cx.listener(move |this, event: &MouseDownEvent, window, cx| {
        cx.stop_propagation();
        this.open_chat_menu(Kind::Row(channel), None, window, cx);
        this.chat_menu_at(event.position);
    });
    row.on_mouse_down(MouseButton::Right, open)
}

/// How full the call is, where that is limited or nobody fits in any more.
fn places(entry: &Entry, page: &PageColors) -> Option<Div> {
    let (text, ink) = match &entry.limit {
        _ if entry.full => ("Full".to_owned(), page.warn_fg),
        Some(limit) => (limit.clone(), page.mu),
        None => return None,
    };
    let text = div().flex_none().text_size(px(11.5)).child(text);
    Some(text.font_features(theme::tabular()).text_color(ink))
}

/// What the call is about, under the name of its channel.
fn about(entry: &Entry, page: &PageColors) -> Option<Div> {
    let line = div().pl(px(34.)).pr(px(8.)).pb(px(4.)).truncate();
    let line = line.text_size(px(12.)).text_color(page.mu);
    (!entry.about.is_empty()).then(|| line.child(entry.about.clone()))
}

/// Opens the messages of a voice channel and joins nothing.
fn only_chat(entry: &Entry, p: &Palette, cx: &mut Context<Workspace>) -> ui::Button {
    let id = entry.id;
    tool(
        format!("chat-only-{}", entry.name),
        format!("Open the chat of {}", entry.name),
        (Icon::Chat, 13.),
        p,
        move |this, window, cx| this.open_voice_chat(id, window, cx),
        cx,
    )
    .size(px(24.))
}

/// Someone in the call of the channel above.
fn talker(
    (user, channel): (UserId, ChannelId),
    who: &Who,
    (speaks, shows): (bool, Shows),
    p: &Palette,
    cx: &Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let states = [
        (speaks, ", speaking"),
        (shows.screen, ", shares their screen"),
        (shows.camera, ", camera on"),
    ];
    let states = states.iter().filter(|(on, _)| *on);
    let state: String = states.map(|(_, state)| *state).collect();
    div()
        .id(SharedString::from(format!("chat-talker-{user}")))
        .debug_selector(move || format!("chat-talker-{user}"))
        .role(Role::ListItem)
        .aria_label(format!("{} in the call{state}", who.name))
        .h(px(28.))
        .clickable()
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.open_talker_menu(user, channel, window, cx);
            }),
        )
        .on_click(cx.listener(move |this, _, window, cx| {
            this.open_talker_menu(user, channel, window, cx);
        }))
        // Under the channel's name.
        .pl(px(32.))
        .pr(px(8.))
        .flex()
        .items_center()
        .gap(px(7.))
        .child(ringed(who.face(20., p), speaks, &page))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(12.5))
                .text_color(if speaks { page.tx } else { page.tx3 })
                .child(who.name.clone()),
        )
        .when(shows.camera, |row| {
            row.child(ui::icon(Icon::Camera, 14., page.mu))
        })
        .when(shows.screen, |row| row.child(live()))
}

fn badge(entry: &Entry, page: &PageColors) -> Div {
    let (fill, ink) = if entry.to_me {
        (tokens::FOR_ME, gpui_kit::rgb(0x00FF_FFFF))
    } else {
        (page.b2, page.tx2)
    };
    div()
        .flex_none()
        .min_w(px(19.))
        .h(px(19.))
        .px(px(5.))
        .rounded(px(10.))
        .bg(fill)
        .text_color(ink)
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .font_features(theme::tabular())
        .flex()
        .items_center()
        .justify_center()
        .child(entry.count())
}

/// A message in a list: who wrote it where, when, and how it begins.
pub(super) struct Brief {
    id: MessageId,
    who: Who,
    title: String,
    when: String,
    text: String,
}

fn brief(this: &Workspace, model: &client::Model, message: &MessageRow) -> Option<Brief> {
    let slots = &this.chat.as_ref()?.slots;
    let who = who(model, slots, message.author);
    let (day, today) = (day_at(message.created_ms), today());
    Some(Brief {
        id: message.id,
        title: format!("{} {}", who.first(), place_name(model, message.channel)),
        who,
        when: if day == today {
            clock_at(message.created_ms)
        } else {
            date_text(day, today)
        },
        text: super::message::summary(model, message),
    })
}

/// Why a message is on the list, and so what its cross takes away.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kept {
    Found,
    Saved,
    Reminder,
}

/// A message in Saved or among what a search found; pressing it goes there.
fn brief_row(
    brief: &Brief,
    (query, kept): (&str, Kept),
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let id = brief.id;
    let part = if kept == Kept::Reminder {
        "reminder"
    } else {
        "brief"
    };
    let key = SharedString::from(format!("chat-{part}-{id}"));
    let page = tokens::page(p.mode);
    div()
        .child(
            div()
                .id(key.clone())
                .debug_selector(move || format!("chat-{part}"))
                .group(key.clone())
                .role(Role::ListItem)
                .aria_label(format!("{}, {}: {}", brief.title, brief.when, brief.text))
                .tab_index(0)
                .p(px(9.))
                .rounded(px(10.))
                .border_1()
                .border_color(transparent_black())
                .flex()
                .gap(px(11.))
                .clickable()
                .hover(move |row| row.bg(page.hov))
                .focus_visible(|row| row.border_color(tokens::FOCUS_RING))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.go_to_message(id, window, cx);
                }))
                .child(brief.who.face(32., p))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .flex()
                                .items_baseline()
                                .gap(px(8.))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(13.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(page.tx)
                                        .child(brief.title.clone()),
                                )
                                .child(
                                    div()
                                        .flex_none()
                                        .text_size(px(11.5))
                                        .text_color(page.mu)
                                        .child(brief.when.clone()),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(12.5))
                                .line_height(gpui_kit::relative(1.45))
                                .text_color(page.mu)
                                .line_clamp(2)
                                .text_ellipsis()
                                .child(hunt::line(&brief.text, query, page.tx)),
                        ),
                )
                .when(kept == Kept::Reminder, |row| {
                    let key = SharedString::from(format!("chat-unremind-{id}"));
                    let press =
                        move |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
                            this.remind(id, None, cx);
                        };
                    let cross = (Icon::Remove, 13.);
                    row.child(tool(key, "Remove the reminder", cross, p, press, cx).size(px(24.)))
                })
                .when(kept == Kept::Saved, |row| {
                    row.child(
                        tool(
                            SharedString::from(format!("chat-unsave-{id}")),
                            "Remove from saved",
                            (Icon::Remove, 13.),
                            p,
                            move |this, window, cx| {
                                this.act((super::Side::Log, id), Act::Save, window, cx);
                            },
                            cx,
                        )
                        .size(px(24.)),
                    )
                }),
        )
        .into_any_element()
}

fn saved(
    this: &mut Workspace,
    query: &str,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Vec<AnyElement> {
    let (later, reminders, briefs, waiting) = {
        let model = this.engine.model();
        let words = |row: &&ScheduledMessageRow| row.text.to_lowercase().contains(query);
        let later = model.scheduled_messages().into_iter().filter(words);
        let later: Vec<_> = later.cloned().collect();
        let reminders = model.reminders().into_iter().filter_map(|reminder| {
            let brief = brief(this, &model, model.message(reminder.message)?)?;
            Some(Brief {
                when: at_text(reminder.at_ms),
                ..brief
            })
        });
        let reminders = reminders.filter(|brief| holds(brief, query));
        let reminders: Vec<_> = reminders.collect();
        let all = model.saved_messages();
        let waiting = all
            .iter()
            .any(|saved| model.message(saved.message).is_none());
        let briefs: Vec<Brief> = all
            .into_iter()
            .filter_map(|saved| brief(this, &model, model.message(saved.message)?))
            .filter(|brief| holds(brief, query))
            .collect();
        (later, reminders, briefs, waiting)
    };
    if let Some(chat) = &mut this.chat {
        chat.shown.clear();
    }
    let page = tokens::page(p.mode);
    if later.is_empty() && reminders.is_empty() && briefs.is_empty() {
        let (title, line) = if !query.is_empty() {
            ("Nothing found", "No saved message says that.")
        } else if waiting {
            ("Loading…", "Your saved messages are on their way.")
        } else {
            ("Nothing saved yet", "Save a message to find it here later.")
        };
        return vec![kit::nothing(title, line, &page).into_any_element()];
    }
    let alone = later.is_empty() && reminders.is_empty();
    let mut parts = Vec::new();
    if !later.is_empty() {
        parts.push(part_title("To be sent", &page).into_any_element());
    }
    for row in &later {
        parts.push(scheduled_row(this, row, p, cx));
    }
    if !reminders.is_empty() {
        parts.push(part_title("Reminders", &page).into_any_element());
    }
    for brief in &reminders {
        parts.push(brief_row(brief, (query, Kept::Reminder), p, cx));
    }
    if !alone && !briefs.is_empty() {
        parts.push(part_title("Saved", &page).into_any_element());
    }
    for brief in &briefs {
        parts.push(brief_row(brief, (query, Kept::Saved), p, cx));
    }
    parts
}

fn holds(brief: &Brief, query: &str) -> bool {
    query.is_empty()
        || [&brief.title, &brief.text]
            .iter()
            .any(|field| field.to_lowercase().contains(query))
}

/// What a list of found messages is made from: the model, the words, the filters, and how far
/// the server's answer goes.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Sought {
    version: u64,
    query: String,
    narrow: hunt::Narrow,
    look: hunt::Look,
    count: usize,
}

/// What the server found, or, until it answers, the messages here that hold `query`; the newest
/// first.
fn messages_with(this: &Workspace, listed: &Listed, query: &str) -> Vec<Brief> {
    let model = this.engine.model();
    let Some(hunt) = this.chat.as_ref().map(|chat| &chat.hunt) else {
        return Vec::new();
    };
    if hunt.look == hunt::Look::Here || !hunt.found.is_empty() {
        let found = hunt.found.iter();
        // One that is here too may have changed since.
        let found = found.map(|row| model.message(row.id).unwrap_or(row));
        let there = found.filter(|row| !row.deleted);
        return there.filter_map(|row| brief(this, &model, row)).collect();
    }
    let all = listed.sections().flat_map(|section| listed.of(section));
    let mut hits: Vec<_> = all
        .flat_map(|entry| model.messages(entry.id))
        .filter(|message| {
            !message.deleted
                && hunt.narrow.lets(message)
                && message.text.to_lowercase().contains(query)
        })
        .map(|message| (std::cmp::Reverse(message.created_ms), message.id))
        .collect();
    hits.sort_unstable();
    hits.truncate(FOUND);
    let hits = hits.into_iter();
    hits.filter_map(|(_, id)| brief(this, &model, model.message(id)?))
        .collect()
}

/// Channels, people and messages that hold `query`, the newest message first.
fn found(
    this: &mut Workspace,
    query: &str,
    p: &Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Vec<AnyElement> {
    let page = tokens::page(p.mode);
    let listed = this.chat.as_ref().and_then(|chat| chat.listed.as_ref());
    let Some((version, listed)) = listed.map(|(at, listed)| (*at, Rc::clone(listed))) else {
        return Vec::new();
    };
    let Some(chat) = &this.chat else {
        return Vec::new();
    };
    let sought = Sought {
        version,
        query: query.to_owned(),
        narrow: chat.hunt.narrow,
        look: chat.hunt.look,
        count: chat.hunt.found.len(),
    };
    let (more, line) = (chat.hunt.more, chat.hunt.note());
    // A filter is about messages: channels are not looked for then.
    let places: Vec<&Entry> = listed
        .sections()
        .filter(|_| !sought.narrow.any())
        .flat_map(|section| listed.of(section))
        .filter(|entry| entry.name.to_lowercase().contains(query))
        .collect();
    let known = chat.found.as_ref().filter(|(of, _)| *of == sought);
    let known = known.map(|(_, briefs)| Rc::clone(briefs));
    let briefs = known.unwrap_or_else(|| {
        let briefs = Rc::new(messages_with(this, &listed, query));
        if let Some(chat) = &mut this.chat {
            chat.found = Some((sought.clone(), Rc::clone(&briefs)));
        }
        briefs
    });
    let (open, stop) = {
        let Some(chat) = &mut this.chat else {
            return Vec::new();
        };
        chat.shown = places.iter().map(|entry| entry.id).collect();
        (chat.open, tab_stop(chat, window))
    };
    let title = |name: &'static str| {
        div()
            .id(name)
            .role(Role::Heading)
            .aria_label(name)
            .h(px(30.))
            .px(px(10.))
            .flex()
            .items_center()
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(page.mu)
            .child(name)
            .into_any_element()
    };
    let none = places.is_empty() && briefs.is_empty();
    let mut parts = Vec::new();
    if !places.is_empty() {
        parts.push(title("Channels and people"));
        for entry in places {
            parts.push(row(
                this,
                entry,
                (Section::More, open == Some(entry.id)),
                stop == Some(entry.id),
                p,
                cx,
            ));
        }
    }
    if !briefs.is_empty() {
        parts.push(title("Messages"));
        parts.extend(
            briefs
                .iter()
                .map(|brief| brief_row(brief, (query, Kept::Found), p, cx)),
        );
    }
    if more && sought.look != hunt::Look::Out {
        parts.push(further(&page, cx));
    }
    if none && sought.look != hunt::Look::Out {
        let line = line.unwrap_or("Try other words, or take a filter out.");
        parts.push(kit::nothing("Nothing found", line, &page).into_any_element());
    } else if let Some(line) = line {
        parts.push(note(line, &page).into_any_element());
    }
    parts
}

/// Older messages with the same words.
fn further(page: &PageColors, cx: &mut Context<Workspace>) -> AnyElement {
    let press = |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
        this.look_further(cx);
    };
    let button = kit::button("chat-search-more", "Show older messages", page, press, cx);
    let button = button.mx(px(9.)).my(px(6.)).child("Show older");
    button.into_any_element()
}

fn note(line: &'static str, page: &PageColors) -> Stateful<Div> {
    div()
        .id("chat-search-note")
        .role(Role::Label)
        .aria_label(line)
        .px(px(10.))
        .pt(px(12.))
        .text_size(px(12.))
        .line_height(gpui_kit::relative(1.45))
        .text_color(page.mu)
        .child(line)
}

impl Workspace {
    /// The pencil: New message or New channel.
    pub(super) fn open_new_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_chat_menu(Kind::New, None, window, cx);
    }
}
