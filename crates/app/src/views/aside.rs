//! What the panels beside a conversation share, a task's details and a channel's: a head that
//! stays, parts that fold, rows to press, and a body that scrolls on its own.
use std::{cell::RefCell, collections::HashSet, rc::Rc};

use gpui_kit::{
    AnyElement, Context, Div, FocusHandle, FontWeight, Pixels, Rgba, Role, ScrollHandle,
    SharedString, Stateful, canvas,
    component::scroll::{Scrollbar, ScrollbarMode},
    div, fill, linear_color_stop, linear_gradient, point,
    prelude::*,
    transparent_black,
};

use super::{Workspace, chat};
use crate::{
    icons::Icon,
    motion,
    scale::px,
    spots, theme,
    ui::{self, tokens},
};

/// The soft edge over what is still below.
const EDGE: f32 = 28.;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Panel {
    Task,
    Chat,
}

impl Panel {
    const fn prefix(self) -> &'static str {
        match self {
            Self::Task => "inbox",
            Self::Chat => "chat",
        }
    }
}

/// A part that folds: whose it is, and its name.
pub(super) type Fold = (Panel, &'static str);

/// What a panel keeps between draws.
pub(super) struct Kept {
    scroll: ScrollHandle,
    body: FocusHandle,
    /// The parts shown at full length.
    whole: HashSet<&'static str>,
    /// The control last brought into view.
    followed: Rc<RefCell<Option<FocusHandle>>>,
}

impl Kept {
    pub(super) fn new(cx: &mut Context<Workspace>) -> Self {
        Self {
            scroll: ScrollHandle::new(),
            body: cx.focus_handle(),
            whole: HashSet::new(),
            followed: Rc::default(),
        }
    }

    /// At its top, with nothing opened up.
    pub(super) fn start_over(&mut self) {
        self.scroll.set_offset(point(Pixels::ZERO, Pixels::ZERO));
        self.whole.clear();
    }

    pub(super) const fn scroll(&self) -> &ScrollHandle {
        &self.scroll
    }

    /// `rows` under the head, with a scrollbar and a soft edge in `colour`.
    pub(super) fn scrolled(
        &self,
        id: &'static str,
        rows: impl IntoIterator<Item = AnyElement>,
        colour: Rgba,
    ) -> Div {
        let (scroll, body) = (self.scroll.clone(), self.body.clone());
        let list = div()
            .id(id)
            .debug_selector(move || id.to_owned())
            .size_full()
            .track_focus(&body)
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .pb(px(12.))
            // The line of the first part lies under that of the head.
            .child(div().mt(px(-1.)).flex().flex_col().children(rows));
        // The scrollbar draws nothing while all of it fits.
        let bar = Scrollbar::vertical(&scroll).mode(ScrollbarMode::Always);
        div()
            .flex_1()
            .min_h_0()
            .relative()
            .child(list)
            .child(edge(scroll, body, Rc::clone(&self.followed), colour))
            .child(bar)
    }
}

/// The top of a panel, which stays while the rest scrolls.
pub(super) fn head(page: &tokens::PageColors) -> Div {
    div()
        .flex_none()
        .px(px(16.))
        .py(px(12.))
        .border_b_1()
        .border_color(page.b1)
        .flex()
        .flex_col()
        .gap(px(6.))
}

/// The size and weight of what a panel is about.
pub(super) fn title(text: impl Into<SharedString>, page: &tokens::PageColors) -> Div {
    div()
        .text_size(px(15.))
        .line_height(px(21.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(page.tx)
        .line_clamp(3)
        .text_ellipsis()
        .child(text.into())
}

pub(super) fn icon_button(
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

/// Someone's face, their name and a line under it.
pub(super) fn faced(
    row: Stateful<Div>,
    face: Div,
    (name, line): (String, String),
    page: &tokens::PageColors,
) -> Stateful<Div> {
    let name = div()
        .truncate()
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(page.tx)
        .child(name);
    row.px(px(7.))
        .py(px(5.))
        .flex()
        .items_center()
        .gap(px(10.))
        .text_size(px(12.))
        .text_color(page.mu)
        .child(face)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(name)
                .child(div().truncate().child(line)),
        )
}

/// Whether `which` shows at full length.
pub(super) fn is_whole(this: &Workspace, (panel, name): Fold) -> bool {
    kept(this, panel).is_some_and(|kept| kept.whole.contains(name))
}

fn kept(this: &Workspace, panel: Panel) -> Option<&Kept> {
    match panel {
        Panel::Task => this.inbox.as_ref().map(|inbox| &inbox.aside.kept),
        Panel::Chat => this.chat.as_ref().map(chat::Chat::details_kept),
    }
}

/// Shows `which` at full length, and back. `count` is how many there are in all.
pub(super) fn show_more(
    this: &mut Workspace,
    (panel, name): Fold,
    count: Option<usize>,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let text = match (is_whole(this, (panel, name)), count) {
        (true, _) => "Show less".to_owned(),
        (false, Some(count)) => format!("Show all {count}"),
        (false, None) => "Show more".to_owned(),
    };
    let id = format!("{}-more-{name}", panel.prefix());
    let button = quiet_button(this, id, text, None, p, cx);
    let button = button.on_click(cx.listener(move |this, _, _, cx| {
        let kept = match panel {
            Panel::Task => this.inbox.as_mut().map(|inbox| &mut inbox.aside.kept),
            Panel::Chat => this.chat.as_mut().map(chat::Chat::details_kept_mut),
        };
        if let Some(kept) = kept
            && !kept.whole.remove(name)
        {
            kept.whole.insert(name);
        }
        cx.notify();
    }));
    div().flex().child(button).into_any_element()
}

/// What lies over the end of the scrolled part: a soft edge while more is below. It is laid out
/// after the rows, so it also brings the control the keyboard went to into view.
fn edge(
    scroll: ScrollHandle,
    body: FocusHandle,
    followed: Rc<RefCell<Option<FocusHandle>>>,
    colour: Rgba,
) -> impl IntoElement {
    let below = scroll.clone();
    canvas(
        move |_, window, cx| {
            let focused = window.focused(cx);
            if *followed.borrow() == focused {
                return;
            }
            let inside = body.contains_focused(window, cx) && window.last_input_was_keyboard();
            let at = focused.as_ref().filter(|_| inside).and_then(spots::held);
            *followed.borrow_mut() = focused;
            let Some(at) = at else {
                return;
            };
            let view = scroll.bounds();
            let up = (view.top() + px(8.) - at.top()).max(Pixels::ZERO);
            let down = (at.bottom() + px(EDGE) - view.bottom()).max(Pixels::ZERO);
            if up > Pixels::ZERO || down > Pixels::ZERO {
                let (now, most) = (scroll.offset(), scroll.max_offset().y);
                let y = (now.y + up - down).clamp(-most, Pixels::ZERO);
                scroll.set_offset(point(now.x, y));
                window.request_animation_frame();
            }
        },
        move |bounds, (), window, _| {
            if below.offset().y > px(1.) - below.max_offset().y {
                let fade = linear_gradient(
                    180.,
                    linear_color_stop(colour.opacity(0.), 0.),
                    linear_color_stop(colour, 1.),
                );
                window.paint_quad(fill(bounds, fade));
            }
        },
    )
    .absolute()
    .bottom_0()
    .left_0()
    .right_0()
    .h(px(EDGE))
}

/// Something to press: `hov` under the pointer, fainter while pressed, ringed for the keyboard.
/// A popup it opens stands under it.
pub(super) fn pressable(
    id: impl Into<SharedString>,
    role: Role,
    label: impl Into<SharedString>,
    focus: &FocusHandle,
    hov: Rgba,
) -> Stateful<Div> {
    let id = id.into();
    let selector = id.to_string();
    div()
        .id(id)
        .debug_selector(move || selector)
        .role(role)
        .aria_label(label)
        .track_focus(focus)
        .relative()
        .rounded(px(8.))
        .border_1()
        .border_color(transparent_black())
        .cursor_pointer()
        .hover(move |row| row.bg(hov))
        .active(|row| row.opacity(tokens::PRESSED))
        .focus_visible(|row| row.border_color(tokens::FOCUS_RING))
        .child(spots::spot(Some(focus)))
}

/// One part under a hairline: its name, which folds it, a figure at its end, a button of its own
/// (`extra`), and what is in it.
pub(super) fn part(
    this: &mut Workspace,
    which: Fold,
    (figure, extra): (Option<String>, Option<AnyElement>),
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
    body: impl FnOnce(&mut Workspace, &mut Context<Workspace>) -> AnyElement,
) -> AnyElement {
    let page = tokens::page(p.mode);
    let (panel, name) = which;
    let open = !this.details_folded.contains(&which);
    let id = SharedString::from(format!("{}-part-{name}", panel.prefix()));
    let turn = SharedString::from(format!("{id}-turn"));
    let focus = this.sidebar.keyed(&id, cx);
    let label = match &figure {
        Some(figure) => format!("{name}, {figure}"),
        None => name.to_owned(),
    };
    let figure = figure.map(|figure| {
        div()
            .flex_none()
            .font_features(theme::tabular())
            .text_size(px(12.))
            .text_color(page.mu)
            .child(figure)
    });
    let words = div()
        .min_w_0()
        .truncate()
        .text_size(px(12.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(page.tx)
        .child(name);
    let title = pressable(id, Role::Button, label, &focus, page.seg)
        .aria_expanded(open)
        .flex_1()
        .min_w_0()
        .h(px(28.))
        .px(px(7.))
        .flex()
        .items_center()
        .gap(px(4.))
        .on_click(cx.listener(move |this, _, _, cx| {
            if !this.details_folded.remove(&which) {
                this.details_folded.insert(which);
            }
            cx.notify();
        }))
        .child(words)
        .child(motion::fold(turn, open, 12., page.mu))
        .child(div().flex_1())
        .children(figure);
    let head = div().flex().items_center().gap(px(2.)).child(title);
    let body = open.then(|| body(this, cx));
    div()
        .flex_none()
        .mx(px(8.))
        .py(px(8.))
        .border_t_1()
        .border_color(page.b1)
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(head.children(extra))
        .children(body)
        .into_any_element()
}

/// A quiet button among the rows: "Show more", "Add sub-task".
pub(super) fn quiet_button(
    this: &mut Workspace,
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    glyph: Option<Icon>,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let (id, label) = (id.into(), label.into());
    let focus = this.sidebar.keyed(&id, cx);
    pressable(id, Role::Button, label.clone(), &focus, page.seg)
        .h(px(28.))
        .px(px(7.))
        .flex()
        .items_center()
        .gap(px(9.))
        .text_size(px(12.5))
        .text_color(page.mu)
        .children(glyph.map(|glyph| ui::icon(glyph, 13., page.mu)))
        .child(label)
}
