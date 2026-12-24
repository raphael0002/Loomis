//! Rows that draw only what is in view, and the keyboard's walk over them, for the Sprints,
//! Backlog, GitHub and Documents pages.
use std::{collections::HashMap, hash::Hash};

use domain::IssueId;
use gpui_kit::{
    AnyElement, Bounds, FocusHandle, Pixels, ScrollHandle, Window, canvas, point, prelude::*, size,
};

use super::super::Workspace;
use crate::theme::wave::{shade, shaded};
use crate::{
    scale::px,
    theme::{self, Palette},
};

/// How many rows are drawn past each edge of the view.
const SPARE: f32 = 4.;

/// A page's rows: their focus, the page's scroll, and where the keyboard is.
pub(in crate::views) struct Walk<I = IssueId> {
    rows: HashMap<I, FocusHandle>,
    pub(in crate::views) scroll: ScrollHandle,
    /// The row last focused: J and K go on from it.
    here: Option<I>,
    /// The ticked rows, in the order they were ticked.
    pub(in crate::views) picked: Vec<I>,
}

impl<I: Copy + Eq + Hash> Walk<I> {
    pub(in crate::views) fn new() -> Self {
        Self {
            rows: HashMap::new(),
            scroll: ScrollHandle::new(),
            here: None,
            picked: Vec::new(),
        }
    }

    fn focus(&mut self, id: I, cx: &mut Context<Workspace>) -> FocusHandle {
        self.rows
            .entry(id)
            .or_insert_with(|| cx.focus_handle().tab_stop(true))
            .clone()
    }

    fn focused(&self, id: I, window: &Window) -> bool {
        self.rows
            .get(&id)
            .is_some_and(|focus| focus.is_focused(window))
    }

    /// The row with focus, if one has it.
    pub(in crate::views) fn current(&self, window: &Window) -> Option<I> {
        self.rows
            .iter()
            .find(|(_, focus)| focus.is_focused(window))
            .map(|(id, _)| *id)
    }

    /// J and K: the next or previous row of `order`.
    pub(in crate::views) fn step(
        &mut self,
        order: &[I],
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        // Back from an open task, no row has focus.
        let at = order
            .iter()
            .position(|id| self.focused(*id, window))
            .or_else(|| order.iter().position(|id| Some(*id) == self.here));
        let last = order.len().saturating_sub(1);
        let next = at.map_or(0, |at| at.saturating_add_signed(delta).min(last));
        let Some(&id) = order.get(next) else {
            return;
        };
        self.focus(id, cx).focus(window, cx);
        // Forgotten, so that a row scrolled out of view shows again even when J stays on it.
        self.here = None;
        cx.notify();
    }

    /// Which of `ids` has focus, and `here` with it. A row focus just came to by a key is
    /// scrolled to show whole; under a click the page stands still.
    fn follow(
        &mut self,
        mut ids: impl Iterator<Item = I>,
        list: Bounds<Pixels>,
        height: Pixels,
        window: &Window,
        cx: &mut Context<Workspace>,
    ) -> Option<usize> {
        let current = self.current(window)?;
        let at = ids.position(|id| id == current)?;
        let moved = self.here.replace(current) != Some(current);
        if moved && window.last_input_was_keyboard() {
            let (top, view) = (list.top() + height * at, self.scroll.bounds());
            let by = if top < view.top() {
                view.top() - top
            } else {
                (view.bottom() - top - height).min(px(0.))
            };
            if by != px(0.) {
                let offset = self.scroll.offset();
                self.scroll.set_offset(point(offset.x, offset.y + by));
                // This frame is laid out already, and a notify while drawing is dropped.
                let workspace = cx.entity_id();
                cx.defer(move |cx| cx.notify(workspace));
            }
        }
        Some(at)
    }
}

/// What a row is drawn with: its focus handle and whether it holds the focus, and the width of
/// the list.
pub(in crate::views) struct Line<'a> {
    pub(in crate::views) focus: &'a FocusHandle,
    pub(in crate::views) focused: bool,
    pub(in crate::views) width: f32,
    pub(in crate::views) p: &'a Palette,
}

/// How a page keeps its rows: what each one is, their height and the page's `Walk`.
pub(in crate::views) struct Rows<T, I = IssueId> {
    pub(in crate::views) items: Vec<T>,
    pub(in crate::views) height: f32,
    pub(in crate::views) id: fn(&T) -> I,
    pub(in crate::views) walk: fn(&mut Workspace) -> Option<&mut Walk<I>>,
}

/// The rows of one list. Only those in view are drawn, with both ends and the focused row's
/// neighbours, so that Tab enters, walks and leaves the list in order.
pub(in crate::views) fn lines<T: 'static, I: Copy + Eq + Hash + 'static>(
    rows: Rows<T, I>,
    draw: impl Fn(&mut Workspace, &T, &Line, &mut Context<Workspace>) -> AnyElement + 'static,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let Rows {
        items,
        height,
        id,
        walk,
    } = rows;
    let (count, height) = (items.len(), px(height));
    let workspace = cx.entity();
    // The rows are drawn after the card they are in, in its colours.
    let light = shade();
    let drawn = canvas(
        move |bounds, window, cx| {
            let seen = window.content_mask().bounds;
            let (from, to) = (seen.top() - height * SPARE, seen.bottom() + height * SPARE);
            let mut drawn = shaded(light, || {
                workspace.update(cx, |this, cx| {
                    let focused = walk(this).and_then(|walk| {
                        walk.follow(items.iter().map(id), bounds, height, window, cx)
                    });
                    let p = theme::palette(cx);
                    let width = crate::scale::design(bounds.size.width);
                    let mut drawn = Vec::new();
                    for (at, item) in items.iter().enumerate() {
                        let top = bounds.top() + height * at;
                        let near = at == 0
                            || at + 1 == items.len()
                            || focused.is_some_and(|focused| focused.abs_diff(at) <= 1);
                        if !near && !(from..to).contains(&top) {
                            continue;
                        }
                        if let Some(focus) = walk(this).map(|walk| walk.focus(id(item), cx)) {
                            let line = Line {
                                focus: &focus,
                                focused: focused == Some(at),
                                width,
                                p: &p,
                            };
                            drawn.push((top, draw(this, item, &line, cx)));
                        }
                    }
                    drawn
                })
            });
            for (top, row) in &mut drawn {
                let space = size(bounds.size.width.into(), height.into());
                row.layout_as_root(space, window, cx);
                row.prepaint_at(point(bounds.left(), *top), window, cx);
            }
            drawn
        },
        |_, mut drawn, window, cx| {
            for (_, row) in &mut drawn {
                row.paint(window, cx);
            }
        },
    );
    drawn.w_full().h(height * count).into_any_element()
}
