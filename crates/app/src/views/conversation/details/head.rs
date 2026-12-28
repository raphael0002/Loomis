//! The top of the panel, which stays while the rest scrolls: where the task is, its title, the way
//! to it, and its status.
use domain::StatusCategory;
use gpui_kit::{
    ClipboardItem, Context, Div, FocusHandle, FontWeight, Role, SharedString, Stateful, div,
    prelude::*,
};

use super::{Details, Workspace, pressable};
use crate::{
    icons::Icon,
    links,
    scale::px,
    theme,
    ui::{self, tokens},
    views::{panel::Property, sidebar::tip},
};

pub(super) fn head(
    this: &mut Workspace,
    details: &Details,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let notification = details.notification;
    let focus = this.sidebar.keyed(&"inbox-title".into(), cx);
    let label = format!("Open {} {}", details.key, details.title);
    let title = pressable("inbox-title", Role::Button, label, &focus, page.seg)
        .mx(px(-7.))
        .px(px(6.))
        .py(px(3.))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.open_notification(notification, window, cx);
        }))
        .child(
            div()
                .text_size(px(15.))
                .line_height(px(21.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(page.tx)
                .line_clamp(3)
                .text_ellipsis()
                .child(details.title.clone()),
        );
    div()
        .flex_none()
        .px(px(16.))
        .py(px(12.))
        .border_b_1()
        .border_color(page.b1)
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(place(this, details, p, cx))
        .child(title)
        .child(status(this, details, p, cx).mt(px(2.)))
        .child(actions(this, details, p, cx).mt(px(4.)))
}

/// The project and the key, which copies itself, and Close.
fn place(
    this: &mut Workspace,
    details: &Details,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let [copy, close] =
        ["inbox-copy", "inbox-aside-close"].map(|id| this.sidebar.keyed(&id.into(), cx));
    let key = details.key.clone();
    let label = format!("Copy task ID {key}");
    let id = pressable("inbox-copy", Role::Button, label, &copy, page.seg)
        .flex_none()
        .h(px(24.))
        .px(px(4.))
        .flex()
        .items_center()
        .font_family(theme::MONO)
        .text_size(px(12.))
        .child(key.clone())
        .on_click(cx.listener(move |this, _, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(key.clone()));
            this.show_toast(format!("{key} copied"), cx);
        }));
    let dot = div().flex_none().size(px(8.)).rounded_full();
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(px(12.5))
        .text_color(page.mu)
        .child(dot.bg(details.colour))
        .child(div().min_w_0().truncate().child(details.project.clone()))
        .child(ui::icon(Icon::Chevron, 11., page.mu))
        .child(tip(id, "Copy task ID"))
        .child(div().flex_1())
        .child(
            icon_button("inbox-aside-close", "Close details", Icon::X, &close, p)
                .size(px(28.))
                .mr(px(-6.))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.put_details_away(window, cx);
                })),
        )
}

fn icon_button(
    id: &'static str,
    label: impl Into<SharedString>,
    glyph: Icon,
    focus: &FocusHandle,
    p: &theme::Palette,
) -> ui::Button {
    ui::icon_button_sized(id, label, glyph, 15., p)
        .debug_selector(move || id.to_owned())
        .track_focus(focus)
}

/// The status in its colours, which opens its picker, and Mark done or Reopen beside it.
fn status(
    this: &mut Workspace,
    details: &Details,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let issue = details.issue;
    let line = div().flex().items_center().gap(px(6.));
    let Some(look) = details.look else {
        return line;
    };
    let (fill, ink) = page.status_pills[look.slot()];
    let label = format!("Status: {}", details.status);
    let mark = theme::status_icon_sized("inbox-status-mark", look, 14., cx).into_any_element();
    let shape = |pill: Stateful<Div>| {
        pill.min_w_0()
            .h(px(30.))
            .px(px(10.))
            .rounded_full()
            .bg(fill)
            .text_color(ink)
            .text_size(px(12.5))
            .font_weight(FontWeight::MEDIUM)
            .flex()
            .items_center()
            .gap(px(6.))
            .child(mark)
            .child(div().min_w_0().truncate().child(details.status.clone()))
    };
    if !details.may.edit {
        let pill = div().id("inbox-property-Status").role(Role::Label);
        return line.child(shape(pill.aria_label(label)));
    }
    let [open, done] =
        ["inbox-property-Status", "inbox-done"].map(|id| this.sidebar.keyed(&id.into(), cx));
    let pill = pressable(
        "inbox-property-Status",
        Role::Button,
        label,
        &open,
        fill.opacity(0.7),
    );
    let pill = shape(pill)
        .child(ui::icon(Icon::ChevronDown, 12., ink))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.open_picker_on(vec![issue], Property::Status, window, cx);
        }));
    let (word, glyph) = match look.category {
        StatusCategory::Done => ("Reopen", None),
        // A canceled task is not finished by one press.
        StatusCategory::Canceled => return line.child(pill),
        _ => ("Mark done", Some(Icon::MarkDone)),
    };
    let words = div()
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(px(12.5))
        .children(glyph.map(|glyph| ui::icon(glyph, 12., page.tx2)))
        .child(word);
    let done = ui::outlined("inbox-done", word, &done, p)
        .h(px(30.))
        .px(px(12.))
        .rounded_full()
        .border_color(page.b2)
        .bg(page.card)
        .on_click(cx.listener(move |this, _, _, cx| this.toggle_done_of(issue, cx)))
        .child(words);
    line.child(pill).child(done)
}

/// Open task, then what else can be done with the notification from here.
fn actions(
    this: &mut Workspace,
    details: &Details,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let (notification, key) = (details.notification, details.key.clone());
    let [open, link, mark] =
        ["inbox-task", "inbox-link", "inbox-mark"].map(|id| this.sidebar.keyed(&id.into(), cx));
    let (mark_label, mark_icon) = if details.read {
        ("Mark unread, U", Icon::Bell)
    } else {
        ("Mark read, U", Icon::ReadAll)
    };
    let icon = |id, label, glyph, focus: &FocusHandle| {
        icon_button(id, label, glyph, focus, p)
            .size(px(32.))
            .rounded(px(9.))
            .border_1()
            .border_color(page.b2)
            .bg(page.card)
    };
    let open = ui::primary("inbox-task", "Open task, Enter", &open, p)
        .h(px(32.))
        .flex_1()
        .rounded(px(9.))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.open_notification(notification, window, cx);
        }))
        .child(ui::words("Open task"));
    let link = icon("inbox-link", "Copy link", Icon::Link, &link).on_click(cx.listener(
        move |this, _, _, cx| {
            let link = links::task(this.engine.workspace(), &key);
            cx.write_to_clipboard(ClipboardItem::new_string(link));
            this.show_toast(format!("Link to {key} copied"), cx);
        },
    ));
    let mark = icon("inbox-mark", mark_label, mark_icon, &mark)
        .on_click(cx.listener(move |this, _, _, cx| this.flip_read(notification, cx)));
    div().flex().gap(px(6.)).child(open).child(link).child(mark)
}
