//! The app's charts, one set for every page: a line or area, stacked bars, a donut, a heat map
//! and a small trend line. Each draws itself in when it first appears or when its `play` changes,
//! never when only its numbers do, and answers to the pointer and the keyboard alike.
pub(crate) mod area;
pub(crate) mod card;
pub(crate) mod donut;
pub(crate) mod heat;
pub(crate) mod stacked;
pub(crate) mod trend;

use gpui_kit::{
    App, Bounds, BoxShadow, ContentMask, Context, Div, ElementId, Entity, FocusHandle, FontWeight,
    KeyDownEvent, LineCap, LineJoin, PathBuilder, PathStyle, Pixels, Point, Rgba, Role,
    SharedString, Stateful, StrokeOptions, Window, canvas, div, point, prelude::*, size,
    transparent_black,
};

use crate::{
    motion,
    scale::px,
    theme,
    ui::tokens::{FOCUS_RING, PageColors},
};

/// A line draws itself from left to right for this long; its fill and dots come in on the way.
pub(crate) const DRAW: f32 = 900.;

/// Under this page width a chart names every other step only.
pub(crate) const THIN: f32 = 480.;

/// Which value of a chart is read: the one under the pointer, or the focused one.
pub(crate) struct Spot {
    hover: Option<usize>,
    stops: Vec<FocusHandle>,
}

impl Spot {
    /// What the chart `id` keeps between draws, with a tab stop for each of its `count` values.
    pub(crate) fn of(
        id: impl Into<ElementId>,
        count: usize,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let spot = window.use_keyed_state(id, cx, |_, _| Self {
            hover: None,
            stops: Vec::new(),
        });
        spot.update(cx, |spot, cx| {
            while spot.stops.len() < count {
                spot.stops.push(cx.focus_handle().tab_stop(true));
            }
            spot.stops.truncate(count);
            spot.hover = spot.hover.filter(|at| *at < count);
        });
        spot
    }

    pub(crate) fn shown(&self, window: &Window) -> Option<usize> {
        let focused = || self.stops.iter().position(|stop| stop.is_focused(window));
        self.hover
            .or_else(|| window.last_input_was_keyboard().then(focused).flatten())
    }

    fn point(&mut self, at: Option<usize>, cx: &mut Context<Self>) {
        if self.hover != at {
            self.hover = at;
            cx.notify();
        }
    }
}

/// `el` as the value `at` of a chart: read as `label` under the pointer or on focus.
pub(crate) fn stop(
    el: Stateful<Div>,
    at: usize,
    label: impl Into<SharedString>,
    spot: &Entity<Spot>,
    cx: &App,
) -> Stateful<Div> {
    let on = spot.clone();
    el.role(Role::Image)
        .aria_label(label)
        .when_some(spot.read(cx).stops.get(at), InteractiveElement::track_focus)
        .border_1()
        .border_color(transparent_black())
        .focus_visible(|el| el.border_color(FOCUS_RING))
        .on_hover(move |over, _, cx| {
            on.update(cx, |spot, cx| {
                let left = spot.hover.filter(|was| *was != at);
                spot.point(if *over { Some(at) } else { left }, cx);
            });
        })
}

/// Which of many values is read when each would be too small for a tab stop of its own: one stop
/// holds them all, and the arrows walk them.
pub(crate) struct Walk {
    hover: Option<usize>,
    at: usize,
    focus: FocusHandle,
}

/// The value an arrow leads to from `at`: one up or down, `column` of them left or right.
fn walked(at: usize, key: &str, last: usize, column: usize) -> Option<usize> {
    let to = match key {
        "left" => at.checked_sub(column),
        "right" => at.checked_add(column),
        "up" => at.checked_sub(1),
        "down" => at.checked_add(1),
        "home" => Some(0),
        "end" => Some(last),
        _ => None,
    };
    to.filter(|to| *to <= last)
}

impl Walk {
    /// What the chart `id` keeps between draws; the walk starts at its last value.
    pub(crate) fn of(id: impl Into<ElementId>, window: &mut Window, cx: &mut App) -> Entity<Self> {
        window.use_keyed_state(id, cx, |_, cx| Self {
            hover: None,
            at: usize::MAX,
            focus: cx.focus_handle().tab_stop(true),
        })
    }

    pub(crate) fn shown(&self, last: usize, window: &Window) -> Option<usize> {
        let focused = self.focus.is_focused(window) && window.last_input_was_keyboard();
        let hover = self.hover.filter(|at| *at <= last);
        hover.or(focused.then_some(self.at.min(last)))
    }

    pub(crate) fn point(&mut self, at: usize, over: bool, cx: &mut Context<Self>) {
        let now = if over {
            Some(at)
        } else {
            self.hover.filter(|was| *was != at)
        };
        if now != self.hover {
            self.hover = now;
            cx.notify();
        }
    }
}

/// `el` as the tab stop of all of a chart's values.
pub(crate) fn walk_keys(
    el: Stateful<Div>,
    walk: &Entity<Walk>,
    (last, column): (usize, usize),
    cx: &App,
) -> Stateful<Div> {
    let kept = walk.read(cx);
    let (at, keys) = (kept.at.min(last), walk.clone());
    el.track_focus(&kept.focus)
        .rounded(px(6.))
        .border_1()
        .border_color(transparent_black())
        .focus_visible(|el| el.border_color(FOCUS_RING))
        .on_key_down(move |event: &KeyDownEvent, _, cx| {
            if let Some(to) = walked(at, &event.keystroke.key, last, column) {
                keys.update(cx, |walk, cx| {
                    walk.at = to;
                    cx.notify();
                });
                cx.stop_propagation();
            }
        })
}

/// A chart's colour beside its name: a 3 px round square.
pub(crate) fn swatch(size: f32, ink: Rgba) -> Div {
    div().flex_none().size(px(size)).rounded(px(3.)).bg(ink)
}

/// A dashed line across the top of its box: GPUI's own dashed border is dots at 1 px.
pub(crate) fn dashes(ink: Rgba, width: f32) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let y = bounds.origin.y + px(width / 2.);
            let mut path = PathBuilder::stroke(px(width)).dash_array(&[px(4.), px(3.)]);
            path.move_to(point(bounds.left(), y));
            path.line_to(point(bounds.right(), y));
            if let Ok(path) = path.build() {
                window.paint_path(path, ink);
            }
        },
    )
    .size_full()
}

/// The colours of a chart's lines or parts by name, under it.
pub(crate) fn legend(entries: &[(&'static str, Rgba, bool)], page: &PageColors) -> Div {
    div()
        .flex()
        .flex_wrap()
        .gap_x(px(14.))
        .gap_y(px(4.))
        .text_size(px(12.))
        .text_color(page.mu)
        .children(entries.iter().map(|(name, ink, dashed)| {
            let mark = if *dashed {
                div()
                    .flex_none()
                    .w(px(14.))
                    .h(px(2.))
                    .child(dashes(*ink, 2.))
            } else {
                swatch(9., *ink)
            };
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(mark)
                .child(*name)
        }))
}

/// The box that says a chart's values at one place.
fn tip(min: f32, page: &PageColors) -> Div {
    div()
        .flex_none()
        .min_w(px(min))
        .px(px(11.))
        .py(px(8.))
        .rounded(px(10.))
        .bg(page.menu)
        .border_1()
        .border_color(page.b2)
        .shadow(vec![
            BoxShadow::new(px(0.), px(6.), page.sh_h.into()).blur_radius(px(16.)),
        ])
        .flex()
        .flex_col()
        .gap(px(4.))
        .text_size(px(12.5))
        .line_height(px(17.))
        .text_color(page.tx)
        .whitespace_nowrap()
}

/// One value in a tip: its colour, name and figure.
fn tip_row(
    name: impl Into<SharedString>,
    value: String,
    (dot, ink): (Div, Rgba),
    page: &PageColors,
) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(7.))
        .child(dot)
        .child(
            div()
                .flex_1()
                .max_w(px(240.))
                .truncate()
                .pr(px(14.))
                .text_color(page.tx2)
                .child(name.into()),
        )
        .child(
            div()
                .font_features(theme::tabular())
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(ink)
                .child(value),
        )
}

/// A smooth line through its points that never swings past them: the middle controls and the end
/// of each piece, from the slopes' harmonic mean (`curve`, `Dashboard.dc.html:240`).
fn curve(points: &[(f32, f32)]) -> Vec<[(f32, f32); 3]> {
    let slopes: Vec<f32> = points
        .windows(2)
        .map(|pair| {
            let across = pair[1].0 - pair[0].0;
            if across == 0. {
                0.
            } else {
                (pair[1].1 - pair[0].1) / across
            }
        })
        .collect();
    let lean = |at: usize| {
        let before = at.checked_sub(1).and_then(|at| slopes.get(at)).copied();
        match (before, slopes.get(at).copied()) {
            (Some(a), Some(b)) if a * b > 0. => 2. / (1. / a + 1. / b),
            (Some(only), None) | (None, Some(only)) => only,
            _ => 0.,
        }
    };
    points
        .windows(2)
        .enumerate()
        .map(|(at, pair)| {
            let (from, to) = (pair[0], pair[1]);
            let third = (to.0 - from.0) / 3.;
            [
                (from.0 + third, from.1 + lean(at) * third),
                (to.0 - third, to.1 - lean(at + 1) * third),
                to,
            ]
        })
        .collect()
}

/// The part of a chart that shows `ms` after it first appeared, from the left; `room` keeps the
/// ends of its lines whole.
pub(crate) fn reveal(bounds: Bounds<Pixels>, room: f32, ms: f32) -> ContentMask<Pixels> {
    let reach = motion::cubic_bezier(0.4, 0.1, 0.2, 1., step(ms, 0., DRAW));
    let room = px(room);
    ContentMask {
        bounds: Bounds {
            origin: bounds.origin - point(room, room),
            size: size(
                (bounds.size.width + room * 2.) * reach,
                bounds.size.height + room * 2.,
            ),
        },
    }
}

/// The curve through `points`, drawn where `at` puts them. `floor` closes it into an area.
pub(crate) fn trace(
    path: &mut PathBuilder,
    points: &[(f32, f32)],
    floor: Option<f32>,
    at: impl Fn((f32, f32)) -> Point<Pixels>,
) {
    let (Some(first), Some(last)) = (points.first(), points.last()) else {
        return;
    };
    path.move_to(at(*first));
    for [one, two, to] in curve(points) {
        path.cubic_bezier_to(at(to), at(one), at(two));
    }
    if let Some(floor) = floor {
        path.line_to(at((last.0, floor)));
        path.line_to(at((first.0, floor)));
        path.close();
    }
}

/// A round pen `width` px wide.
pub(crate) fn pen(width: f32) -> PathBuilder {
    PathBuilder::fill().with_style(PathStyle::Stroke(StrokeOptions {
        line_width: f32::from(px(width)),
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..StrokeOptions::default()
    }))
}

/// Where a step that starts `after` ms in and takes `run` ms stands, `at` ms into its chart.
fn step(at: f32, after: f32, run: f32) -> f32 {
    ((at - after) / run).clamp(0., 1.)
}

#[expect(
    clippy::cast_precision_loss,
    reason = "a chart has far fewer values than f32 counts exactly"
)]
/// Value `at` of `count` across a chart, 0 to 1.
fn across(at: usize, count: usize) -> f32 {
    if count < 2 {
        0.5
    } else {
        at as f32 / (count - 1) as f32
    }
}

#[cfg(test)]
mod tests;
