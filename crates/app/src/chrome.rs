//! The window's own title bar (docs/milestones/UX-01.md). The system one is hidden, but Windows
//! still moves, snaps and maximizes the window: each area tells the hit test what it is, so a
//! drag on empty space moves the window, a double click maximizes it, and hovering Maximize
//! offers the Snap layouts. A Mac draws its own three buttons on the left, so ours stay away.
use crate::scale::px;
use gpui_kit::{
    AnyElement, Div, ElementId, FontWeight, IntoElement, MouseButton, Pixels, Point, Role,
    Stateful, Window, WindowControlArea, div, point, prelude::*, transparent_black,
};

use crate::{
    icons::Icon,
    keys::MAC,
    motion, spots,
    theme::{self, Palette},
    ui,
};

/// The bar's height.
pub(crate) const HEIGHT: f32 = 40.;

/// The bar: `left` from the left edge, `center` centred across the window, `right` before the
/// caption buttons. Every control in it must occlude the drag area behind.
pub(crate) fn bar(
    left: impl IntoElement,
    center: Option<AnyElement>,
    right: impl IntoElement,
    window: &Window,
    p: &Palette,
) -> Stateful<Div> {
    div()
        .id("title-bar")
        .relative()
        .flex_none()
        .h(px(HEIGHT))
        .w_full()
        .flex()
        .items_center()
        .bg(p.bar)
        .border_b_1()
        .border_color(p.border)
        .text_size(px(13.))
        .child(drag_area())
        .children(lights_room(window))
        .child(left)
        .children(center.map(|center| {
            div()
                .absolute()
                .top(px(6.))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(center)
        }))
        .child(div().flex_1())
        .child(right)
        .when(!MAC, |bar| bar.child(captions(window, p)))
}

/// The empty part of a title bar: it moves the window, and a double click zooms it. Windows does
/// both itself once told where the area is; a Mac has to be asked.
pub(crate) fn drag_area() -> Stateful<Div> {
    div()
        .id("title-drag")
        .absolute()
        .inset_0()
        .window_control_area(WindowControlArea::Drag)
        .when(MAC, |area| {
            area.on_mouse_down(MouseButton::Left, |event, window, _| {
                if event.click_count == 2 {
                    window.titlebar_double_click();
                } else {
                    window.start_window_move();
                }
            })
        })
}

/// Room for a Mac's three window buttons, which it draws itself; none in full screen, where they
/// hide with the menu bar. They keep their size whatever the interface scale.
pub(crate) fn lights_room(window: &Window) -> Option<Div> {
    (MAC && !window.is_fullscreen()).then(|| div().flex_none().w(gpui_kit::px(LIGHTS_WIDTH)))
}

/// From the window's left edge to past the third button.
const LIGHTS_WIDTH: f32 = 72.;
/// The height of one of a Mac's window buttons.
const LIGHT: f32 = 14.;

/// Where a Mac's window buttons start: centred in the bar at the present scale.
pub(crate) fn lights() -> Point<Pixels> {
    let top = (f32::from(px(HEIGHT)) - LIGHT) / 2.;
    point(gpui_kit::px(13.), gpui_kit::px(top))
}

/// The bar before sign-in: the mark and the app's name, then the theme switch and the caption
/// buttons.
pub(crate) fn plain(window: &Window, p: &Palette) -> Stateful<Div> {
    let (label, icon) = match p.mode {
        theme::Mode::Light => ("Switch to dark theme", Icon::Moon),
        theme::Mode::Dark => ("Switch to light theme", Icon::Sun),
    };
    let right = div().mr(px(2.)).child(
        button("theme", label, icon, p)
            .tab_index(0)
            .relative()
            .child(spots::name(theme::wave::BUTTON))
            .on_click(|_, window, cx| theme::wave::toggle(window, cx)),
    );
    let left = div()
        .ml(px(14.))
        .flex()
        .items_center()
        .gap(px(8.))
        .child(theme::logo(px(20.)))
        .child(div().font_weight(FontWeight::SEMIBOLD).child("Loomis"));
    bar(left, None, right, window, p)
}

/// The bar with the window's own buttons and nothing else.
pub(crate) fn bare(window: &Window, p: &Palette) -> Stateful<Div> {
    bar(div(), None, div(), window, p)
        .bg(transparent_black())
        .border_color(transparent_black())
}

/// Over a window that keeps its size: it is dragged, minimized and, where it `closes`, closed.
#[cfg(windows)]
pub(crate) fn fixed(closes: bool, p: &Palette) -> Stateful<Div> {
    let (least, close) = (WindowControlArea::Min, WindowControlArea::Close);
    div()
        .id("title-bar")
        .h(px(HEIGHT))
        .w_full()
        .flex()
        .justify_end()
        .child(drag_area())
        .child(caption("caption-min", "Minimize", Icon::Minimize, least, p))
        .when(closes, |bar| {
            bar.child(caption("caption-close", "Close", Icon::Close, close, p))
        })
}

/// A title bar button: a 30 px icon button that keeps the drag area from taking its clicks.
pub(crate) fn button(
    id: &'static str,
    label: impl Into<gpui_kit::SharedString>,
    icon: Icon,
    p: &Palette,
) -> ui::Button {
    ui::icon_button(id, label, icon, p).occlude()
}

/// The Restore button's id: shown in place of Maximize while the window is maximized.
const RESTORE: &str = "caption-restore";

/// Minimize, Maximize or Restore, and Close, drawn as Windows 11 draws them.
fn captions(window: &Window, p: &Palette) -> Div {
    let maximized = window.is_maximized();
    let (max_label, max_icon) = if maximized {
        ("Restore", Icon::Restore)
    } else {
        ("Maximize", Icon::Maximize)
    };
    div()
        .h_full()
        .flex()
        .ml(px(4.))
        .border_l_1()
        .border_color(p.border)
        .child(caption(
            "caption-min",
            "Minimize",
            Icon::Minimize,
            WindowControlArea::Min,
            p,
        ))
        .child(caption(
            if maximized { RESTORE } else { "caption-max" },
            max_label,
            max_icon,
            WindowControlArea::Max,
            p,
        ))
        .child(caption(
            "caption-close",
            "Close",
            Icon::Close,
            WindowControlArea::Close,
            p,
        ))
}

fn caption(
    id: &'static str,
    label: &'static str,
    icon: Icon,
    area: WindowControlArea,
    p: &Palette,
) -> Stateful<Div> {
    let close = area == WindowControlArea::Close;
    let (hover, hover_fg) = if close {
        (p.close, gpui_kit::white().into())
    } else {
        (p.border, p.text_2)
    };
    div()
        .id(id)
        .group(id)
        .role(Role::Button)
        .aria_label(label)
        .window_control_area(area)
        // Windows presses these itself on a mouse click. A screen reader's press is not a mouse
        // click, so it is answered here, without touching the mouse path. GPUI cannot restore a
        // maximized window, so Restore leaves that to Win+Down and Alt+Space.
        .when(id == RESTORE, |caption| {
            caption.aria_description("Win+Down restores the window")
        })
        .when(id != RESTORE, |caption| {
            caption.on_a11y_action(gpui_kit::accesskit::Action::Click, move |_, window, cx| {
                match area {
                    WindowControlArea::Min => window.minimize_window(),
                    WindowControlArea::Max => window.zoom_window(),
                    _ => {
                        if !crate::tray::takes(window, cx) {
                            window.remove_window();
                        }
                    }
                }
            })
        })
        .occlude()
        .w(px(46.))
        .h_full()
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .child(motion::hover_bg(
            (ElementId::from(id), "fill"),
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .bottom_0()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    ui::icon(icon, 10., p.text_2)
                        .group_hover(id, move |style| style.text_color(hover_fg)),
                ),
            hover.opacity(0.),
            hover,
        ))
}
