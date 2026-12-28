//! A list of limited height in a dialog, menu or popup. It takes the room there is and gives way
//! before the title and the buttons around it, fades out where more is hidden, shows a thin bar
//! while the pointer is over it or it moves, and keeps the row with the keyboard in view.
use std::cell::{Cell, RefCell};

use gpui_kit::{
    AnyElement, App, Bounds, Div, ElementId, FocusHandle, Hsla, MouseButton, Pixels, Role,
    ScrollHandle, SharedString, Stateful, Window, canvas,
    component::scroll::{Scrollbar, ScrollbarMode},
    div, fill, linear_color_stop, linear_gradient, point,
    prelude::*,
    size,
};

use crate::scale::px;

/// How tall the fade at an edge is.
const FADE: f32 = 22.;

/// How much of a low window a list takes at most.
const LOW: f32 = 0.6;

/// What a list remembers between two frames.
struct Kept {
    scroll: ScrollHandle,
    rows: RefCell<Vec<FocusHandle>>,
    /// The row that had the keyboard last, which is in view.
    held: Cell<Option<usize>>,
    /// It was drawn before.
    known: Cell<bool>,
    over: bool,
}

#[derive(IntoElement)]
pub(crate) struct Scroller {
    id: SharedString,
    list: Stateful<Div>,
    /// The colour under the list, which its edges fade to.
    ground: Hsla,
    most: Option<Pixels>,
    fill: bool,
    scroll: Option<ScrollHandle>,
    rows: Vec<AnyElement>,
}

impl Scroller {
    /// The list `id` on `ground`, `label` its name for a screen reader.
    pub(crate) fn new(
        id: impl Into<SharedString>,
        role: Role,
        label: impl Into<SharedString>,
        ground: impl Into<Hsla>,
    ) -> Self {
        let id = id.into();
        let selector = id.to_string();
        let list = div()
            .id(ElementId::from(id.clone()))
            .debug_selector(move || selector)
            .role(role)
            .aria_label(label);
        Self {
            id,
            list,
            ground: ground.into(),
            most: None,
            fill: false,
            scroll: None,
            rows: Vec::new(),
        }
    }

    /// No taller than this, however much room there is; in a low window less.
    pub(crate) fn most(mut self, height: Pixels) -> Self {
        self.most = Some(height);
        self
    }

    /// Scrolls with a handle of the caller's.
    pub(crate) fn track(mut self, scroll: &ScrollHandle) -> Self {
        self.scroll = Some(scroll.clone());
        self
    }

    /// Takes the room that is left, also when it needs less.
    pub(crate) fn fill(mut self) -> Self {
        self.fill = true;
        self
    }
}

impl Styled for Scroller {
    fn style(&mut self) -> &mut gpui_kit::StyleRefinement {
        self.list.style()
    }
}

impl ParentElement for Scroller {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.rows.extend(elements);
    }
}

/// Brings row `to` of `rows` into view with the one after it, coming `from` another: a row at the
/// edge would lie under the fade.
pub(crate) fn reveal(scroll: &ScrollHandle, from: Option<usize>, to: usize, rows: usize) {
    let on = if from.is_some_and(|from| to < from) {
        to.saturating_sub(1)
    } else {
        (to + 1).min(rows.saturating_sub(1))
    };
    scroll.scroll_to_item(on);
}

/// Whether rows are hidden above and below.
fn hidden(scroll: &ScrollHandle) -> (bool, bool) {
    let (at, most) = (-scroll.offset().y, scroll.max_offset().y);
    let some = gpui_kit::px(1.);
    (at > some, at < most - some)
}

/// The fades over the edges where more is hidden.
fn fades(scroll: ScrollHandle, ground: Hsla) -> impl IntoElement {
    // Painted after the list, so it knows where that stands in this very frame.
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let (above, below) = hidden(&scroll);
            let tall = px(FADE).min(bounds.size.height / 2.);
            let strip = |top| Bounds::new(point(bounds.left(), top), size(bounds.size.width, tall));
            let clear = linear_color_stop(ground.opacity(0.), 1.);
            let solid = linear_color_stop(ground, 0.);
            if above {
                let down = linear_gradient(180., solid, clear);
                window.paint_quad(fill(strip(bounds.top()), down));
            }
            if below {
                let up = linear_gradient(0., solid, clear);
                window.paint_quad(fill(strip(bounds.bottom() - tall), up));
            }
        },
    )
    .absolute()
    .inset_0()
}

impl RenderOnce for Scroller {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let key = SharedString::from(format!("{}-kept", self.id));
        let kept = window.use_keyed_state(key, cx, |_, _| Kept {
            scroll: ScrollHandle::new(),
            rows: RefCell::default(),
            held: Cell::new(None),
            known: Cell::new(false),
            over: false,
        });
        let state = kept.read(cx);
        let scroll = self.scroll.unwrap_or_else(|| state.scroll.clone());
        let mut handles = state.rows.borrow_mut();
        if handles.len() < self.rows.len() {
            handles.resize_with(self.rows.len(), || cx.focus_handle());
        }
        let held =
            (handles.iter().take(self.rows.len())).position(|row| row.contains_focused(window, cx));
        let was = state.held.replace(held);
        // A press is on a row in view already, which must not move away under it.
        let walked = window.last_input_was_keyboard() || !state.known.replace(true);
        if walked
            && was != held
            && let Some(at) = held
        {
            reveal(&scroll, was, at, self.rows.len());
        }
        let rows: Vec<_> = (self.rows.into_iter().zip(handles.iter()))
            .map(|(row, focus)| {
                div()
                    .flex_none()
                    .track_focus(focus)
                    // It only knows where the keyboard is; a press does not bring it here.
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .child(row)
            })
            .collect();
        drop(handles);
        let mode = if state.over {
            ScrollbarMode::Always
        } else {
            ScrollbarMode::Scrolling
        };
        let most = self.most;
        let most = most.map(|most| most.min(window.viewport_size().height * LOW));
        let over = kept.clone();
        div()
            .id(SharedString::from(format!("{}-frame", self.id)))
            .relative()
            .min_h_0()
            .when(self.fill, Styled::flex_1)
            .flex()
            .flex_col()
            .when_some(most, gpui_kit::Styled::max_h)
            .on_hover(move |on, _, cx| {
                over.update(cx, |kept, cx| {
                    kept.over = *on;
                    cx.notify();
                });
            })
            .child(
                self.list
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .children(rows),
            )
            .child(fades(scroll.clone(), self.ground))
            .child(Scrollbar::vertical(&scroll).mode(mode))
    }
}

#[cfg(test)]
mod tests;
