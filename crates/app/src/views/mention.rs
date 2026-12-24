//! The people offered after `@` in a comment, a message or a reply, and in the chat the tasks after
//! `#`, at the text cursor. The field keeps the focus: Up and Down choose, Enter and Tab write the choice, Esc closes the list.
use std::ops::Range;

use domain::{ChannelId, IssueId, UserId, mention_at, mention_handle};
use gpui_kit::{
    AnyElement, Bounds, Entity, EntityId, Focusable, KeyContext, MouseButton, Pixels, SharedString,
    Stateful, StatefulInteractiveElement as _, Window, actions, anchored,
    component::input::{InputState, TextareaState},
    deferred, div, point,
    prelude::*,
};

use super::{
    CONTEXT, Workspace, conversation, menu, planning::issue_key, project_header::avatar_slots,
};
use crate::{scale::px, theme, ui::tokens};

actions!(mention, [Up, Down, Choose, Close]);

/// Added to the workspace's key context while the list is open.
pub(super) const OPEN: &str = "Mention";
/// Typing narrows the list, so it stays short.
const LISTED: usize = 6;
const WIDTH: f32 = 280.;
/// In the chat, where a face or a task's key and a job stand beside the name.
const CHAT_WIDTH: f32 = 320.;
/// A full list: six 34 px rows in a 5 px margin and a border. A shorter one opens on the same side, so
/// it stays put while typing narrows it.
const TALLEST: f32 = 216.;

/// The `@` or `#` being completed.
pub(super) struct Mention {
    field: EntityId,
    /// Where the sign stands in the field's text.
    at: usize,
    chosen: usize,
    /// Esc was pressed on this `@`.
    closed: bool,
}

/// Whom and what a field's text can mention.
#[derive(Clone, Copy)]
enum Place {
    Task(IssueId),
    Chat(ChannelId),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Sign {
    Person,
    Task,
}

/// The task being named at `cursor`: where its `#` and what follows stand, and that text.
fn task_at(text: &str, cursor: usize) -> Option<(Range<usize>, String)> {
    let before = text.get(..cursor)?;
    let at = before.rfind('#')?;
    let written = &before[at + 1..];
    let starts = before[..at]
        .chars()
        .next_back()
        .is_none_or(char::is_whitespace);
    let whole = !written.contains(char::is_whitespace);
    (starts && whole).then(|| (at..cursor, written.to_lowercase()))
}

/// A field one can mention people in.
enum Field {
    Line(Entity<InputState>),
    Area(Entity<TextareaState>),
}

impl Field {
    fn id(&self) -> EntityId {
        match self {
            Self::Line(state) => state.entity_id(),
            Self::Area(state) => state.entity_id(),
        }
    }

    fn focused(&self, window: &Window, cx: &gpui_kit::App) -> bool {
        match self {
            Self::Line(state) => state.focus_handle(cx),
            Self::Area(state) => state.focus_handle(cx),
        }
        .is_focused(window)
    }

    /// The handle or, with `tasks`, the task at the cursor; `None` while text is selected.
    fn writing(&self, tasks: bool, cx: &gpui_kit::App) -> Option<(Range<usize>, String, Sign)> {
        let (text, cursor, selected) = match self {
            Self::Line(state) => {
                let state = state.read(cx);
                (state.value(), state.cursor(), state.selected_range())
            }
            Self::Area(state) => {
                let state = state.read(cx);
                (state.value(), state.cursor(), state.selected_range())
            }
        };
        if !selected.is_empty() {
            return None;
        }
        let person = mention_at(&text, cursor).map(|(at, text)| (at, text, Sign::Person));
        person.or_else(|| {
            let task = task_at(&text, cursor).filter(|_| tasks);
            task.map(|(at, text)| (at, text, Sign::Task))
        })
    }

    /// Where the text at `at` was last drawn.
    fn spot(&self, at: usize, cx: &gpui_kit::App) -> Option<Bounds<Pixels>> {
        match self {
            Self::Line(state) => state.read(cx).range_to_bounds(&(at..at)),
            Self::Area(state) => state.read(cx).range_to_bounds(&(at..at)),
        }
    }

    /// Writes `offer` over `range`, and one space after it unless a mark follows.
    fn write(
        &self,
        range: Range<usize>,
        offer: &str,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        let written = |after: &str| {
            let marked = after.starts_with(|c: char| c.is_ascii_punctuation());
            let text = format!("{offer}{}", if marked { "" } else { " " });
            let end = range.end + usize::from(after.starts_with(' '));
            (range.start..end, text)
        };
        match self {
            Self::Line(state) => state.update(cx, |state, cx| {
                let (range, text) = written(&state.value()[range.end..]);
                state.set_selected_range(range, cx);
                state.replace(text, window, cx);
            }),
            Self::Area(state) => state.update(cx, |state, cx| {
                let (range, text) = written(&state.value()[range.end..]);
                state.set_selected_range(range, cx);
                state.replace(text, window, cx);
            }),
        }
    }
}

/// Everyone a handle mentions, as two people can share one and it then notifies both; or a task.
struct Offer {
    names: String,
    /// What is written: "@asha", or "WEB-102".
    text: String,
    /// What stands before the name in the chat.
    face: Option<(UserId, Option<usize>)>,
    hint: String,
}

/// The list as it is now.
struct Open {
    field: Field,
    range: Range<usize>,
    offers: Vec<Offer>,
    sign: Sign,
    /// The chosen row; the list may have shortened since it was chosen.
    chosen: usize,
}

impl Offer {
    /// Whether `written` is all of it already.
    fn is(&self, written: &str) -> bool {
        let text = self.text.strip_prefix('@').unwrap_or(&self.text);
        text.eq_ignore_ascii_case(written)
    }
}

/// The chosen person in words, and the field they are offered in.
pub(super) struct Said(EntityId, String);

/// What a screen reader calls `field`: its `name`, then the chosen person while the list is open.
/// The field keeps the focus, and only the focused control is read out.
pub(super) fn label(
    name: impl Into<SharedString>,
    field: EntityId,
    said: Option<&Said>,
) -> SharedString {
    let name = name.into();
    match said {
        Some(Said(open, person)) if *open == field => format!("{name}, {person}").into(),
        _ => name,
    }
}

impl Workspace {
    pub(super) fn mention_said(&self, window: &Window, cx: &gpui_kit::App) -> Option<Said> {
        let open = self.open_mention(window, cx)?;
        let offer = open.offers.get(open.chosen)?;
        let (at, count) = (open.chosen + 1, open.offers.len());
        let person = format!("{}, {}, {at} of {count}", offer.names, offer.text);
        Some(Said(open.field.id(), person))
    }

    /// The text of `field` changed: a new `@` or `#` opens the list, and leaving it closes it.
    pub(super) fn mention_typed(&mut self, field: EntityId, cx: &mut Context<Self>) {
        let written = self
            .mention_field(field)
            .and_then(|(field, place)| field.writing(matches!(place, Place::Chat(_)), cx));
        let before = self.mention.take();
        let was_open = before.is_some();
        self.mention = written.map(|(range, ..)| {
            let same = before.filter(|before| (before.field, before.at) == (field, range.start));
            Mention {
                field,
                at: range.start,
                chosen: 0,
                closed: same.is_some_and(|same| same.closed),
            }
        });
        if was_open || self.mention.is_some() {
            cx.notify();
        }
    }

    /// The field with this id and what its text is for.
    fn mention_field(&self, id: EntityId) -> Option<(Field, Place)> {
        if let Some((field, channel)) = self.chat_field(id) {
            return Some((Field::Area(field), Place::Chat(channel)));
        }
        let thread = self
            .panel
            .as_ref()
            .map(|panel| (Field::Area(panel.thread.composer()), panel.issue));
        let inbox = self
            .inbox
            .as_ref()
            .and_then(|inbox| Some((Field::Line(inbox.composer()), self.chosen_issue()?)));
        let reply = self
            .home_reply()
            .map(|(field, issue)| (Field::Line(field), issue));
        [thread, inbox, reply]
            .into_iter()
            .flatten()
            .find(|(field, _)| field.id() == id)
            .map(|(field, issue)| (field, Place::Task(issue)))
    }

    fn open_mention(&self, window: &Window, cx: &gpui_kit::App) -> Option<Open> {
        let mention = self.mention.as_ref().filter(|mention| !mention.closed)?;
        let (field, place) = self.mention_field(mention.field)?;
        let tasks = matches!(place, Place::Chat(_));
        let (range, written, sign) = field.writing(tasks, cx)?;
        if range.start != mention.at || !field.focused(window, cx) {
            return None;
        }
        let offers = match sign {
            Sign::Person => self.offers(place, &written),
            Sign::Task => self.tasks_offered(&written),
        };
        // A handle written out in full leaves nothing to choose, and Enter sends.
        if offers.is_empty() || matches!(&offers[..], [only] if only.is(&written)) {
            return None;
        }
        Some(Open {
            field,
            range,
            sign,
            chosen: mention.chosen.min(offers.len() - 1),
            offers,
        })
    }

    /// Whom `written` may mean in `place`, by name; not this user, whom a comment never notifies.
    fn offers(&self, place: Place, written: &str) -> Vec<Offer> {
        let model = self.engine.model();
        let readers: Vec<&protocol::MemberRow> = match place {
            Place::Task(issue) => {
                let project = model.issue(issue).and_then(|i| model.project(i.project));
                project.map_or_else(Vec::new, |project| model.readers(project).collect())
            }
            Place::Chat(channel) => {
                let readers = model.channel_readers(channel).into_iter();
                readers.filter_map(|user| model.member(user)).collect()
            }
        };
        let slots = avatar_slots(&model);
        let chat = matches!(place, Place::Chat(_));
        let mut people: Vec<_> = readers
            .into_iter()
            .filter(|member| member.user != model.me())
            .filter_map(|member| {
                Some((member.name.as_str(), mention_handle(&member.email)?, member))
            })
            .filter(|(name, handle, _)| {
                handle.starts_with(written)
                    || name
                        .split_whitespace()
                        .any(|word| word.to_lowercase().starts_with(written))
            })
            .collect();
        people.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
        let mut offers: Vec<Offer> = Vec::new();
        for (name, handle, member) in people {
            let text = format!("@{handle}");
            if let Some(offer) = offers.iter_mut().find(|offer| offer.text == text) {
                offer.names.push_str(" and ");
                offer.names.push_str(name);
            } else {
                let job = chat && !member.title.is_empty();
                offers.push(Offer {
                    names: name.to_owned(),
                    hint: if job {
                        member.title.clone()
                    } else {
                        text.clone()
                    },
                    text,
                    face: chat.then(|| (member.user, slots.get(&member.user).copied())),
                });
            }
        }
        // A handle written out in full comes first: Enter must not swap it for someone else.
        offers.sort_by_key(|offer| !offer.is(written));
        offers.truncate(LISTED);
        offers
    }

    /// The tasks `written` may name, by key or title, the newest first.
    fn tasks_offered(&self, written: &str) -> Vec<Offer> {
        let model = self.engine.model();
        let mut found: Vec<_> = model
            .issues()
            .filter(|issue| !issue.archived && issue.number > 0)
            .filter_map(|issue| {
                let key = issue_key(&model, issue);
                let title = issue.title.to_lowercase();
                let starts = key.to_lowercase().starts_with(written);
                let named = starts || title.contains(written);
                named.then_some((!starts, std::cmp::Reverse(issue.id), key, issue))
            })
            .collect();
        found.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
        let offers = found.into_iter().take(LISTED);
        let offers = offers.map(|(_, _, key, issue)| Offer {
            names: issue.title.clone(),
            hint: String::new(),
            text: key,
            face: None,
        });
        offers.collect()
    }

    fn step_mention(&mut self, forward: bool, window: &Window, cx: &mut Context<Self>) {
        if let Some(open) = self.open_mention(window, cx)
            && let Some(mention) = &mut self.mention
        {
            let count = open.offers.len();
            let by = if forward { 1 } else { count - 1 };
            mention.chosen = (open.chosen + by) % count;
            cx.notify();
        }
    }

    /// Writes the handle of the row at `at`, or of the chosen one.
    fn write_mention(&mut self, at: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.open_mention(window, cx) else {
            return;
        };
        // Closed rather than forgotten: with no space after it the handle may match others still.
        if let Some(mention) = &mut self.mention {
            mention.closed = true;
        }
        if let Some(offer) = open.offers.get(at.unwrap_or(open.chosen)) {
            open.field.write(open.range, &offer.text, window, cx);
        }
        cx.notify();
    }

    fn close_mention(&mut self, cx: &mut Context<Self>) {
        if let Some(mention) = &mut self.mention {
            mention.closed = true;
        }
        cx.notify();
    }

    /// The open list, by its `@`: under the line, or over it when there is no room.
    pub(super) fn mention_layer(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let open = self.open_mention(window, cx)?;
        let mention = self.mention.as_ref()?;
        let (at, chosen) = (mention.at, open.chosen);
        let spot = open.field.spot(at, cx);
        // That is where the field was last drawn; if this frame moves it, the list follows.
        cx.on_next_frame(window, move |this, window, cx| {
            let now = this
                .open_mention(window, cx)
                .and_then(|open| open.field.spot(at, cx));
            if now != spot {
                cx.notify();
            }
        });
        let spot = spot?;
        let p = theme::palette(cx);
        let page = tokens::page(p.mode);
        let gap = px(6.);
        let above = spot.bottom() + gap + px(TALLEST) > window.viewport_size().height;
        let (anchor, at) = if above {
            (gpui_kit::Anchor::BottomLeft, spot.top() - gap)
        } else {
            (gpui_kit::Anchor::TopLeft, spot.bottom() + gap)
        };
        let (name, width) = match open.sign {
            Sign::Task => ("Link a task", CHAT_WIDTH),
            Sign::Person if open.offers.iter().any(|offer| offer.face.is_some()) => {
                ("Mention someone", CHAT_WIDTH)
            }
            Sign::Person => ("Mention someone", WIDTH),
        };
        let task = open.sign == Sign::Task;
        let list = menu::surface(
            "mention-menu",
            name,
            width,
            &page,
            |this, forward, window, cx| this.step_mention(forward, window, cx),
            cx,
        )
        .debug_selector(|| "mention-menu".to_owned())
        .on_mouse_down_out(cx.listener(|this, _, _, cx| this.close_mention(cx)))
        // The field keeps the focus.
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .children(open.offers.into_iter().enumerate().map(|(at, offer)| {
            let selector = format!("mention-{at}");
            let id = SharedString::from(selector.clone());
            menu::row(id, move || selector, offer.names.clone(), None, &page)
                .aria_selected(at == chosen)
                .when(at == chosen, |row| {
                    row.bg(page.hov).border_color(tokens::FOCUS_RING)
                })
                .when_some(offer.face, |row, (_, slot)| {
                    row.child(conversation::initials(&offer.names, slot, 24., 9., &p))
                })
                .when(task, |row| {
                    row.child(
                        div()
                            .w(px(64.))
                            .flex_none()
                            .truncate()
                            .font_family(theme::MONO)
                            .text_size(px(12.))
                            .text_color(page.mu)
                            .child(offer.text.clone()),
                    )
                })
                .child(div().flex_1().min_w_0().truncate().child(offer.names))
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(page.mu)
                        .child(offer.hint),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.write_mention(Some(at), window, cx);
                }))
        }));
        let list = anchored()
            .anchor(anchor)
            .position(point(spot.left(), at))
            .snap_to_window_with_margin(px(8.))
            .child(list);
        Some(deferred(list).with_priority(1).into_any_element())
    }
}

/// The workspace's key context, which gives the list its keys while it is open.
pub(super) fn key_context(open: bool) -> KeyContext {
    let mut context = KeyContext::default();
    context.add(CONTEXT);
    if open {
        context.add(OPEN);
    }
    context
}

pub(super) fn actions(
    root: Stateful<gpui_kit::Div>,
    cx: &mut Context<Workspace>,
) -> Stateful<gpui_kit::Div> {
    root.on_action(cx.listener(|this, _: &Up, window, cx| this.step_mention(false, window, cx)))
        .on_action(cx.listener(|this, _: &Down, window, cx| this.step_mention(true, window, cx)))
        .on_action(cx.listener(|this, _: &Choose, window, cx| {
            this.write_mention(None, window, cx);
        }))
        .on_action(cx.listener(|this, _: &Close, _, cx| this.close_mention(cx)))
}
