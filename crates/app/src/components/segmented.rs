//! Segmented tabs: a `seg` track holding tabs, the chosen one raised on `segOn` with `segSh`
//! (`Main.dc.html:84-86`, the `SEG` helper at `Backlog.dc.html:117`). The others are muted and
//! turn `tx` under the pointer; nothing animates.
use crate::scale::px;
use gpui_kit::{
    BoxShadow, Div, FocusHandle, FontWeight, Role, SharedString, Stateful, div, prelude::*,
    transparent_black,
};

use crate::{
    theme::Mode,
    ui::tokens::{self, FOCUS_RING},
};

/// Large is the page toolbar's (30 px tabs, 11 px track); small sits in panels and the sheet
/// (28 px tabs, 10 px track; `Main.dc.html:273-274`); mini heads a card (26 px tabs, 10 px
/// track; `Dashboard.dc.html:75-76`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Size {
    Large,
    Small,
    Mini,
}

/// The track: `padding: 3px; gap: 2px; background: seg; border: 1px solid b1`.
pub(crate) fn track(
    id: &'static str,
    label: &'static str,
    size: Size,
    mode: Mode,
) -> Stateful<Div> {
    let t = tokens::page(mode);
    div()
        .id(id)
        .role(Role::TabList)
        .aria_label(label)
        .flex()
        .gap(px(2.))
        .p(px(3.))
        .rounded(px(match size {
            Size::Large => 11.,
            Size::Small | Size::Mini => 10.,
        }))
        .bg(t.seg)
        .border_1()
        .border_color(t.b1)
}

/// One tab. The caller adds its text, any count, a `min_w` where the design sets one, and the
/// click.
pub(crate) fn tab(
    id: SharedString,
    label: impl Into<SharedString>,
    selected: bool,
    focus: &FocusHandle,
    size: Size,
    mode: Mode,
) -> Stateful<Div> {
    let t = tokens::page(mode);
    let selector = id.to_string();
    let (height, pad, radius, text) = match size {
        Size::Large => (30., 14., 8., 13.),
        Size::Small => (28., 12., 7., 12.5),
        Size::Mini => (26., 11., 7., 12.5),
    };
    div()
        .id(id)
        .debug_selector(move || selector.clone())
        .role(Role::Tab)
        .aria_label(label)
        .aria_selected(selected)
        .track_focus(focus)
        .h(px(height))
        .px(px(pad))
        .rounded(px(radius))
        .border_1()
        .border_color(transparent_black())
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .text_size(px(text))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .map(|tab| {
            if selected {
                tab.bg(t.seg_on).text_color(t.tx).shadow(raised(mode))
            } else {
                tab.text_color(t.mu).hover(move |tab| tab.text_color(t.tx))
            }
        })
        .focus_visible(|style| style.border_color(FOCUS_RING))
}

/// `segSh`: `0 1px 2px rgba(16,16,20,.08), 0 0 0 1px #E7E7EA` in light, `0 0 0 1px #34343C` in
/// dark. The ring, not the fill, is what sets the raised tab apart from its track.
pub(crate) fn raised(mode: Mode) -> Vec<BoxShadow> {
    let t = tokens::page(mode);
    let ring = BoxShadow::new(px(0.), px(0.), t.seg_ring.into()).spread_radius(px(1.));
    match mode {
        Mode::Light => vec![
            BoxShadow::new(px(0.), px(1.), t.seg_drop.into()).blur_radius(px(2.)),
            ring,
        ],
        Mode::Dark => vec![ring],
    }
}

#[cfg(test)]
mod tests;
