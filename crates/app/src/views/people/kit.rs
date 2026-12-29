//! What every Settings page is made of (`design/v3/source/Settings.dc.html`): its head, cards of
//! settings, tables, buttons, switches and dialogs.
use gpui_kit::{
    AnimationExt as _, AnyElement, BoxShadow, ClickEvent, Div, FocusHandle, FontWeight, Role,
    SharedString, SpringAnimation, SpringConfig, Stateful, Toggled, Window, anchored, deferred,
    div, point, prelude::*, transparent_black,
};

use super::super::{FocusNext, FocusPrevious, Workspace};
use crate::{
    icons::Icon,
    motion,
    scale::px,
    spots,
    theme::Palette,
    ui::{
        self,
        tokens::{self, PageColors},
    },
};

/// What a control does when it is pressed.
pub(in crate::views) trait Press<V = Workspace>:
    Fn(&mut V, &mut Window, &mut Context<V>) + 'static
{
}

impl<V, F: Fn(&mut V, &mut Window, &mut Context<V>) + 'static> Press<V> for F {}

/// A part of a page, drawn with its colours.
pub(in crate::views) fn paged<E>(p: &Palette, draw: impl FnOnce(&PageColors) -> E) -> E {
    draw(&tokens::page(p.mode))
}

/// A section: its head, then what the caller adds, 20 px apart.
pub(in crate::views) fn section(
    title: &'static str,
    line: impl Into<SharedString>,
    action: Option<AnyElement>,
    p: &Palette,
) -> Div {
    let head = paged(p, |page| {
        div().flex().flex_wrap().items_end().gap(px(12.)).child(
            div()
                .flex_1()
                .min_w(px(240.))
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .id("settings-section")
                        .role(Role::Heading)
                        .aria_label(title)
                        .text_size(px(20.))
                        .line_height(px(28.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(13.5))
                        .line_height(px(20.))
                        .text_color(page.mu)
                        .child(line.into()),
                ),
        )
    });
    div()
        .flex()
        .flex_col()
        .gap(px(20.))
        .child(head.children(action))
}

/// Parts of a section side by side where each has room for a setting and its control on one line,
/// else under each other.
pub(in crate::views) fn columns(
    left: impl IntoIterator<Item = Div>,
    right: impl IntoIterator<Item = Div>,
) -> Div {
    let column = |parts: Vec<Div>| {
        let column = div()
            .flex_grow(1.)
            .flex_shrink(1.)
            .flex_basis(px(540.))
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(20.));
        (!parts.is_empty()).then(|| column.children(parts))
    };
    div()
        .flex()
        .flex_wrap()
        .items_start()
        .gap(px(20.))
        .children(column(left.into_iter().collect()))
        .children(column(right.into_iter().collect()))
}

/// A titled part of a section.
pub(in crate::views) fn part(title: &'static str, body: impl IntoElement) -> Div {
    div()
        .child(
            div()
                .id(title)
                .role(Role::Heading)
                .aria_label(title)
                .mb(px(10.))
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(body)
}

/// The box around settings or a table.
pub(in crate::views) fn card(page: &PageColors) -> Div {
    div()
        .rounded(px(14.))
        .border_1()
        .border_color(page.b1)
        .bg(page.card)
}

/// A setting's name and what it does; its control follows at the end (`.srw`).
pub(in crate::views) fn setting(
    name: impl Into<SharedString>,
    line: impl Into<SharedString>,
    first: bool,
    page: &PageColors,
) -> Div {
    div()
        .min_h(px(62.))
        .px(px(16.))
        .py(px(11.))
        .when(!first, |row| row.border_t_1().border_color(page.b1))
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x(px(20.))
        .gap_y(px(8.))
        .child(
            div()
                .flex_1()
                .min_w(px(220.))
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::MEDIUM)
                        .child(name.into()),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .line_height(px(18.))
                        .text_color(page.mu)
                        .child(line.into()),
                ),
        )
}

/// A setting's value that cannot be changed here.
pub(in crate::views) fn plain(value: impl Into<SharedString>, page: &PageColors) -> Div {
    div()
        .text_size(px(13.5))
        .text_color(page.tx2)
        .child(value.into())
}

pub(in crate::views) fn pressable<V: 'static>(
    id: SharedString,
    label: SharedString,
    press: impl Press<V>,
    cx: &mut Context<V>,
) -> Stateful<Div> {
    let selector = id.to_string();
    div()
        .id(id)
        .debug_selector(move || selector)
        .role(Role::Button)
        .aria_label(label)
        .tab_index(0)
        .relative()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(7.))
        .whitespace_nowrap()
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .active(|button| button.opacity(tokens::PRESSED))
        .focus_visible(|button| button.border_color(tokens::FOCUS_RING))
        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
            cx.stop_propagation();
            spots::click(event);
            press(this, window, cx);
        }))
        .child(spots::spot(None))
}

/// Something chosen, under the list it was chosen in: a press takes it out again. `name` is what
/// the chip shows, `whole` what a screen reader hears.
pub(in crate::views) fn chip(
    id: impl Into<SharedString>,
    (name, whole): (&str, &str),
    page: &PageColors,
    press: impl Press<Workspace>,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    button(id, format!("Take out {whole}"), page, press, cx)
        .h(px(28.))
        .max_w(px(180.))
        .pl(px(10.))
        .pr(px(8.))
        .rounded(px(8.))
        .border_color(transparent_black())
        .bg(page.soft)
        .child(div().min_w_0().truncate().child(name.to_owned()))
        .child(ui::icon(Icon::Cancel, 10., page.mu))
}

/// An outlined button (`.bt`). The caller adds its text.
pub(in crate::views) fn button<V: 'static>(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    page: &PageColors,
    press: impl Press<V>,
    cx: &mut Context<V>,
) -> Stateful<Div> {
    let hov = page.hov;
    pressable(id.into(), label.into(), press, cx)
        .h(px(36.))
        .px(px(12.))
        .rounded(px(10.))
        .border_1()
        .border_color(page.b2)
        .bg(page.card)
        .hover(move |button| button.bg(hov))
}

/// The one main button of a page or dialog (`.pb`).
pub(in crate::views) fn primary(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    page: &PageColors,
    press: impl Press,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    pressable(id.into(), label.into(), press, cx)
        .h(px(36.))
        .px(px(14.))
        .rounded(px(10.))
        .border_1()
        .border_color(page.pri)
        .bg(page.pri)
        .text_color(page.onpri)
        .hover(|button| button.opacity(0.9))
}

/// A value that opens its choices.
pub(in crate::views) fn select(
    id: impl Into<SharedString>,
    name: &str,
    value: impl Into<SharedString>,
    page: &PageColors,
    press: impl Press,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let value = value.into();
    button(id, format!("{name}, {value}. Change"), page, press, cx)
        .h(px(34.))
        .min_w(px(132.))
        .justify_between()
        .child(value)
        .child(ui::icon(Icon::ChevronDown, 12., page.mu))
}

/// A quiet value inside a table row: no border, its text level with the column's name.
pub(in crate::views) fn cell_button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    page: &PageColors,
    press: impl Press,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let hov = page.hov;
    pressable(id.into(), label.into(), press, cx)
        .h(px(30.))
        .ml(px(-10.))
        .px(px(9.))
        .rounded(px(8.))
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .font_weight(FontWeight::NORMAL)
        .hover(move |button| button.bg(hov))
}

/// The 38 × 22 switch; its knob slides over.
pub(in crate::views) fn switch(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    on: bool,
    page: &PageColors,
    press: impl Press,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    const SLIDE: SpringConfig = SpringConfig::new(520., 42., 1.);
    let id = id.into();
    let knob = div()
        .size(px(18.))
        .rounded_full()
        .bg(gpui_kit::white())
        .shadow(vec![
            BoxShadow::new(px(0.), px(1.), gpui_kit::black().opacity(0.2)).blur_radius(px(2.)),
        ])
        .with_spring(
            SharedString::from(format!("{id}-knob")),
            SpringAnimation::new(SLIDE)
                .to(if on { 1. } else { 0. })
                .with_epsilon(0.01),
            |knob, t| knob.ml(px(16. * t)),
        );
    pressable(id, label.into(), press, cx)
        .role(Role::Switch)
        .aria_toggled(Toggled::from(on))
        .w(px(38.))
        .h(px(22.))
        .p(px(1.))
        .rounded(px(11.))
        .border_1()
        .border_color(if on { page.acc_fill } else { page.b4 })
        .bg(if on { page.acc_fill } else { page.b4 })
        .justify_start()
        .child(knob)
}

/// The frame of a table, scrolling sideways when narrower than `width`.
pub(in crate::views) fn table(
    id: &'static str,
    label: &'static str,
    width: f32,
    head: Div,
    rows: impl IntoIterator<Item = AnyElement>,
    page: &PageColors,
) -> Div {
    card(page).overflow_hidden().child(
        div()
            .id(id)
            .w_full()
            .overflow_x_scroll()
            .restrict_scroll_to_axis()
            .child(
                div()
                    .min_w(px(width))
                    .debug_selector(move || format!("{id}-columns"))
                    .child(head)
                    .child(
                        div()
                            .id(label)
                            .role(Role::List)
                            .aria_label(label)
                            .children(rows),
                    ),
            ),
    )
}

pub(in crate::views) fn table_head(page: &PageColors) -> Div {
    div()
        .h(px(38.))
        .px(px(16.))
        .flex()
        .items_center()
        // Masks are square: the head rounds its own corners inside the card's.
        .rounded_t(px(13.))
        .bg(page.thead)
        .text_size(px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(page.mu)
}

/// A table's first column, as wide as the others leave it.
pub(in crate::views) fn wide() -> Div {
    div().flex_1().min_w_0().flex().items_center()
}

/// A table's column `width` px wide.
pub(in crate::views) fn column(width: f32) -> Div {
    div().w(px(width)).flex_none().flex().items_center()
}

/// What a list says when nothing is in it.
pub(in crate::views) fn nothing(
    title: impl Into<SharedString>,
    line: impl Into<SharedString>,
    page: &PageColors,
) -> Stateful<Div> {
    let title = title.into();
    div()
        .id("settings-nothing")
        .role(Role::Label)
        .aria_label(title.clone())
        .px(px(20.))
        .py(px(44.))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(4.))
        .text_center()
        .child(
            div()
                .text_size(px(14.))
                .font_weight(FontWeight::MEDIUM)
                .child(title),
        )
        .child(
            div()
                .text_size(px(13.))
                .text_color(page.mu)
                .child(line.into()),
        )
}

/// A field's frame; the caller adds its icon and input.
pub(in crate::views) fn field_box(page: &PageColors) -> Div {
    div()
        .h(px(36.))
        .px(px(12.))
        .rounded(px(10.))
        .border_1()
        .border_color(page.b2)
        .bg(page.card)
        .flex()
        .items_center()
        .gap(px(9.))
}

/// A dialog's focus: itself, and the stops Tab wraps between.
pub(in crate::views) struct Ends {
    pub(in crate::views) all: FocusHandle,
    pub(in crate::views) first: FocusHandle,
    pub(in crate::views) last: FocusHandle,
}

impl Ends {
    pub(in crate::views) fn new(cx: &mut Context<Workspace>) -> Self {
        Self {
            all: cx.focus_handle(),
            first: cx.focus_handle().tab_stop(true),
            last: cx.focus_handle().tab_stop(true),
        }
    }
}

/// Closes the open menu or dialog.
pub(in crate::views) fn close(
    this: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    if !this.close_confirm(window, cx)
        && !this.close_choice(window, cx)
        && !this.close_file_popup(window, cx)
        && !this.keep_unsaved(window, cx)
        && !this.close_form(window, cx)
        && !this.close_people_popup(window, cx)
        && !this.close_planned_dialog(window, cx)
        && !this.close_starting(window, cx)
        && !this.close_finished(window, cx)
    {
        this.close_chat_popup(window, cx);
    }
}

/// A dialog over the whole window. A press beside it closes it, as Esc does, unless it `stays`.
pub(in crate::views) struct Dialog {
    pub(in crate::views) id: &'static str,
    pub(in crate::views) label: SharedString,
    pub(in crate::views) width: f32,
    /// How far down it starts, as a part of the window's height.
    pub(in crate::views) top: f32,
    /// A press beside it leaves it open, as what is typed or shown in it would be lost.
    pub(in crate::views) stays: bool,
}

impl Dialog {
    pub(in crate::views) fn show(
        self,
        ends: &Ends,
        body: impl IntoElement,
        page: &PageColors,
        window: &Window,
        cx: &mut Context<Workspace>,
    ) -> AnyElement {
        let shown = self.over_page(ends, body, page, window, cx);
        deferred(anchored().position(point(px(0.), px(0.))).child(shown))
            .with_priority(2)
            .into_any_element()
    }

    /// Under the menus, the pickers and the preview that open from it.
    pub(in crate::views) fn show_under(
        self,
        ends: &Ends,
        body: impl IntoElement,
        page: &PageColors,
        window: &Window,
        cx: &mut Context<Workspace>,
    ) -> AnyElement {
        let shown = self.over_page(ends, body, page, window, cx);
        shown.absolute().top_0().left_0().into_any_element()
    }

    fn over_page(
        self,
        ends: &Ends,
        body: impl IntoElement,
        page: &PageColors,
        window: &Window,
        cx: &mut Context<Workspace>,
    ) -> Div {
        let view = window.viewport_size();
        let forward = (ends.all.clone(), ends.first.clone());
        let back = (ends.all.clone(), ends.last.clone());
        let panel = div()
            .id(self.id)
            .key_context("SettingsDialog")
            .role(Role::Dialog)
            .aria_label(self.label)
            .track_focus(&ends.all)
            .on_action(cx.listener(move |_, _: &FocusNext, window, cx| {
                window.focus_next(cx);
                stay_inside(&forward, window, cx);
            }))
            .on_action(cx.listener(move |_, _: &FocusPrevious, window, cx| {
                window.focus_prev(cx);
                stay_inside(&back, window, cx);
            }))
            .occlude()
            .when(!self.stays, |panel| {
                panel.on_mouse_down_out(cx.listener(|this, _, window, cx| close(this, window, cx)))
            })
            .w_full()
            .max_w(px(self.width))
            .max_h(view.height * (1. - self.top) - px(16.))
            .flex()
            .flex_col()
            .rounded(px(16.))
            .bg(page.menu)
            .text_color(page.tx)
            .border_1()
            .border_color(page.b2)
            .shadow(vec![
                BoxShadow::new(px(0.), px(16.), page.pop_sh.into()).blur_radius(px(40.)),
            ])
            .child(body);
        let scrim = div()
            .size_full()
            .bg(page.modal_scrim)
            .px(px(16.))
            .pt(view.height * self.top)
            .flex()
            .justify_center()
            .items_start()
            .child(motion::enter("panel-in", panel, |panel, t| {
                panel.relative().top(px(14.0 * (1.0 - t)))
            }));
        div()
            .w(view.width)
            .h(view.height)
            .occlude()
            .child(motion::overlay_in(self.id, scrim))
    }
}

/// Tab that left the dialog goes to its other end.
pub(in crate::views) fn stay_inside(
    (all, end): &(FocusHandle, FocusHandle),
    window: &mut Window,
    cx: &mut gpui_kit::App,
) {
    if !all.contains_focused(window, cx) || all.is_focused(window) {
        end.focus(window, cx);
    }
}
