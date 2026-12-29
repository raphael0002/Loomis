//! Windows of their own beside Loomis: the call kept small, and who calls.
//!
//! gpui takes the window that drew something last for the window it is in. Such a window therefore
//! never touches the workspace while it draws, or what the workspace does next would happen in it;
//! it draws a picture that it takes whenever the workspace changes.
use std::{cell::Cell, rc::Rc};

use client::CallPrefs;
use gpui_kit::{
    AnyWindowHandle, App, Bounds, Context, Div, Entity, FontWeight, Pixels, Point, SharedString,
    Size, Stateful, Task, WeakEntity, Window, WindowBackgroundAppearance, WindowBounds, WindowKind,
    WindowOptions, base::Root, div, point, prelude::*, transparent_black,
};

#[cfg(windows)]
use raw_window_handle::HasWindowHandle;

use super::super::{
    Workspace,
    people::kit::{self, Press},
    sidebar::tip,
};
#[cfg(windows)]
use crate::unseen;
use crate::{
    chrome,
    icons::Icon,
    scale::px,
    theme::{self, Palette},
    ui::{
        self,
        tokens::{self, PageColors},
    },
};

/// Between two cards in one such window; in design px, like all here.
pub(super) const BETWEEN: f32 = 8.;
/// The line on top of a card.
pub(super) const TOP: f32 = 24.;
/// From the edges of the screen.
const EDGE: f32 = 16.;

pub(super) trait Beside: 'static {
    fn workspace(&self) -> &WeakEntity<Workspace>;
}

/// A press in the window `V` that the workspace carries out.
pub(super) fn tell<V: Beside>(press: impl Press) -> impl Press<V> {
    move |this: &mut V, window: &mut Window, cx: &mut Context<V>| {
        let workspace = this.workspace().clone();
        // Loomis may be closing, and this window with it.
        let _ = workspace.update(cx, |this, cx| press(this, window, cx));
    }
}

/// Where such a window opens as long as nobody moved it: at the right of the screen.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Corner {
    Top,
    Bottom,
}

/// A window of `room` over all other programs, where it was `kept` or in its corner. It may become
/// higher by `grows` and is on the screen then, too.
pub(super) fn options(
    (room, grows): (Size<Pixels>, Pixels),
    kept: Option<(i32, i32)>,
    corner: Corner,
    window: &Window,
    cx: &App,
) -> WindowOptions {
    #[expect(clippy::cast_precision_loss, reason = "a place on a screen")]
    let kept = kept.map(|(x, y)| point(gpui_kit::px(x as f32), gpui_kit::px(y as f32)));
    let middle = kept.map(|at| at + point(room.width / 2., room.height / 2.));
    let displays = cx.displays().into_iter();
    // A screen that is gone takes the place on it along.
    let there = middle.and_then(|middle| {
        let mut displays = displays.filter(|display| display.bounds().contains(&middle));
        displays.next()
    });
    let kept = kept.filter(|_| there.is_some());
    let display = there
        .or_else(|| window.display(cx))
        .or_else(|| cx.primary_display());
    let bounds = display.as_ref().map(|display| {
        let free = display.visible_bounds();
        let at = kept.unwrap_or_else(|| {
            let end = free.bottom_right() - point(room.width + px(EDGE), room.height + px(EDGE));
            match corner {
                Corner::Top => point(end.x, free.origin.y + px(EDGE)),
                Corner::Bottom => end,
            }
        });
        let most = gpui_kit::size(room.width, room.height + grows);
        Bounds::new(within(at, most, free), room)
    });
    WindowOptions {
        window_bounds: Some(bounds.map_or_else(
            || WindowBounds::centered(None, room, cx),
            WindowBounds::Windowed,
        )),
        display_id: display.map(|display| display.id()),
        titlebar: None,
        kind: WindowKind::PopUp,
        focus: false,
        is_resizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        ..WindowOptions::default()
    }
}

/// Opens such a window. The view that gpui puts around every other one paints the page's colour
/// over all of the window; here only the cards show.
pub(super) fn open<V: Render>(
    options: WindowOptions,
    cx: &mut App,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
) -> Task<gpui_kit::Result<AnyWindowHandle>> {
    let opens = cx.open_window(options, |window, cx| {
        theme::follow(window, cx);
        let view = build(window, cx);
        cx.new(|cx| Root::new(view, window, cx).bg(transparent_black()))
    });
    cx.spawn(async move |cx| {
        let opened = opens.await?;
        #[cfg(windows)]
        if let Ok(Some(handle)) = opened.update(cx, |_, window, _| {
            let handle = HasWindowHandle::window_handle(window).ok();
            handle.map(|handle| handle.as_raw())
        }) {
            unseen::bare(handle);
        }
        #[cfg(not(windows))]
        let _ = cx;
        Ok(opened.into())
    })
}

/// The nearest place to `at` where all of `room` is in `free`.
fn within(at: Point<Pixels>, room: Size<Pixels>, free: Bounds<Pixels>) -> Point<Pixels> {
    let last = free.bottom_right() - point(room.width, room.height);
    point(
        at.x.min(last.x).max(free.origin.x),
        at.y.min(last.y).max(free.origin.y),
    )
}

/// Follows where someone moves `window`, and once it closes `keep`s that for the next one.
pub(super) fn keep_place<V: Beside>(
    window: &mut Window,
    keep: fn(&mut CallPrefs, (i32, i32)),
    cx: &mut Context<V>,
) {
    let opened = window.bounds().origin;
    let at = Rc::new(Cell::new(opened));
    let now = Rc::clone(&at);
    let follows =
        cx.observe_window_bounds(window, move |_, window, _| now.set(window.bounds().origin));
    cx.on_release(move |this, cx| {
        drop(follows);
        let (at, moved) = (at.get(), at.get() - opened);
        // Losing its frame moves a new window by a few pixels, and the system rounds.
        if moved.x.abs().max(moved.y.abs()) < gpui_kit::px(12.) {
            return;
        }
        #[expect(clippy::cast_possible_truncation, reason = "a place on a screen")]
        let at = (f32::from(at.x) as i32, f32::from(at.y) as i32);
        // Loomis may be closing; then the place is not kept.
        let _ = this.workspace().update(cx, |this, cx| {
            this.change_calls(|calls| keep(calls, at), cx);
        });
    })
    .detach();
}

/// A card that floats over other programs. All of it that is no button moves it. It has no shadow:
/// its window is as large as the card, and would cut it off.
pub(super) fn floating(p: &Palette) -> Div {
    let page = tokens::page(p.mode);
    div()
        .relative()
        .rounded(px(16.))
        .bg(page.card)
        .border_1()
        .border_color(page.b3)
        .flex()
        .flex_col()
        .child(chrome::drag_area())
}

/// The line on top of such a card: what it is, and `end` at its right.
pub(super) fn top(
    sign: impl IntoElement,
    text: impl Into<SharedString>,
    page: &PageColors,
    end: impl IntoIterator<Item = gpui_kit::AnyElement>,
) -> Div {
    div()
        .h(px(TOP))
        .flex_none()
        .flex()
        .items_center()
        .gap(px(8.))
        .text_size(px(12.5))
        .text_color(page.mu)
        .child(sign)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::MEDIUM)
                .child(text.into()),
        )
        .children(end)
}

/// A small button in that line.
pub(super) fn little<V: 'static>(
    id: &'static str,
    label: &'static str,
    icon: Icon,
    page: &PageColors,
    press: impl Press<V>,
    cx: &mut Context<V>,
) -> Stateful<Div> {
    let hov = page.hov;
    let button = kit::pressable(id.into(), label.into(), press, cx)
        .occlude()
        .size(px(TOP))
        .rounded(px(7.))
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .hover(move |button| button.bg(hov))
        .child(ui::icon(icon, 13., page.mu));
    tip(button, label)
}

#[cfg(test)]
mod tests;
