//! Controls in the reference's style (docs/milestones/UX-01.md), shared by every screen so they
//! look and behave the same everywhere. Each returns an element the caller finishes: an id, a
//! handler, focus.
pub(crate) mod tokens;

use crate::scale::px;
use gpui_kit::{
    AnimationExt, AnyElement, Bounds, BoxShadow, Div, ElementId, FocusHandle, FontWeight, LineCap,
    PathBuilder, PathStyle, Pixels, Point, Rgba, Role, SharedString, Stateful, StrokeOptions, Svg,
    Window, div, hsla, point, prelude::*, relative, svg,
};

pub(crate) use gpui_kit::component::button::Button;
use gpui_kit::component::{Sizable, button::ButtonVariants};

use crate::{
    icons::Icon,
    motion,
    theme::{self, Palette},
};

/// The 13 px text of a button: the kit's own button draws 12, 14 or 16 px whatever it is told.
pub(crate) fn words(text: impl Into<SharedString>) -> Div {
    div().text_size(px(13.)).child(text.into())
}

/// A button named by its text, which is drawn at 13 px.
pub(crate) fn text_button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    let label = label.into();
    Button::new(id)
        .accessibility_label(label.clone())
        .child(words(label).min_w_0().truncate())
}

/// An icon, tinted.
pub(crate) fn icon(icon: Icon, size: f32, color: Rgba) -> Svg {
    svg()
        .path(icon.path())
        .size(px(size))
        .flex_none()
        .text_color(color)
}

/// A 30 px square button holding one 16 px `tx3` icon (`.ib`); its label is its accessible name
/// and tooltip.
pub(crate) fn icon_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    glyph: Icon,
    p: &Palette,
) -> Button {
    icon_button_sized(id, label, glyph, 16., p)
}

/// An icon button whose glyph is `size` px, for the places the design draws it smaller.
pub(crate) fn icon_button_sized(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    glyph: Icon,
    size: f32,
    p: &Palette,
) -> Button {
    let ink = tokens::page(p.mode).tx3;
    let label = label.into();
    Button::new(id)
        .ghost()
        .accessibility_label(label.clone())
        .tooltip(label)
        .flex_none()
        .size(px(30.))
        // The kit pads a button with children as if it held a label; an icon alone fills it.
        .px_0()
        .rounded(px(8.))
        .child(icon(glyph, size, ink))
}

/// A full-size fill that eases in under the pointer: put it first in a `relative()` control,
/// which keeps its own id, handlers and content. `id` must be unique among its siblings.
pub(crate) fn hover_fill(
    id: impl Into<ElementId>,
    radius: f32,
    from: Rgba,
    to: Rgba,
) -> motion::Hover<Div> {
    motion::hover_bg(
        id,
        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom_0()
            .rounded(px(radius)),
        from,
        to,
    )
}

/// A key cap, as in "Ctrl K".
pub(crate) fn kbd(key: impl Into<SharedString>, p: &Palette) -> Div {
    div()
        .flex_none()
        .min_w(px(18.))
        .h(px(18.))
        .px(px(4.))
        .rounded(px(5.))
        .bg(p.key)
        .border_1()
        .border_color(p.border_strong)
        .text_color(p.text_muted)
        .font_family(theme::MONO)
        .text_size(px(10.5))
        .flex()
        .items_center()
        .justify_center()
        .child(key.into())
}

/// A count pill, as on Inbox (red) and My tasks (grey).
pub(crate) fn badge(text: impl Into<SharedString>, bg: Rgba, fg: Rgba) -> Div {
    div()
        .flex_none()
        .min_w(px(18.))
        .h(px(18.))
        .px(px(5.))
        .rounded(px(9.))
        .bg(bg)
        .text_color(fg)
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .flex()
        .items_center()
        .justify_center()
        .child(text.into())
}

/// A number in the mono face, as beside a project in the sidebar.
pub(crate) fn count(n: usize, p: &Palette) -> Div {
    div()
        .flex_none()
        .font_family(theme::MONO)
        .text_size(px(11.))
        .text_color(p.text_faint)
        .child(n.to_string())
}

/// A round avatar with `name`'s initials; `online` adds the green presence dot.
pub(crate) fn avatar(name: &str, size: f32, online: bool, p: &Palette) -> Div {
    div()
        .relative()
        .flex_none()
        .size(px(size))
        .rounded_full()
        .bg(p.avatar)
        .text_color(p.avatar_text)
        .text_size(px(11.5))
        .font_weight(FontWeight::SEMIBOLD)
        .flex()
        .items_center()
        .justify_center()
        .child(theme::initials(name))
        .when(online, |avatar| {
            avatar.child(
                div()
                    .absolute()
                    .right(px(-1.))
                    .bottom(px(-1.))
                    .size(px(9.))
                    .rounded_full()
                    .bg(theme::LIVE)
                    .border_2()
                    .border_color(p.canvas),
            )
        })
}

/// A 36 px outlined button. The caller adds the text and the click.
pub(crate) fn outlined(
    id: &'static str,
    label: &'static str,
    focus: &FocusHandle,
    p: &Palette,
) -> Button {
    let button = Button::new(id)
        .debug_selector(move || id.to_owned())
        .outline()
        .accessibility_label(label)
        .track_focus(focus)
        .flex_none()
        .h(px(36.))
        .rounded(px(9.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.text);
    in_step(button, p.surface)
}

/// The kit fills its buttons from one theme for the whole window: while that changes, this one
/// takes the `fill` that goes with its own text.
fn in_step(button: Button, fill: Rgba) -> Button {
    match theme::wave::shade() {
        Some(_) => button.bg(fill),
        None => button,
    }
}

/// A thin track with coloured parts and, optionally, a marker (today on the schedule). Each
/// part eases to its new share; the caller's ids (a figure's name, a row's) keep the springs
/// apart.
pub(crate) fn meter(parts: &[(f32, Rgba)], p: &Palette) -> Div {
    meter_marked(parts, &[], p)
}

/// A meter with any number of ticks: milestones on the schedule, today's plan on the budget.
pub(crate) fn meter_marked(parts: &[(f32, Rgba)], ticks: &[(f32, Rgba)], p: &Palette) -> Div {
    div()
        .relative()
        .h(px(5.))
        // The parts sit 2 px apart and the track clips what the gaps push past its end, as the
        // design's `overflow: hidden` does; ticks stand outside it.
        .child(
            div()
                .size_full()
                .rounded(px(3.))
                .overflow_hidden()
                .bg(tokens::page(p.mode).track)
                .flex()
                .gap(px(2.))
                .children(
            parts
                .iter()
                .filter(|(share, _)| *share > 0.)
                .enumerate()
                .map(|(at, (share, color))| {
                    let share = share.min(1.);
                    let color = *color;
                    div().h_full().rounded(px(3.)).bg(color).with_spring(
                        ("meter-part", at),
                        gpui_kit::SpringAnimation::new(motion::METER_SPRING)
                            .to(share)
                            .from(share)
                            .with_epsilon(0.001),
                        move |el, value| el.w(relative(value)),
                    )
                }),),
        )
        .children(ticks.iter().map(|&(at, color)| {
            div()
                .absolute()
                .top(px(-3.))
                .left(relative(at.clamp(0., 1.)))
                .w(px(2.))
                .h(px(11.))
                .rounded(px(1.))
                .bg(color)
        }))
}

/// One figure: its name and detail, the value, and its bar.
pub(crate) fn figure(
    name: &'static str,
    value: String,
    detail: Option<String>,
    track: Div,
    p: &Palette,
) -> Stateful<Div> {
    figure_in(name, value, detail, tokens::page(p.mode).mu, track, p)
}

/// A figure whose detail takes `tint`, as the forecast's "to spare" does.
pub(crate) fn figure_in(
    name: &'static str,
    value: String,
    detail: Option<String>,
    tint: Rgba,
    track: Div,
    p: &Palette,
) -> Stateful<Div> {
    let label = match &detail {
        Some(detail) => format!("{name}, {value}, {detail}"),
        None => format!("{name}, {value}"),
    };
    div()
        .id(name)
        .role(Role::Group)
        .aria_label(label)
        .flex_1()
        .min_w(px(190.))
        .ml(px(-1.))
        .mt(px(-1.))
        .border_l_1()
        .border_t_1()
        .border_color(tokens::page(p.mode).b1)
        .flex()
        .flex_col()
        .gap(px(8.))
        .px(px(16.))
        .py(px(12.))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .h(px(17.))
                .text_size(px(12.5))
                .text_color(tokens::page(p.mode).mu)
                .child(div().flex_none().child(name))
                .children(detail.map(|detail| {
                    div()
                        .min_w_0()
                        .truncate()
                        .font_family(theme::MONO)
                        .text_size(px(12.))
                        .text_color(tint)
                        .child(detail)
                })),
        )
        .child(
            div()
                .truncate()
                .text_size(px(20.))
                .font_weight(FontWeight::SEMIBOLD)
                .font_features(theme::tabular())
                .child(value),
        )
        .child(track)
}

#[expect(
    clippy::cast_precision_loss,
    reason = "issue counts and permille are far below f32's exact range"
)]
pub(crate) fn share(part: i64, whole: i64) -> f32 {
    if whole <= 0 {
        0.
    } else {
        part as f32 / whole as f32
    }
}

/// `n` of `d` as a fraction from 0 to 1, in whole thousandths; for drawing only.
pub(crate) fn frac(n: i64, d: i64) -> f32 {
    if d <= 0 {
        return 0.;
    }
    let thousandths = i128::from(n).clamp(0, i128::from(d)) * 1000 / i128::from(d);
    f32::from(u16::try_from(thousandths).unwrap_or(1000)) / 1000.
}

/// Where a point given in fractions of `bounds`, from its bottom left, is drawn.
pub(crate) fn plot_at(bounds: Bounds<Pixels>, (x, y): (f32, f32)) -> Point<Pixels> {
    point(
        bounds.origin.x + bounds.size.width * x,
        bounds.origin.y + bounds.size.height * (1. - y),
    )
}

/// The last children of a rounded, clipped frame. Clipping is square in GPUI, so a filled row or
/// tile at a corner would show past the curve: these cover it with `outside`, what is behind the
/// frame, and draw the frame's `edge` round the curve again. The frame clips what is beyond it.
pub(crate) fn corners(radius: f32, edge: Rgba, outside: Rgba) -> [Div; 2] {
    // While the theme changes, the page behind has no one colour to match.
    let outside = match theme::wave::shade() {
        Some(_) => outside.opacity(0.),
        None => outside,
    };
    let ring = |out: f32, width: f32, round: f32, ink: Rgba| {
        div()
            .absolute()
            .top(px(-out))
            .left(px(-out))
            .right(px(-out))
            .bottom(px(-out))
            .border(px(width))
            .border_color(ink)
            .rounded(px(round))
    };
    [
        ring(1. + radius, radius, 2. * radius, outside),
        ring(1., 1., radius, edge),
    ]
}

/// Figures side by side in one rounded frame, hairlines between them; they wrap when narrow.
pub(crate) fn strip(id: &'static str, p: &Palette) -> Stateful<Div> {
    div()
        .id(id)
        .rounded(px(14.))
        .border_1()
        .border_color(tokens::page(p.mode).b1)
        // Clipping hides the figures' outer hairlines under this border, also when they wrap.
        .overflow_hidden()
        .bg(p.card)
        .flex()
        .flex_wrap()
}

/// `figures` in a [`strip`]: all in one row, two by two in a narrower page, then one by one.
/// An odd number has no pairs to keep even, so those only wrap.
pub(crate) fn two_by_two(strip: Stateful<Div>, figures: Vec<Stateful<Div>>) -> Stateful<Div> {
    if figures.len() % 2 == 1 {
        return strip.children(figures);
    }
    let mut figures = figures.into_iter();
    strip.children(std::iter::from_fn(move || {
        let first = figures.next()?;
        Some(
            div()
                .flex_basis(px(400.))
                .flex_grow(1.)
                .min_w_0()
                .flex()
                .flex_wrap()
                .child(first)
                .children(figures.next()),
        )
    }))
}

/// A 36 px `pri` button, 10 px round (`Main.dc.html:105`): the screen's one main action. The
/// caller adds the icon and text.
pub(crate) fn primary(
    id: &'static str,
    label: &'static str,
    focus: &FocusHandle,
    p: &Palette,
) -> Button {
    let button = Button::new(id)
        .debug_selector(move || id.to_owned())
        .primary()
        .accessibility_label(label)
        .track_focus(focus)
        .flex_none()
        .h(px(36.))
        .px(px(14.))
        .rounded(px(10.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.on_primary);
    in_step(button, p.primary)
}

/// A 34 px button, 9 px round (`Main.dc.html:269, 296-297`): `pri` when `main`, else outlined.
/// The caller adds the icon and text.
pub(crate) fn sheet_button(
    id: &'static str,
    label: &'static str,
    main: bool,
    p: &Palette,
) -> Button {
    let button = Button::new(id)
        .debug_selector(move || id.to_owned())
        .accessibility_label(label)
        .flex_none()
        .h(px(34.))
        .px(px(12.))
        .rounded(px(9.))
        .font_weight(FontWeight::MEDIUM);
    if main {
        in_step(button.primary().text_color(p.on_primary), p.primary)
    } else {
        button.outline()
    }
}

/// The design's `sh`: cards and outlined buttons at rest (`0 1px 2px`, none in dark).
pub(crate) fn resting(p: &Palette) -> Vec<BoxShadow> {
    let colour = tokens::page(p.mode).sh;
    if colour.a == 0. {
        return Vec::new();
    }
    vec![BoxShadow::new(px(0.), px(1.), colour.into()).blur_radius(px(2.))]
}

/// Where a ring is drawn: the radius of its centre line, its width, and whether arcs end round.
#[derive(Clone, Copy)]
pub(crate) struct Band {
    pub(crate) radius: f32,
    pub(crate) width: f32,
    pub(crate) round: bool,
}

/// A ring centred in `bounds`: the track, then each share as an arc clockwise from the top.
pub(crate) fn ring(
    arcs: &[(f32, Rgba)],
    track: Rgba,
    band: Band,
    bounds: Bounds<Pixels>,
    window: &mut Window,
) {
    let centre = bounds.center();
    arc(
        centre,
        Band {
            round: false,
            ..band
        },
        (0., 1.),
        track,
        window,
    );
    let mut from = 0.;
    for (share, colour) in arcs {
        let to = (from + share).min(1.);
        if to > from {
            let round = band.round && to - from < 1.;
            arc(centre, Band { round, ..band }, (from, to), *colour, window);
        }
        from = to;
    }
}

/// One arc of a ring around `centre`, from `from` to `to` of a turn clockwise from the top.
pub(crate) fn arc(
    centre: Point<Pixels>,
    band: Band,
    (from, to): (f32, f32),
    colour: Rgba,
    window: &mut Window,
) {
    let radius = f32::from(px(band.radius));
    let at = |turn: f32| {
        let angle = turn * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
        point(
            centre.x + gpui_kit::px(radius * angle.cos()),
            centre.y + gpui_kit::px(radius * angle.sin()),
        )
    };
    // A whole circle as one arc draws nothing; two halves do.
    let middle = f32::midpoint(from, to);
    let mut path =
        PathBuilder::stroke(px(band.width)).with_style(PathStyle::Stroke(StrokeOptions {
            line_width: f32::from(px(band.width)),
            line_cap: if band.round {
                LineCap::Round
            } else {
                LineCap::Butt
            },
            ..StrokeOptions::default()
        }));
    path.move_to(at(from));
    for end in [middle, to] {
        path.arc_to(
            point(gpui_kit::px(radius), gpui_kit::px(radius)),
            gpui_kit::px(0.),
            false,
            true,
            at(end),
        );
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, colour);
    }
}

/// `shH`: a hovered card's shadow, `0 6px 16px` light and `0 8px 20px` dark (`Main.dc.html:15-16`).
pub(crate) fn hovered(p: &Palette) -> Vec<BoxShadow> {
    let (y, blur) = match p.mode {
        theme::Mode::Light => (6., 16.),
        theme::Mode::Dark => (8., 20.),
    };
    let colour = tokens::page(p.mode).sh_h;
    vec![BoxShadow::new(px(0.), px(y), colour.into()).blur_radius(px(blur))]
}

/// The reference's floating-layer shadow: `0 16px 40px`, darker on the dark theme.
pub(crate) fn lifted(p: &Palette) -> Vec<BoxShadow> {
    let alpha = match p.mode {
        theme::Mode::Light => 0.14,
        theme::Mode::Dark => 0.55,
    };
    vec![BoxShadow::new(px(0.), px(16.), hsla(0., 0., 0., alpha)).blur_radius(px(40.))]
}

/// `lifted` on its way up: none at `t` = 0, all of it at 1.
pub(crate) fn lifting(p: &Palette, t: f32) -> Vec<BoxShadow> {
    let mut shadows = lifted(p);
    for shadow in &mut shadows {
        shadow.color = shadow.color.opacity(t);
        shadow.offset.y *= t;
        shadow.blur_radius *= t;
    }
    shadows
}

/// The bar of picked tasks: how many, the actions and the button that clears the pick. `ids` name
/// the bar and its count. The caller adds its shadow.
pub(crate) fn bulk_bar(
    ids: (&'static str, &'static str),
    count: usize,
    actions: impl IntoIterator<Item = Div>,
    clear: impl IntoElement,
    page: &tokens::PageColors,
) -> Stateful<Div> {
    let text = SharedString::from(format!("{count} selected"));
    div()
        .id(ids.0)
        .role(Role::Toolbar)
        .aria_label("Selected tasks")
        .occlude()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(4.))
        .py(px(6.))
        .pr(px(6.))
        .pl(px(14.))
        .rounded(px(14.))
        .bg(page.card)
        .border_1()
        .border_color(page.b2)
        .child(
            div()
                .id(ids.1)
                .role(Role::Status)
                .aria_label(text.clone())
                .pr(px(8.))
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(page.tx)
                .whitespace_nowrap()
                .child(text),
        )
        .children(actions)
        .child(clear)
}

/// Floats a bulk bar over the page's foot.
pub(crate) fn over_foot(bar: impl IntoElement) -> Div {
    div()
        .absolute()
        .bottom(px(24.))
        .left(px(16.))
        .right(px(16.))
        .flex()
        .justify_center()
        .child(bar)
}

/// A floating box: palette, pickers, toasts and dialogs.
pub(crate) fn popover(p: &Palette) -> Div {
    div()
        .rounded(px(12.))
        .bg(p.popover)
        .border_1()
        .border_color(p.border_strong)
        .shadow(lifted(p))
}

/// A small form button, kept out of Tab order: its key already works from the field.
pub(crate) fn form_button(id: &'static str, label: &'static str, main: bool) -> Button {
    let button = text_button(id, label)
        .debug_selector(move || id.to_owned())
        .small()
        .tab_stop(false);
    if main {
        button.primary()
    } else {
        button.outline()
    }
}

/// A modal dialog over the dimmed window, near the top so it does not jump as it grows. The
/// panel is `dialog`'s; the scrim takes every click outside it.
pub(crate) fn scrim(panel: impl IntoElement) -> Div {
    div()
        .absolute()
        .inset_0()
        .flex()
        .flex_col()
        .items_center()
        .pt(px(96.))
        .px(px(16.))
        .bg(hsla(0., 0., 0., 0.5))
        .occlude()
        .child(panel)
}

/// A dialog's panel with its title; the caller adds the key context, fields and footer.
pub(crate) fn dialog(
    id: &'static str,
    title: &'static str,
    width: f32,
    p: &Palette,
) -> Stateful<Div> {
    popover(p)
        .id(id)
        .role(Role::Dialog)
        .aria_label(title)
        .w(px(width))
        .max_w_full()
        .p(px(20.))
        .flex()
        .flex_col()
        .gap(px(14.))
        .child(
            div()
                .text_size(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
}

/// A labelled form control: the label above, as in the reference.
pub(crate) fn field(label: &'static str, control: impl IntoElement, p: &Palette) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(
            div()
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.text_muted)
                .child(label),
        )
        .child(control)
}

/// What is wrong with the field above, read out as an alert.
pub(crate) fn field_error(
    id: &'static str,
    text: impl Into<SharedString>,
    p: &Palette,
) -> Stateful<Div> {
    let text = text.into();
    div()
        .id(id)
        .role(Role::Alert)
        .aria_label(text.clone())
        .mt(px(-8.))
        .text_size(px(12.))
        .text_color(p.danger)
        .child(text)
}

/// A dialog's last row: `extra` on the left (a switch, a hint), then Cancel and the main action.
pub(crate) fn dialog_footer(extra: Option<AnyElement>, cancel: Button, main: Button) -> Div {
    div()
        .pt(px(4.))
        .flex()
        .items_center()
        .gap(px(8.))
        .child(div().flex_1().children(extra))
        .child(cancel)
        .child(main)
}

/// A dialog's Cancel: Esc does the same.
pub(crate) fn cancel_button(id: &'static str, focus: &FocusHandle) -> Button {
    text_button(id, "Cancel")
        .debug_selector(move || id.to_owned())
        .outline()
        .track_focus(focus)
        .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::views::Dismiss), cx))
}

/// A dialog's main action: Ctrl+Enter, and Enter in a one-line field, do the same.
pub(crate) fn main_button(
    id: &'static str,
    label: impl Into<SharedString>,
    focus: &FocusHandle,
) -> Button {
    text_button(id, label)
        .debug_selector(move || id.to_owned())
        .primary()
        .track_focus(focus)
}

/// A button that runs a workspace action, as its key does; the tooltip names the key.
pub(crate) fn action_button(
    id: &'static str,
    label: &'static str,
    key: &'static str,
    action: impl gpui_kit::Action,
) -> Button {
    text_button(id, label)
        .debug_selector(move || id.to_owned())
        .outline()
        .small()
        .tooltip(format!("{label}, {key}"))
        .on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
}

/// A row's button: focuses the row first, so an action that works on "the focused row" works on
/// this one, then runs it.
pub(crate) fn row_action_button(
    id: impl Into<ElementId>,
    selector: &'static str,
    label: &'static str,
    row: &FocusHandle,
    action: impl gpui_kit::Action,
) -> Button {
    let row = row.clone();
    text_button(id, label)
        .debug_selector(move || selector.to_owned())
        .ghost()
        .small()
        .tab_stop(false)
        .on_click(move |_, window, cx| {
            // Not a click on the row as well.
            cx.stop_propagation();
            row.focus(window, cx);
            window.dispatch_action(action.boxed_clone(), cx);
        })
}

/// "Workspace › Website relaunch › Backlog": 13 px muted parts with chevrons between, the page
/// last in `tx2` (`Backlog.dc.html:48`).
pub(crate) fn breadcrumb(
    id: &'static str,
    parts: impl IntoIterator<Item = SharedString>,
    current: impl Into<SharedString>,
    page: &tokens::PageColors,
) -> Stateful<Div> {
    let mu = page.mu;
    div()
        .id(id)
        .role(Role::Navigation)
        .aria_label("Breadcrumb")
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(px(13.))
        .line_height(px(17.))
        .text_color(mu)
        .children(
            parts
                .into_iter()
                .flat_map(|part| [div().child(part), div().child(icon(Icon::Chevron, 12., mu))]),
        )
        .child(div().text_color(page.tx2).child(current.into()))
}

/// One cell of a v3 stat strip (`Reports.dc.html:103-105`): the name with a detail in its ink at
/// the end, the figure, and its bar. As [`figure_in`], but every number is in the text face.
pub(crate) fn stat(
    name: impl Into<SharedString>,
    value: String,
    detail: (String, Rgba),
    track: Div,
    p: &Palette,
) -> Stateful<Div> {
    stat_cell(name.into(), value, detail, None, p).child(track)
}

/// The same cell with where its figure came from beside it, in the place of the bar.
pub(crate) fn stat_trend(
    name: impl Into<SharedString>,
    value: String,
    detail: (String, Rgba),
    trend: Option<AnyElement>,
    p: &Palette,
) -> Stateful<Div> {
    stat_cell(name.into(), value, detail, trend, p)
}

fn stat_cell(
    name: SharedString,
    value: String,
    (detail, ink): (String, Rgba),
    trend: Option<AnyElement>,
    p: &Palette,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    div()
        .id(name.clone())
        .role(Role::Group)
        .aria_label(SharedString::from(format!("{name}, {value}, {detail}")))
        .flex_1()
        .min_w(px(190.))
        .ml(px(-1.))
        .mt(px(-1.))
        .border_l_1()
        .border_t_1()
        .border_color(page.b1)
        .flex()
        .flex_col()
        .gap(px(8.))
        .px(px(16.))
        .pt(px(12.))
        .pb(px(14.))
        .font_features(theme::tabular())
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_baseline()
                .justify_between()
                .gap_x(px(8.))
                .gap_y(px(1.))
                .min_h(px(17.))
                .line_height(px(17.))
                .text_color(page.mu)
                // Too narrow for both, the detail goes on a line of its own.
                .child(
                    div()
                        .flex_none()
                        .whitespace_nowrap()
                        .text_size(px(12.5))
                        .child(name),
                )
                .child(
                    div()
                        .flex_none()
                        .max_w_full()
                        .truncate()
                        .text_size(px(12.))
                        .text_color(ink)
                        .child(detail),
                ),
        )
        .child(
            div()
                .flex()
                .items_end()
                .justify_between()
                .gap(px(10.))
                .h(px(26.))
                .child(
                    div()
                        .flex_none()
                        .max_w_full()
                        .truncate()
                        .text_size(px(20.))
                        .line_height(px(26.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(page.tx)
                        .child(value),
                )
                .children(trend.map(|trend| {
                    // Taller than its row on purpose: it reaches into the cell's padding.
                    div()
                        .flex_basis(px(112.))
                        .flex_shrink(1.)
                        .min_w(px(40.))
                        .h(px(34.))
                        .mb(px(-13.))
                        .child(trend)
                })),
        )
}
