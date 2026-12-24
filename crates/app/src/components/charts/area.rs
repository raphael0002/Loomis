//! Lines over time, with or without a fill (`area`, `Dashboard.dc.html:288`; the budget lines,
//! `Reports.dc.html:118-131`).
use std::{rc::Rc, time::Duration};

use gpui_kit::{
    Animation, AnimationExt, AnyElement, App, Bounds, ContentMask, Div, ElementId, FontWeight,
    PathBuilder, Pixels, Rgba, Role, SharedString, SpringAnimation, Stateful, Window, canvas, div,
    linear_color_stop, linear_gradient, point, prelude::*, relative, size,
};

use super::{Spot, across, dashes, pen, step, stop, swatch, tip, tip_row, trace};
use crate::{
    motion,
    scale::px,
    theme,
    ui::{self, tokens::PageColors},
};

/// Draws left to right for this long; its fill and its dots come in on the way.
const DRAW: f32 = 900.;

/// One line of a chart.
pub(crate) struct Line {
    pub(crate) name: SharedString,
    pub(crate) ink: Rgba,
    /// Each step's share of the axis, and how it reads; `None` where nobody knows it.
    pub(crate) points: Vec<Option<(f32, String)>>,
    /// Dashed and thin, without a fill or a dot: something to compare with.
    pub(crate) quiet: bool,
}

/// One step across: its short name under the plot, and its long one in the tip.
pub(crate) struct Step {
    pub(crate) short: String,
    pub(crate) long: String,
}

/// How a chart is dressed.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Look {
    /// Filled, its axis over the grid this wide.
    Filled(f32),
    /// Many thin lines beside a column for the axis, and the share none should pass.
    Lines(Option<f32>),
}

pub(crate) struct Area {
    pub(crate) id: &'static str,
    pub(crate) label: String,
    /// What is drawn; the chart draws itself in again when it changes.
    pub(crate) play: String,
    pub(crate) plot: f32,
    pub(crate) look: Look,
    /// The axis, as shares of the plot from its bottom.
    pub(crate) grid: Vec<(f32, String)>,
    pub(crate) steps: Vec<Step>,
    pub(crate) lines: Vec<Line>,
    /// The line whose name is under the pointer: the others fade.
    pub(crate) over: Option<usize>,
    pub(crate) thin: bool,
}

/// A line as it is painted: its colour, points and pen, and how strong its fill is.
struct Drawn {
    ink: Rgba,
    points: Vec<(f32, f32)>,
    quiet: bool,
    fill: f32,
    width: f32,
}

/// Four even steps to `top`, each read by `text`.
pub(crate) fn grid(top: u64, text: impl Fn(u64) -> String) -> Vec<(f32, String)> {
    [0_u8, 1, 2, 3, 4]
        .into_iter()
        .map(|at| (f32::from(at) / 4., text(top / 4 * u64::from(at))))
        .collect()
}

impl Area {
    pub(crate) fn render(
        self,
        page: &PageColors,
        window: &mut Window,
        cx: &mut App,
    ) -> Stateful<Div> {
        let count = self.steps.len();
        let spot = Spot::of((ElementId::from(self.id), "spot"), count, window, cx);
        let shown = spot.read(cx).shown(window);
        let (left, right) = match self.look {
            Look::Filled(left) => (left, 6.),
            Look::Lines(_) => (52., 6.),
        };
        let room = div()
            .absolute()
            .left(px(left))
            .right(px(right))
            .top(px(12.))
            .h(px(self.plot))
            .child(self.lines_drawn())
            .children(self.marker(shown, page))
            .children((0..count).map(|at| {
                let width = 1. / across_steps(count);
                let from = (across(at, count) - width / 2.).max(0.);
                let to = (across(at, count) + width / 2.).min(1.);
                let area = div()
                    .id((
                        ElementId::from(self.id),
                        SharedString::from(format!("step-{at}")),
                    ))
                    .debug_selector({
                        let id = self.id;
                        move || format!("{id}-step-{at}")
                    })
                    .absolute()
                    .top(px(-12.))
                    .bottom(px(-26.))
                    .left(relative(from))
                    .w(relative(to - from))
                    .rounded(px(6.));
                stop(area, at, self.said(at), &spot, cx)
            }));
        div()
            .id(self.id)
            .debug_selector({
                let id = self.id;
                move || id.to_owned()
            })
            .role(Role::Group)
            .aria_label(self.label.clone())
            .relative()
            .flex_none()
            .w_full()
            .h(px(self.plot + 38.))
            .children(
                self.grid
                    .iter()
                    .map(|(at, text)| self.rule(*at, text, page)),
            )
            .children(self.limit(page))
            .child(room)
            .child(self.names(shown, (left, right), page))
    }

    /// "Nov 16: Tasks finished 21, 8 weeks before 15".
    fn said(&self, at: usize) -> String {
        let values: Vec<String> = self
            .lines
            .iter()
            .filter_map(|line| {
                let (_, text) = line.points.get(at)?.as_ref()?;
                Some(format!("{} {text}", line.name))
            })
            .collect();
        let step = self.steps.get(at).map_or("", |step| step.long.as_str());
        if values.is_empty() {
            format!("{step}: nothing")
        } else {
            format!("{step}: {}", values.join(", "))
        }
    }

    fn rule(&self, at: f32, text: &str, page: &PageColors) -> Div {
        let row = div()
            .absolute()
            .left_0()
            .right_0()
            .top(px(12. + self.plot * (1. - at)))
            .h(px(0.));
        // A line of its own: a border would be painted over the text.
        let line = |left: f32| {
            div()
                .absolute()
                .left(px(left))
                .right_0()
                .h(px(1.))
                .bg(page.grid)
        };
        let text = div()
            .absolute()
            .top(px(-8.))
            .text_size(px(11.5))
            .line_height(px(16.))
            .font_features(theme::tabular())
            .text_color(page.mu)
            .child(text.to_owned());
        match self.look {
            Look::Filled(_) => row
                .child(line(0.))
                .child(text.left_0().pr(px(8.)).bg(page.card)),
            Look::Lines(_) => row
                .child(line(52.))
                .child(text.left_0().w(px(42.)).flex().justify_end()),
        }
    }

    /// The dashed line none should pass, and its name.
    fn limit(&self, page: &PageColors) -> Option<Div> {
        let Look::Lines(Some(at)) = self.look else {
            return None;
        };
        let row = div()
            .absolute()
            .left(px(52.))
            .right(px(6.))
            .top(px(12. + self.plot * (1. - at)))
            .h(px(1.5))
            .child(dashes(ui::tokens::MARK_LATE.opacity(0.7), 1.5));
        Some(
            row.child(
                div()
                    .absolute()
                    .left_0()
                    .top(px(-19.))
                    .text_size(px(11.5))
                    .font_weight(FontWeight::MEDIUM)
                    .line_height(px(16.))
                    .text_color(page.bad_fg)
                    .child("Budget limit"),
            ),
        )
    }

    fn drawn(&self) -> Vec<Drawn> {
        let count = self.steps.len();
        let alone = self.lines.len() == 1;
        self.lines
            .iter()
            .enumerate()
            .map(|(at, line)| {
                let over = self.over == Some(at);
                let faded = self.over.is_some() && !over;
                let many = matches!(self.look, Look::Lines(_));
                Drawn {
                    ink: if faded {
                        line.ink.opacity(0.15)
                    } else {
                        line.ink
                    },
                    points: line
                        .points
                        .iter()
                        .enumerate()
                        .filter_map(|(at, point)| {
                            let (share, _) = point.as_ref()?;
                            Some((across(at, count), *share))
                        })
                        .collect(),
                    quiet: line.quiet,
                    fill: match (line.quiet, many) {
                        (false, false) => 0.2,
                        (false, true) if over || alone => 0.16,
                        _ => 0.,
                    },
                    width: match (line.quiet, many) {
                        (true, _) => 1.6,
                        (false, false) => 2.4,
                        (false, true) => 2.25,
                    },
                }
            })
            .collect()
    }

    /// The lines and their fills, drawn from the left.
    fn lines_drawn(&self) -> AnyElement {
        let drawn = Rc::new(self.drawn());
        let paint = move |t: f32, bounds: Bounds<Pixels>, window: &mut Window| {
            let ms = t * DRAW;
            let reach = motion::cubic_bezier(0.4, 0.1, 0.2, 1., step(ms, 0., DRAW));
            let fill = motion::cubic_bezier(0., 0., 0.58, 1., step(ms, 250., 600.));
            let room = px(6.);
            let mask = Bounds {
                origin: bounds.origin - point(room, room),
                size: size(
                    (bounds.size.width + room * 2.) * reach,
                    bounds.size.height + room * 2.,
                ),
            };
            let at = |xy| ui::plot_at(bounds, xy);
            for line in drawn.iter().filter(|line| line.points.len() > 1) {
                if line.fill > 0. {
                    let mut path = PathBuilder::fill();
                    trace(&mut path, &line.points, Some(0.), at);
                    if let Ok(path) = path.build() {
                        let ink = line.ink.opacity(line.fill * fill);
                        let fade = linear_gradient(
                            180.,
                            linear_color_stop(ink, 0.),
                            linear_color_stop(ink.opacity(0.), 1.),
                        );
                        window.paint_path(path, fade);
                    }
                }
            }
            window.with_content_mask(Some(ContentMask { bounds: mask }), |window| {
                // The quiet lines lie under the others.
                for quiet in [true, false] {
                    let lines = drawn.iter().filter(|line| line.quiet == quiet);
                    for line in lines.filter(|line| line.points.len() > 1) {
                        let mut path = pen(line.width);
                        if quiet {
                            path = path.dash_array(&[px(4.), px(5.)]);
                        }
                        trace(&mut path, &line.points, None, at);
                        if let Ok(path) = path.build() {
                            window.paint_path(path, line.ink);
                        }
                    }
                }
            });
        };
        let paint = Rc::new(paint);
        div()
            .absolute()
            .inset_0()
            .with_animation(
                SharedString::from(format!("{}-draw-{}", self.id, self.play)),
                Animation::new(Duration::from_millis(900)),
                move |plot, t| {
                    let paint = paint.clone();
                    plot.child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, (), window, _| paint(t, bounds, window),
                        )
                        .size_full(),
                    )
                },
            )
            .into_any_element()
    }

    /// The dots at the read step, or the last; the rule and the values with them while it is read.
    fn marker(&self, shown: Option<usize>, page: &PageColors) -> Option<AnyElement> {
        let count = self.steps.len();
        let at = shown.unwrap_or(count.checked_sub(1)?);
        let x = across(at, count);
        let (dot, edge) = match self.look {
            Look::Filled(_) => (11., 2.5),
            Look::Lines(_) => (9., 2.25),
        };
        let dots = self.lines.iter().enumerate().filter_map(|(line_at, line)| {
            let faded = self.over.is_some_and(|over| over != line_at);
            let (share, _) = line.points.get(at)?.as_ref()?;
            (!line.quiet && !faded).then(|| {
                let y = *share;
                div()
                    .absolute()
                    .left(px(-dot / 2.))
                    .size(px(dot))
                    .mb(px(-dot / 2.))
                    .rounded_full()
                    .bg(page.card)
                    .border(px(edge))
                    .border_color(line.ink)
                    .with_spring(
                        ("dot", line_at),
                        SpringAnimation::new(motion::HOVER_SPRING)
                            .to(y)
                            .from(y)
                            .with_epsilon(0.001),
                        |dot, y| dot.bottom(relative(y)),
                    )
            })
        });
        let dots = div()
            .absolute()
            .inset_0()
            .children(dots.collect::<Vec<_>>())
            .with_animation(
                SharedString::from(format!("{}-dots-{}", self.id, self.play)),
                Animation::new(Duration::from_millis(750)),
                |dots, t| dots.opacity(step(t * 750., 500., 250.)),
            );
        let rule = shown.map(|_| {
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left_0()
                .w(px(1.))
                .bg(page.b4)
        });
        let tip = shown.map(|at| self.tip(at, x, page));
        Some(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .w(px(0.))
                .children(rule)
                .child(dots)
                .children(tip)
                .with_spring(
                    SharedString::from(format!("{}-marker", self.id)),
                    SpringAnimation::new(motion::HOVER_SPRING)
                        .to(x)
                        .from(x)
                        .with_epsilon(0.001),
                    |marker, x| marker.left(relative(x)),
                )
                .into_any_element(),
        )
    }

    /// The values at a step, beside its rule at the ends and over it between them.
    fn tip(&self, at: usize, x: f32, page: &PageColors) -> Div {
        let report = matches!(self.look, Look::Lines(_));
        let limit = match self.look {
            Look::Lines(limit) => limit,
            Look::Filled(_) => None,
        };
        let mut rows: Vec<(f32, Div)> = self
            .lines
            .iter()
            .filter_map(|line| {
                let (share, text) = line.points.get(at)?.as_ref()?;
                let ink = if limit.is_some_and(|limit| *share > limit) {
                    page.bad_fg
                } else {
                    page.tx
                };
                let dot = swatch(8., line.ink).when(report, Styled::rounded_full);
                let row = tip_row(line.name.clone(), text.clone(), (dot, ink), page);
                Some((*share, row))
            })
            .collect();
        if report {
            rows.sort_by(|a, b| b.0.total_cmp(&a.0));
        }
        let long = self.steps.get(at).map(|step| {
            let title = div().child(step.long.clone());
            if report {
                title.font_weight(FontWeight::SEMIBOLD)
            } else {
                title.text_size(px(12.)).text_color(page.mu)
            }
        });
        let body = tip(if report { 200. } else { 128. }, page)
            .children(long)
            .children(rows.into_iter().map(|(_, row)| row));
        let gap = if report { 14. } else { 10. };
        let (before, after) = if report { (0.55, 0.55) } else { (0.2, 0.7) };
        let place = div().absolute().top(px(-6.));
        if x > after {
            place.right(px(gap)).child(body)
        } else if x <= before {
            place.left(px(gap)).child(body)
        } else {
            // A box with no width centres what it holds.
            place.left_0().w(px(0.)).flex().justify_center().child(body)
        }
    }

    /// The steps' names under the plot: the first and last flush with its ends.
    fn names(&self, shown: Option<usize>, (left, right): (f32, f32), page: &PageColors) -> Div {
        let count = self.steps.len();
        let names = self.steps.iter().enumerate().filter_map(|(at, step)| {
            let last = at + 1 == count;
            let skipped = self.thin && (count - 1 - at) % 2 == 1;
            if skipped || step.short.is_empty() {
                return None;
            }
            let name = div()
                .flex_none()
                .whitespace_nowrap()
                .text_color(if shown == Some(at) { page.tx } else { page.mu })
                .child(step.short.clone());
            let place = div().absolute().top_0().flex();
            Some(if last {
                place.right_0().child(name)
            } else if at == 0 {
                place.left_0().child(name)
            } else {
                let place = place.left(relative(across(at, count))).w(px(0.));
                place.justify_center().child(name)
            })
        });
        div()
            .absolute()
            .left(px(left))
            .right(px(right))
            .bottom_0()
            .h(px(16.))
            .text_size(px(11.5))
            .line_height(px(16.))
            .children(names.collect::<Vec<_>>())
    }
}

/// How many gaps lie between `count` steps, at least one.
fn across_steps(count: usize) -> f32 {
    1. / (across(1, count.max(2)) - across(0, count.max(2)))
}
