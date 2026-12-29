//! The emoji picker: search on top, the groups at the side, the skin tones below. It is an entity
//! of its own, so that moving through it redraws nothing else. Whoever opens it places it, keeps
//! what was picked and closes it.
use crate::ui::Clickable as _;
use std::{ops::Range, sync::OnceLock};

use client::emoji::{self, Emoji, Tone};
use domain::PictureId;
use gpui_kit::{
    App, BoxShadow, Div, ElementId, Entity, EventEmitter, FocusHandle, MouseButton, Role,
    ScrollStrategy, SharedString, Stateful, Subscription, Toggled, UniformListScrollHandle, Window,
    component::input::{
        Escape, IndentInline, Input, InputEvent, InputState, MoveDown, MoveLeft, MoveRight, MoveUp,
        OutdentInline,
    },
    div,
    prelude::*,
    transparent_black, uniform_list,
};
use protocol::WorkspaceEmoji;

use super::people::kit;
use crate::{
    icons::Icon,
    scale::px,
    theme,
    ui::{
        self, pictures,
        tokens::{self, PageColors},
    },
};

/// How wide it is, for whoever places it.
pub(super) const WIDTH: f32 = 368.;
const COLUMNS: usize = 9;
const CELL: f32 = 34.;
/// As many rows as show at once.
const ROWS: f32 = 9.;
const RESULTS: usize = 180;
const OFTEN: &str = "Often used";
const OWN: &str = "This workspace";

const TONES: [&str; 6] = [
    "No skin tone",
    "Light skin tone",
    "Medium light skin tone",
    "Medium skin tone",
    "Medium dark skin tone",
    "Dark skin tone",
];

/// An emoji was picked. With `more` the picker stays open for the next one.
pub(super) struct Picked {
    pub(super) glyph: String,
    pub(super) more: bool,
}

/// Esc, or a press beside it.
pub(super) struct Closed;

/// Another skin tone, to be kept for next time.
pub(super) struct ToneSet(pub(super) Tone);

/// `glyph` as it is drawn, `size` px high: one of the workspace's own is a picture.
pub(super) fn face(glyph: SharedString, picture: Option<PictureId>, size: f32) -> Div {
    let face = div().flex_none();
    match picture {
        Some(id) => (face.relative().size(px(size * 1.2))).children(pictures::picture(
            Some(id),
            size * 1.2,
            0.,
        )),
        None => face.text_size(px(size)).child(glyph),
    }
}

#[derive(Clone)]
struct Shown {
    glyph: SharedString,
    name: SharedString,
    code: SharedString,
    picture: Option<PictureId>,
}

impl Shown {
    fn new(of: &Emoji, tone: Tone) -> Self {
        Self {
            glyph: emoji::toned(of.glyph, tone).to_owned().into(),
            name: of.name.into(),
            code: of.code.into(),
            picture: None,
        }
    }

    fn own(of: &WorkspaceEmoji) -> Self {
        Self {
            glyph: format!(":{}:", of.name).into(),
            name: of.name.replace('_', " ").into(),
            code: of.name.clone().into(),
            picture: Some(of.picture),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    Title(&'static str),
    Cells { first: usize, count: usize },
}

/// The sections, by name and number of emoji, as rows under their titles.
fn rows(sections: &[(&'static str, usize)]) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut first = 0;
    for &(name, count) in sections.iter().filter(|(_, count)| *count > 0) {
        rows.push(Row::Title(name));
        let end = first + count;
        while first < end {
            let count = COLUMNS.min(end - first);
            rows.push(Row::Cells { first, count });
            first += count;
        }
    }
    rows
}

/// The row that emoji `at` is in.
fn row_of(rows: &[Row], at: usize) -> Option<usize> {
    rows.iter().position(
        |row| matches!(row, Row::Cells { first, count } if (*first..first + count).contains(&at)),
    )
}

/// The emoji above or below `at`, in the same column where the row is long enough.
fn beside(rows: &[Row], at: usize, down: bool) -> usize {
    let cells = |row: &Row| match row {
        Row::Cells { first, count } => Some((*first, *count)),
        Row::Title(_) => None,
    };
    let Some(row) = row_of(rows, at) else {
        return at;
    };
    let next = if down {
        rows[row + 1..].iter().find_map(cells)
    } else {
        rows[..row].iter().rev().find_map(cells)
    };
    let column = cells(&rows[row]).map_or(0, |(first, _)| at - first);
    next.map_or(at, |(first, count)| first + column.min(count - 1))
}

/// The newer emoji this computer has no picture for. Asked once, as the answer takes a moment and
/// stays the same.
pub(super) fn undrawn(window: &Window) -> &'static [&'static str] {
    static UNDRAWN: OnceLock<Vec<&'static str>> = OnceLock::new();
    UNDRAWN.get_or_init(|| {
        let size = px(16.);
        let drawn = |glyph: &'static str| {
            let run = window.text_style().to_run(glyph.len());
            let line = window
                .text_system()
                .shape_line(glyph.into(), size, &[run], None);
            let mut glyphs = line.runs.iter().flat_map(|run| run.glyphs.iter());
            // One made of others falls apart into them where it is not known.
            glyphs.all(|glyph| glyph.id.0 != 0) && line.width < size * 2.
        };
        let all = emoji::groups().iter().flat_map(|group| &group.emoji);
        all.map(|emoji| emoji.glyph)
            .filter(|glyph| emoji::is_recent(glyph) && !drawn(glyph))
            .collect()
    })
}

pub(super) struct EmojiPicker {
    /// The workspace's own, where they can be used.
    own: Vec<WorkspaceEmoji>,
    /// Without a tone, as the tone can change here.
    often: Vec<Emoji>,
    tone: Tone,
    query: Entity<InputState>,
    /// What the emoji that show were searched by.
    searched: String,
    shown: Vec<Shown>,
    rows: Vec<Row>,
    /// Position in `shown`.
    active: usize,
    scroll: UniformListScrollHandle,
    undrawn: &'static [&'static str],
    all: FocusHandle,
    _events: Subscription,
}

impl EventEmitter<Picked> for EmojiPicker {}
impl EventEmitter<Closed> for EmojiPicker {}
impl EventEmitter<ToneSet> for EmojiPicker {}

impl EmojiPicker {
    /// Opens with the keyboard in the search; `often` and `tone` are as the engine keeps them.
    pub(super) fn new(
        often: &[String],
        tone: Tone,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Find an emoji"));
        query.update(cx, |query, cx| query.focus(window, cx));
        let events = cx.subscribe_in(&query, window, |this, query, event, _, cx| match event {
            InputEvent::Change => {
                let text = query.read(cx).value();
                // Enter counts as a change too, and leaves the text as it is.
                if text.as_str() != this.searched {
                    this.fill(&text);
                    this.go_to(0, cx);
                }
            }
            InputEvent::PressEnter { shift, .. } => this.pick(this.active, *shift, cx),
            InputEvent::Focus | InputEvent::Blur => {}
        });
        let often = often
            .iter()
            .filter_map(|glyph| emoji::search(glyph, 1).pop());
        let mut picker = Self {
            own: Vec::new(),
            often: often.collect(),
            tone,
            query,
            searched: String::new(),
            shown: Vec::new(),
            rows: Vec::new(),
            active: 0,
            scroll: UniformListScrollHandle::new(),
            undrawn: undrawn(window),
            all: cx.focus_handle(),
            _events: events,
        };
        picker.fill("");
        picker
    }

    /// Offers the workspace's `own` too.
    pub(super) fn with_own(mut self, own: Vec<WorkspaceEmoji>) -> Self {
        self.own = own;
        self.fill("");
        self
    }

    /// Shows what `query` finds, or everything without one.
    fn fill(&mut self, query: &str) {
        let (undrawn, tone) = (self.undrawn, self.tone);
        let drawn = |emoji: &&Emoji| !undrawn.contains(&emoji.glyph);
        let sought = query.trim().to_lowercase().replace(' ', "_");
        let own = self.own.iter().filter(|own| own.name.contains(&sought));
        let mut shown: Vec<_> = own.map(Shown::own).collect();
        let own = (OWN, shown.len());
        let mut add = |name: &'static str, emoji: &[Emoji]| {
            let before = shown.len();
            shown.extend(emoji.iter().filter(drawn).map(|of| Shown::new(of, tone)));
            (name, shown.len() - before)
        };
        let sections = if query.trim().is_empty() {
            let groups = emoji::groups().iter();
            let often = add(OFTEN, &self.often);
            [own, often]
                .into_iter()
                .chain(groups.map(|group| add(group.name, &group.emoji)))
                .collect()
        } else {
            vec![own, add("Found", &emoji::search(query, RESULTS))]
        };
        self.rows = rows(&sections);
        self.shown = shown;
        query.clone_into(&mut self.searched);
    }

    /// Moves to emoji `at` and brings it into view.
    fn go_to(&mut self, at: usize, cx: &mut Context<Self>) {
        self.active = at.min(self.shown.len().saturating_sub(1));
        if let Some(row) = row_of(&self.rows, self.active) {
            // The first row comes with its title.
            let row = if row == 1 { 0 } else { row };
            self.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
        }
        cx.notify();
    }

    fn pick(&self, at: usize, more: bool, cx: &mut Context<Self>) {
        if let Some(emoji) = self.shown.get(at) {
            cx.emit(Picked {
                glyph: emoji.glyph.to_string(),
                more,
            });
        }
    }

    /// Everything again, with the group called `name` on top.
    fn open_group(&mut self, name: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        self.query.update(cx, |query, cx| {
            query.set_value("", window, cx);
            query.focus(window, cx);
        });
        self.fill("");
        let title = self.rows.iter().position(|row| *row == Row::Title(name));
        let Some(title) = title else {
            return;
        };
        if let Some(Row::Cells { first, .. }) = self.rows.get(title + 1) {
            self.active = *first;
        }
        self.scroll
            .scroll_to_item_strict(title, ScrollStrategy::Top);
        cx.notify();
    }

    fn set_tone(&mut self, tone: Tone, window: &mut Window, cx: &mut Context<Self>) {
        self.tone = tone;
        let text = self.query.read(cx).value();
        self.fill(&text);
        cx.emit(ToneSet(tone));
        self.query.update(cx, |query, cx| query.focus(window, cx));
        cx.notify();
    }

    /// Tab stays inside.
    fn stay(&self, window: &mut Window, cx: &mut App) {
        if !self.all.contains_focused(window, cx) {
            self.query.update(cx, |query, cx| query.focus(window, cx));
        }
    }

    /// The group whose emoji are on top of what shows, or the one the list is about to go to.
    fn group_on_top(&self) -> Option<&'static str> {
        let state = self.scroll.0.borrow();
        let top = if state.deferred_scroll_to_item.is_some() {
            row_of(&self.rows, self.active)?
        } else {
            let hidden = -state.base_handle.offset().y;
            let mut below = px(CELL) / 2.;
            let above = self.rows.iter().take_while(|_| {
                let on = below <= hidden;
                below += px(CELL);
                on
            });
            above.count()
        };
        let above = self.rows.get(..=top)?;
        above.iter().rev().find_map(|row| match row {
            Row::Title(name) => Some(*name),
            Row::Cells { .. } => None,
        })
    }

    fn draw_rows(&self, range: Range<usize>, page: &PageColors, cx: &Context<Self>) -> Vec<Div> {
        let row = |row: &Row| match row {
            Row::Title(name) => div()
                .h(px(CELL))
                .px(px(6.))
                .pb(px(5.))
                .flex()
                .items_end()
                .text_size(px(12.))
                .text_color(page.mu)
                .child(*name),
            Row::Cells { first, count } => div()
                .h(px(CELL))
                .flex()
                .children((*first..first + count).map(|at| self.cell(at, page, cx))),
        };
        self.rows
            .get(range)
            .unwrap_or_default()
            .iter()
            .map(row)
            .collect()
    }

    fn cell(&self, at: usize, page: &PageColors, cx: &Context<Self>) -> Stateful<Div> {
        let emoji = &self.shown[at];
        let active = at == self.active;
        div()
            .id(("emoji", at))
            .debug_selector(move || format!("emoji-{at}"))
            .role(Role::ListBoxOption)
            .aria_label(emoji.name.clone())
            .aria_selected(active)
            .aria_position_in_set(at + 1)
            .aria_size_of_set(self.shown.len())
            .when(
                active,
                gpui_kit::StatefulInteractiveElement::aria_active_descendant,
            )
            .size(px(CELL))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(8.))
            .text_size(px(21.))
            .clickable()
            .when(active, |cell| cell.bg(page.sel))
            // Only a pointer that moves takes over from the keyboard, not a list that scrolls.
            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                if this.active != at {
                    this.active = at;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, event: &gpui_kit::ClickEvent, _, cx| {
                this.pick(at, event.modifiers().shift, cx);
            }))
            .child(face(emoji.glyph.clone(), emoji.picture, 21.))
    }

    fn side(&self, page: &PageColors, cx: &Context<Self>) -> Div {
        let now = self.group_on_top();
        let own = self.own.first().map(|own| (OWN, None, Some(own.picture)));
        let often = (!self.often.is_empty()).then_some((OFTEN, None, None));
        let groups = emoji::groups().iter();
        let groups = groups.map(|group| (group.name, group.emoji.first().map(|e| e.glyph), None));
        let buttons = own.into_iter().chain(often).chain(groups);
        let buttons = buttons.map(|(name, glyph, picture)| {
            let on = now == Some(name);
            round(ElementId::from(SharedString::from(name)), name, page)
                .role(Role::Button)
                .aria_selected(on)
                .when(on, |button| button.bg(page.sel))
                .on_click(cx.listener(move |this, _, window, cx| this.open_group(name, window, cx)))
                .map(|button| match (glyph, picture) {
                    (Some(glyph), _) => button.child(glyph),
                    (None, Some(_)) => button.child(face(SharedString::default(), picture, 15.)),
                    (None, None) => button.child(ui::icon(Icon::Clock, 15., page.tx3)),
                })
        });
        div()
            .flex_none()
            .w(px(38.))
            .flex()
            .flex_col()
            .items_center()
            .children(buttons)
    }

    /// The emoji under the keyboard or the pointer by name, and the skin tones.
    fn foot(&self, page: &PageColors, cx: &Context<Self>) -> Div {
        let tones = Tone::ALL.into_iter().zip(TONES).map(|(tone, name)| {
            let on = tone == self.tone;
            round(ElementId::from(SharedString::from(name)), name, page)
                .role(Role::RadioButton)
                .aria_toggled(Toggled::from(on))
                .size(px(26.))
                .when(on, |button| button.bg(page.sel))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.set_tone(tone, window, cx);
                }))
                .child(SharedString::from(emoji::toned("✋", tone).to_owned()))
        });
        let named = self.shown.get(self.active).map(|emoji| {
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(9.))
                .child(face(emoji.glyph.clone(), emoji.picture, 24.))
                .child(
                    div()
                        .min_w_0()
                        .child(
                            div()
                                .truncate()
                                .text_size(px(12.5))
                                .child(emoji.name.clone()),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(px(11.5))
                                .text_color(page.mu)
                                .child(format!(":{}:", emoji.code)),
                        ),
                )
        });
        div()
            .h(px(52.))
            .px(px(12.))
            .border_t_1()
            .border_color(page.b1)
            .flex()
            .items_center()
            .justify_end()
            .gap(px(10.))
            .children(named)
            .child(div().flex_none().flex().children(tones))
    }
}

/// A small button with an emoji or an icon on it.
fn round(id: ElementId, name: &'static str, page: &PageColors) -> Stateful<Div> {
    let hov = page.hov;
    div()
        .id(id)
        .debug_selector(move || format!("emoji-{name}"))
        .aria_label(name)
        .tab_index(0)
        .size(px(30.))
        .rounded(px(8.))
        .border_1()
        .border_color(transparent_black())
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(15.))
        .clickable()
        .hover(move |button| button.bg(hov))
        .focus_visible(|button| button.border_color(tokens::FOCUS_RING))
}

impl Render for EmojiPicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = tokens::page(theme::palette(cx).mode);
        let list = uniform_list(
            "emoji-rows",
            self.rows.len(),
            cx.processor(move |this, range: Range<usize>, _, cx| this.draw_rows(range, &page, cx)),
        )
        .track_scroll(&self.scroll)
        .size_full();
        let grid = div()
            .id("emoji-grid")
            .debug_selector(|| "emoji-grid".to_owned())
            .role(Role::ListBox)
            .aria_label("Emoji")
            .h(px(CELL * ROWS))
            .flex_1()
            .min_w_0()
            .map(|grid| {
                if self.shown.is_empty() {
                    let none = div().p(px(10.)).text_size(px(12.5)).text_color(page.mu);
                    grid.child(none.child("No emoji of that name. Try another word."))
                } else {
                    grid.child(list)
                }
            });
        let search = kit::field_box(&page)
            .child(ui::icon(Icon::Search, 14., page.mu))
            .child(
                Input::new(&self.query)
                    .aria_label("Find an emoji")
                    .appearance(false)
                    .p_0()
                    .text_size(px(13.5)),
            );
        div()
            .id("emoji-picker")
            .debug_selector(|| "emoji-picker".to_owned())
            .role(Role::Dialog)
            .aria_label("Emoji")
            .track_focus(&self.all)
            .occlude()
            // The search keeps the keyboard, whatever is pressed.
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            // Before the search field takes them for its cursor.
            .capture_action(cx.listener(|this, _: &MoveLeft, _, cx| {
                cx.stop_propagation();
                this.go_to(this.active.saturating_sub(1), cx);
            }))
            .capture_action(cx.listener(|this, _: &MoveRight, _, cx| {
                cx.stop_propagation();
                this.go_to(this.active + 1, cx);
            }))
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                cx.stop_propagation();
                this.go_to(beside(&this.rows, this.active, false), cx);
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                cx.stop_propagation();
                this.go_to(beside(&this.rows, this.active, true), cx);
            }))
            .capture_action(cx.listener(|this, _: &IndentInline, window, cx| {
                cx.stop_propagation();
                window.focus_next(cx);
                this.stay(window, cx);
            }))
            .capture_action(cx.listener(|this, _: &OutdentInline, window, cx| {
                cx.stop_propagation();
                window.focus_prev(cx);
                this.stay(window, cx);
            }))
            .capture_action(cx.listener(|_, _: &Escape, _, cx| {
                cx.stop_propagation();
                cx.emit(Closed);
            }))
            .on_mouse_down_out(cx.listener(|_, _, _, cx| cx.emit(Closed)))
            .w(px(WIDTH))
            .rounded(px(14.))
            .bg(page.menu)
            .text_color(page.tx)
            .border_1()
            .border_color(page.b2)
            .shadow(vec![
                BoxShadow::new(px(0.), px(16.), page.pop_sh.into()).blur_radius(px(40.)),
            ])
            .flex()
            .flex_col()
            .child(div().p(px(10.)).child(search))
            .child(
                div()
                    .px(px(8.))
                    .pb(px(6.))
                    .flex()
                    .gap(px(4.))
                    .child(self.side(&page, cx))
                    .child(grid),
            )
            .child(self.foot(&page, cx))
    }
}

#[cfg(test)]
mod tests;
