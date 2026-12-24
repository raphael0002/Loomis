//! The people offered after `@` in a comment, a message or a reply, at the text cursor. The field
//! keeps the focus: Up and Down choose, Enter and Tab write the handle, Esc closes the list.
use std::ops::Range;

use domain::{IssueId, mention_at, mention_handle};
use gpui_kit::{
    AnyElement, Bounds, Entity, EntityId, Focusable, KeyContext, MouseButton, Pixels, SharedString,
    Stateful, StatefulInteractiveElement as _, Window, actions, anchored,
    component::input::{InputState, TextareaState},
    deferred, div, point,
    prelude::*,
};

use super::{CONTEXT, Workspace, menu};
use crate::{scale::px, theme, ui::tokens};

actions!(mention, [Up, Down, Choose, Close]);

/// Added to the workspace's key context while the list is open.
pub(super) const OPEN: &str = "Mention";
/// Typing narrows the list, so it stays short.
const LISTED: usize = 6;
const WIDTH: f32 = 280.;
/// A full list: six 34 px rows in a 5 px margin and a border. A shorter one opens on the same side, so
/// it stays put while typing narrows it.
const TALLEST: f32 = 216.;

/// The `@` being completed.
pub(super) struct Mention {
    field: EntityId,
    /// Where the `@` stands in the field's text.
    at: usize,
    chosen: usize,
    /// Esc was pressed on this `@`.
    closed: bool,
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

    /// The handle at the cursor; `None` while text is selected.
    fn writing(&self, cx: &gpui_kit::App) -> Option<(Range<usize>, String)> {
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
        mention_at(&text, cursor)
    }

    /// Where the text at `at` was last drawn.
    fn spot(&self, at: usize, cx: &gpui_kit::App) -> Option<Bounds<Pixels>> {
        match self {
            Self::Line(state) => state.read(cx).range_to_bounds(&(at..at)),
            Self::Area(state) => state.read(cx).range_to_bounds(&(at..at)),
        }
    }

    /// Writes `handle` over `range`, and one space after it unless a mark follows.
    fn write(
        &self,
        range: Range<usize>,
        handle: &str,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        let written = |after: &str| {
            let marked = after.starts_with(|c: char| c.is_ascii_punctuation());
            let text = format!("@{handle}{}", if marked { "" } else { " " });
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

/// Everyone a handle mentions: two people can share one, and it then notifies both.
struct Offer {
    names: String,
    handle: String,
}

/// The list as it is now.
struct Open {
    field: Field,
    range: Range<usize>,
    offers: Vec<Offer>,
    /// The chosen row; the list may have shortened since it was chosen.
    chosen: usize,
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
        let person = format!("{}, @{}, {at} of {count}", offer.names, offer.handle);
        Some(Said(open.field.id(), person))
    }

    /// The text of `field` changed: a new `@` opens the list, and leaving it closes it.
    pub(super) fn mention_typed(&mut self, field: EntityId, cx: &mut Context<Self>) {
        let written = self
            .mention_field(field)
            .and_then(|(field, _)| field.writing(cx));
        let before = self.mention.take();
        let was_open = before.is_some();
        self.mention = written.map(|(range, _)| {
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

    /// The field with this id and the task its text is for.
    fn mention_field(&self, id: EntityId) -> Option<(Field, IssueId)> {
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
    }

    fn open_mention(&self, window: &Window, cx: &gpui_kit::App) -> Option<Open> {
        let mention = self.mention.as_ref().filter(|mention| !mention.closed)?;
        let (field, issue) = self.mention_field(mention.field)?;
        let (range, written) = field.writing(cx)?;
        if range.start != mention.at || !field.focused(window, cx) {
            return None;
        }
        let offers = self.offers(issue, &written);
        // A handle written out in full leaves nothing to choose, and Enter sends.
        if offers.is_empty() || matches!(&offers[..], [only] if only.handle == written) {
            return None;
        }
        Some(Open {
            field,
            range,
            chosen: mention.chosen.min(offers.len() - 1),
            offers,
        })
    }

    /// Whom `written` may mean on `issue`, by name; not this user, whom a comment never notifies.
    fn offers(&self, issue: IssueId, written: &str) -> Vec<Offer> {
        let model = self.engine.model();
        let Some(project) = model
            .issue(issue)
            .and_then(|issue| model.project(issue.project))
        else {
            return Vec::new();
        };
        let mut people: Vec<_> = model
            .readers(project)
            .filter(|member| member.user != model.me())
            .filter_map(|member| Some((member.name.as_str(), mention_handle(&member.email)?)))
            .filter(|(name, handle)| {
                handle.starts_with(written)
                    || name
                        .split_whitespace()
                        .any(|word| word.to_lowercase().starts_with(written))
            })
            .collect();
        people.sort();
        let mut offers: Vec<Offer> = Vec::new();
        for (name, handle) in people {
            if let Some(offer) = offers.iter_mut().find(|offer| offer.handle == handle) {
                offer.names.push_str(" and ");
                offer.names.push_str(name);
            } else {
                offers.push(Offer {
                    names: name.to_owned(),
                    handle,
                });
            }
        }
        // A handle written out in full comes first: Enter must not swap it for someone else.
        offers.sort_by_key(|offer| offer.handle != written);
        offers.truncate(LISTED);
        offers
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
            open.field.write(open.range, &offer.handle, window, cx);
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
        let page = tokens::page(theme::palette(cx).mode);
        let gap = px(6.);
        let above = spot.bottom() + gap + px(TALLEST) > window.viewport_size().height;
        let (anchor, at) = if above {
            (gpui_kit::Anchor::BottomLeft, spot.top() - gap)
        } else {
            (gpui_kit::Anchor::TopLeft, spot.bottom() + gap)
        };
        let list = menu::surface(
            "mention-menu",
            "Mention someone",
            WIDTH,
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
                .child(div().flex_1().min_w_0().truncate().child(offer.names))
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(page.mu)
                        .child(format!("@{}", offer.handle)),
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
