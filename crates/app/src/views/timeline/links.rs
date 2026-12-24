//! The lines between linked bars: where they run, how they are drawn and which one the pointer is
//! on. Everything is in the chart's own pixels: x from its first day, y from its first line.
use std::rc::Rc;

use domain::{Edge, LinkRule, PlanItem};
use gpui_kit::{Bounds, PathBuilder, Pixels, Point, Rgba, canvas, point, prelude::*};

use crate::scale::px;

pub(super) type Dot = (f32, f32);

/// How far a line runs straight out of a bar before it turns, and how round its corners are.
const OUT: f32 = 12.;
const CORNER: f32 = 7.;
/// How near the pointer must be to be on a line: the design's 14 px wide target.
const REACH: f32 = 7.;

/// Which ends of the two bars a rule joins, the earlier task's first.
pub(super) const fn ends(rule: LinkRule) -> (Edge, Edge) {
    (
        if rule.from_finish() {
            Edge::End
        } else {
            Edge::Start
        },
        if rule.to_start() {
            Edge::Start
        } else {
            Edge::End
        },
    )
}

/// The rule that joins these ends.
pub(super) const fn rule(from: Edge, to: Edge) -> LinkRule {
    match (from, to) {
        (Edge::End, Edge::Start) => LinkRule::FinishStart,
        (Edge::Start, Edge::Start) => LinkRule::StartStart,
        (Edge::End, Edge::End) => LinkRule::FinishFinish,
        (Edge::Start, Edge::End) => LinkRule::StartFinish,
    }
}

/// Which way a line leaves this end of a bar: left (-1) or right (1).
pub(super) const fn side(edge: Edge) -> f32 {
    match edge {
        Edge::Start => -1.,
        Edge::End => 1.,
    }
}

/// The corners of the line between two ends, each a point and the side it leaves on (`route`,
/// `Timeline.dc.html:487`): straight across when there is room, else back between the lines.
/// `row` is a line's height.
pub(super) fn route((x1, y1): Dot, out: Edge, (x2, y2): Dot, into: Edge, row: f32) -> Vec<Dot> {
    let (p1, p2) = (side(out).mul_add(OUT, x1), side(into).mul_add(OUT, x2));
    if out == into {
        let turn = match out {
            Edge::End => p1.max(p2),
            Edge::Start => p1.min(p2),
        };
        return vec![(x1, y1), (turn, y1), (turn, y2), (x2, y2)];
    }
    let free = match out {
        Edge::End => p2 >= p1,
        Edge::Start => p2 <= p1,
    };
    if free {
        return vec![(x1, y1), (p1, y1), (p1, y2), (x2, y2)];
    }
    let between = if y2 > y1 {
        y2 - row / 2.
    } else {
        y2 + row / 2.
    };
    vec![
        (x1, y1),
        (p1, y1),
        (p1, between),
        (p2, between),
        (p2, y2),
        (x2, y2),
    ]
}

/// Whether `at` is on the line through `corners`.
pub(super) fn on_line(corners: &[Dot], at: Dot) -> bool {
    corners.windows(2).any(|ends| {
        let ((x1, y1), (x2, y2)) = (ends[0], ends[1]);
        let (dx, dy) = (x2 - x1, y2 - y1);
        let length = dx.mul_add(dx, dy * dy);
        let t = if length > 0. {
            ((at.0 - x1).mul_add(dx, (at.1 - y1) * dy) / length).clamp(0., 1.)
        } else {
            0.
        };
        let (gap_x, gap_y) = (at.0 - t.mul_add(dx, x1), at.1 - t.mul_add(dy, y1));
        gap_x.hypot(gap_y) <= REACH
    })
}

/// One link as drawn.
#[derive(Clone)]
pub(super) struct Drawn {
    pub(super) link: (PlanItem, PlanItem),
    pub(super) corners: Vec<Dot>,
    /// The end the arrow points into, and its side.
    pub(super) tip: (Dot, Edge),
    pub(super) colour: Rgba,
    pub(super) width: f32,
    pub(super) dashed: bool,
    /// Drawn over the quiet ones.
    pub(super) front: bool,
}

fn towards(from: Dot, to: Dot, by: f32) -> Dot {
    let length = (to.0 - from.0).hypot(to.1 - from.1).max(f32::EPSILON);
    let t = by / length;
    (
        (to.0 - from.0).mul_add(t, from.0),
        (to.1 - from.1).mul_add(t, from.1),
    )
}

fn length(a: Dot, b: Dot) -> f32 {
    (b.0 - a.0).hypot(b.1 - a.1)
}

/// A path through `corners`, each rounded as far as the pieces beside it allow.
fn line(corners: &[Dot], stroke: PathBuilder, place: impl Fn(Dot) -> Point<Pixels>) -> PathBuilder {
    let mut path = stroke;
    let (Some(first), Some(last)) = (corners.first(), corners.last()) else {
        return path;
    };
    path.move_to(place(*first));
    for three in corners.windows(3) {
        let (before, corner, after) = (three[0], three[1], three[2]);
        let round = CORNER
            .min(length(before, corner) / 2.)
            .min(length(corner, after) / 2.);
        path.line_to(place(towards(corner, before, round)));
        path.curve_to(place(towards(corner, after, round)), place(corner));
    }
    path.line_to(place(*last));
    path
}

/// Draws `links` in their order, moved by `shift` for the scroll.
pub(super) fn paint(links: Rc<Vec<Drawn>>, shift: Dot) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds: Bounds<Pixels>, (), window, _| {
            let place = |(x, y): Dot| {
                point(
                    bounds.left() + px(x + shift.0),
                    bounds.top() + px(y + shift.1),
                )
            };
            for link in links.iter() {
                let stroke = PathBuilder::stroke(px(link.width));
                let stroke = if link.dashed {
                    stroke.dash_array(&[px(5.), px(4.)])
                } else {
                    stroke
                };
                if let Ok(path) = line(&link.corners, stroke, place).build() {
                    window.paint_path(path, link.colour);
                }
                let ((x, y), edge) = link.tip;
                let out = side(edge);
                let mut arrow = PathBuilder::fill();
                arrow.add_polygon(
                    &[
                        place((x + out, y)),
                        place((out.mul_add(9., x), y - 4.5)),
                        place((out.mul_add(9., x), y + 4.5)),
                    ],
                    true,
                );
                if let Ok(arrow) = arrow.build() {
                    window.paint_path(arrow, link.colour);
                }
            }
        },
    )
    .absolute()
    .inset_0()
}

/// The dashed line of a link being drawn, with a dot under the pointer (`gD`,
/// `Timeline.dc.html:491`).
pub(super) fn paint_draft(
    (from, out): (Dot, Edge),
    (to, into): (Dot, Option<Edge>),
    colour: Rgba,
    shift: Dot,
) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds: Bounds<Pixels>, (), window, _| {
            let place = |(x, y): Dot| {
                point(
                    bounds.left() + px(x + shift.0),
                    bounds.top() + px(y + shift.1),
                )
            };
            let bend = |(x, y): Dot, edge: Option<Edge>| (edge.map_or(0., side).mul_add(46., x), y);
            let mut path = PathBuilder::stroke(px(2.2)).dash_array(&[px(5.), px(4.)]);
            path.move_to(place(from));
            path.cubic_bezier_to(
                place(to),
                place(bend(from, Some(out))),
                place(bend(to, into)),
            );
            if let Ok(path) = path.build() {
                window.paint_path(path, colour);
            }
            let dot = Bounds::centered_at(place(to), gpui_kit::size(px(10.), px(10.)));
            window.paint_quad(gpui_kit::fill(dot, colour).corner_radii(px(5.)));
        },
    )
    .absolute()
    .inset_0()
}
