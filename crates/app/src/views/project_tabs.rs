//! The tabs under a project's name while its tasks are open: Board and List. Its other pages are in
//! the sidebar.
use crate::ui::Clickable as _;
use domain::Layout;
use gpui_kit::{
    Div, FontWeight, Role, Stateful, component::tooltip::Tooltip, div, prelude::*,
    transparent_black,
};

use super::Workspace;
use crate::{
    icons::Icon,
    keys,
    scale::px,
    theme::Palette,
    ui::{self, tokens},
};

/// Board and List: the name, the icon and the layout of each.
pub(super) const TABS: [(&str, Icon, Layout); 2] = [
    ("Board", Icon::Board, Layout::Board),
    ("List", Icon::List, Layout::List),
];

/// `None` on the pages that show no tasks.
pub(super) fn render(
    this: &Workspace,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<Stateful<Div>> {
    if this.screen_open() {
        return None;
    }
    let page = tokens::page(p.mode);
    let (ink, hover) = (page.tx, page.hov);
    let tab = |(at, (name, icon, layout)): (usize, (&'static str, Icon, Layout))| {
        let on = this.layout == layout;
        div()
            .id(name)
            .debug_selector(move || format!("layout-{name}"))
            .role(Role::Tab)
            .aria_label(name)
            .aria_selected(on)
            .track_focus(&this.layout_tabs[at])
            .relative()
            .flex_none()
            .h(px(32.))
            .mb(px(6.))
            .px(px(9.))
            .rounded(px(8.))
            .border_1()
            .border_color(transparent_black())
            .flex()
            .items_center()
            .gap(px(6.))
            .text_size(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(if on { page.tx } else { page.mu })
            .clickable()
            .hover(move |tab| tab.text_color(ink).bg(hover))
            .focus_visible(|tab| tab.border_color(tokens::FOCUS_RING))
            .tooltip(move |window, cx| {
                Tooltip::new(format!("{name}, {}", keys::label("ctrl-b"))).build(window, cx)
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.set_layout(layout, window, cx);
                cx.notify();
            }))
            .child(ui::icon(icon, 15., if on { page.tx } else { page.mu }))
            .child(name)
            .when(on, |tab| {
                tab.child(
                    div()
                        .absolute()
                        .left(px(8.))
                        .right(px(8.))
                        .bottom(px(-8.))
                        .h(px(2.))
                        .rounded_full()
                        .bg(page.acc),
                )
            })
    };
    let tabs: Vec<_> = TABS.into_iter().enumerate().map(tab).collect();
    Some(
        div()
            .id("layout")
            .role(Role::TabList)
            .aria_label("How the tasks are shown")
            .flex()
            .gap(px(2.))
            .border_b_1()
            .border_color(page.b1)
            .children(tabs),
    )
}
