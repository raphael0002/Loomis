//! A whole and its parts: a ring with the total in it, and the parts by name (`donut`,
//! `Dashboard.dc.html:300`; `Reports.dc.html:171-180`).
use std::{f32::consts::TAU, rc::Rc, time::Duration};

use gpui_kit::{
    Animation, AnimationExt, App, Bounds, Div, ElementId, Entity, FontWeight, HitboxBehavior,
    MouseMoveEvent, Pixels, Point, Rgba, Role, SharedString, Stateful, Window, canvas, div,
    prelude::*,
};

use super::{Spot, step, stop, swatch};
use crate::{
    motion,
    scale::px,
    theme,
    ui::{self, Band, tokens::PageColors},
};

/// Sweeps round for this long.
const SWEEP: u64 = 900;
/// Of the ring's turn, between two parts.
const GAP: f32 = 0.012;

pub(crate) struct Part {
    pub(crate) name: SharedString,
    pub(crate) ink: Rgba,
    pub(crate) amount: i64,
    pub(crate) text: String,
}

/// Where the parts' names stand, and how big the ring is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Look {
    /// A 140 px ring with the names beside it, under it when narrow.
    Beside,
    /// The same with a 120 px ring.
    Small,
    /// A 186 px ring over the names.
    Over,
}

pub(crate) struct Donut {
    pub(crate) id: &'static str,
    pub(crate) label: String,
    /// What is drawn; the ring sweeps round again when it changes.
    pub(crate) play: String,
    pub(crate) parts: Vec<Part>,
    /// The whole: its amount and its name, in the middle.
    pub(crate) total: (String, &'static str),
    pub(crate) look: Look,
}

/// The part at `angle` of a turn from the top, by the shares that end before it.
pub(super) fn part_at(ends: &[f32], angle: f32) -> Option<usize> {
    ends.iter().position(|end| angle < *end)
}

/// Of a turn, clockwise from the top; `None` off the ring.
fn turn(centre: Point<Pixels>, band: Band, to: Point<Pixels>) -> Option<f32> {
    let (x, y) = (f32::from(to.x - centre.x), f32::from(to.y - centre.y));
    let (radius, half) = (f32::from(px(band.radius)), f32::from(px(band.width)) / 2.);
    let off = x.hypot(y) - radius;
    (off.abs() <= half + 2.).then(|| x.atan2(-y).rem_euclid(TAU) / TAU)
}

impl Donut {
    pub(crate) fn render(
        self,
        page: &PageColors,
        window: &mut Window,
        cx: &mut App,
    ) -> Stateful<Div> {
        let spot = Spot::of(
            (ElementId::from(self.id), "spot"),
            self.parts.len(),
            window,
            cx,
        );
        let shown = spot.read(cx).shown(window);
        let whole: i64 = self.parts.iter().map(|part| part.amount).sum();
        let ring = self.ring(whole, shown, &spot, page);
        let names = div()
            .id((ElementId::from(self.id), "names"))
            .role(Role::List)
            .flex_1()
            .min_w(px(170.))
            .flex()
            .flex_col()
            .children(
                self.parts
                    .iter()
                    .enumerate()
                    .map(|(at, part)| self.name(at, part, (whole, shown), &spot, page, cx)),
            );
        div()
            .id(self.id)
            .debug_selector({
                let id = self.id;
                move || id.to_owned()
            })
            .role(Role::Group)
            .aria_label(self.label.clone())
            .w_full()
            .flex()
            .items_center()
            .justify_center()
            .map(|donut| match self.look {
                Look::Beside | Look::Small => donut.flex_wrap().gap_x(px(22.)).gap_y(px(14.)),
                Look::Over => donut.flex_col().gap(px(14.)),
            })
            .child(ring)
            .child(match self.look {
                Look::Beside | Look::Small => names,
                Look::Over => names.w_full(),
            })
    }

    fn ring(
        &self,
        whole: i64,
        shown: Option<usize>,
        spot: &Entity<Spot>,
        page: &PageColors,
    ) -> Stateful<Div> {
        // The design draws in a 120 unit box.
        let (side, radius, dim, value) = match self.look {
            Look::Beside => (140., 50., 0.35, 18.),
            Look::Small => (120., 50., 0.35, 18.),
            Look::Over => (186., 48., 0.3, 23.),
        };
        let unit = side / 120.;
        let mut end = 0.;
        let arcs: Rc<[(f32, f32, Rgba)]> = self
            .parts
            .iter()
            .map(|part| {
                let from = end;
                end += ui::share(part.amount, whole);
                (from, end, part.ink)
            })
            .collect();
        let ends: Rc<[f32]> = arcs.iter().map(|(_, end, _)| *end).collect();
        let band = move |width: f32| Band {
            radius: radius * unit,
            width: width * unit,
            round: false,
        };
        let drawn = arcs.iter().filter(|(from, to, _)| to > from).count();
        let gap = if drawn > 1 { GAP } else { 0. };
        let track = page.track;
        let paint = Rc::new(move |t: f32, bounds: Bounds<Pixels>, window: &mut Window| {
            let ms = t * 900.;
            let sweep = motion::cubic_bezier(0.3, 0.1, 0.2, 1., step(ms, 0., 900.));
            if whole <= 0 {
                ui::arc(bounds.center(), band(14.), (0., 1.), track, window);
            }
            for (at, (from, to, ink)) in arcs.iter().enumerate() {
                if to <= from {
                    continue;
                }
                let to = (to - gap).max(from + 0.001).min(sweep);
                if to <= *from {
                    continue;
                }
                let (width, ink) = match shown {
                    Some(shown) if shown == at => (17., *ink),
                    Some(_) => (14., ink.opacity(dim)),
                    None => (14., *ink),
                };
                ui::arc(bounds.center(), band(width), (*from, to), ink, window);
            }
        });
        let (on, off) = (spot.clone(), spot.clone());
        div()
            .id((ElementId::from(self.id), "ring"))
            .relative()
            .flex_none()
            .size(px(side))
            .on_hover(move |over, _, cx| {
                if !over {
                    off.update(cx, |spot, cx| spot.point(None, cx));
                }
            })
            .child(
                canvas(
                    |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                    move |bounds, hitbox, window, _| {
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                            if !phase.bubble() || !hitbox.is_hovered(window) {
                                return;
                            }
                            let at = turn(bounds.center(), band(17.), event.position)
                                .and_then(|angle| part_at(&ends, angle));
                            on.update(cx, |spot, cx| spot.point(at, cx));
                        });
                    },
                )
                .absolute()
                .inset_0(),
            )
            .child(div().absolute().inset_0().with_animation(
                SharedString::from(format!("{}-sweep-{}", self.id, self.play)),
                Animation::new(Duration::from_millis(SWEEP)),
                move |ring, t| {
                    let paint = paint.clone();
                    ring.child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, (), window, _| paint(t, bounds, window),
                        )
                        .size_full(),
                    )
                },
            ))
            .child(self.middle(shown, value, page))
    }

    /// The whole, or the part read, in the ring.
    fn middle(&self, shown: Option<usize>, value: f32, page: &PageColors) -> Div {
        let picked = shown.and_then(|at| self.parts.get(at));
        let (figure, name) = picked.map_or_else(
            || (self.total.0.clone(), SharedString::from(self.total.1)),
            |part| (part.text.clone(), part.name.clone()),
        );
        div()
            .absolute()
            .inset_0()
            .px(px(26.))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(1.))
            .child(
                div()
                    .text_size(px(value))
                    .line_height(px(value * 1.3))
                    .font_weight(FontWeight::SEMIBOLD)
                    .font_features(theme::tabular())
                    .text_color(page.tx)
                    .child(figure),
            )
            .child(
                div()
                    .max_w_full()
                    .truncate()
                    .text_size(px(12.))
                    .text_color(page.mu)
                    .child(name),
            )
    }

    /// A part by name: its colour, amount and share of the whole.
    fn name(
        &self,
        at: usize,
        part: &Part,
        (whole, shown): (i64, Option<usize>),
        spot: &Entity<Spot>,
        page: &PageColors,
        cx: &App,
    ) -> Stateful<Div> {
        let percent = domain::nearest_percent(part.amount, whole);
        let label = format!("{}, {percent}%, {}", part.name, part.text);
        let over = self.look == Look::Over;
        let amount = div()
            .flex_none()
            .when(over, |amount| amount.min_w(px(56.)).flex().justify_end())
            .font_weight(FontWeight::MEDIUM)
            .child(part.text.clone());
        let share = div()
            .flex_none()
            .w(px(36.))
            .flex()
            .justify_end()
            .when(over, |share| share.text_size(px(12.5)))
            .text_color(page.mu)
            .child(format!("{percent}%"));
        let [first, second] = if over {
            [share, amount]
        } else {
            [amount, share]
        };
        let hov = page.row_hov_card;
        let row = div()
            .id((
                ElementId::from(self.id),
                SharedString::from(format!("part-{at}")),
            ))
            .debug_selector({
                let id = self.id;
                move || format!("{id}-part-{at}")
            })
            .min_h(px(32.))
            .px(px(8.))
            .rounded(px(8.))
            .hover(move |row| row.bg(hov))
            .flex()
            .items_center()
            .gap(px(9.))
            .text_size(px(13.))
            .text_color(page.tx)
            .font_features(theme::tabular())
            .when(shown.is_some_and(|shown| shown != at), |row| {
                row.opacity(0.5)
            })
            .child(swatch(9., part.ink))
            .child(div().flex_1().min_w_0().truncate().child(part.name.clone()))
            .child(first)
            .child(second);
        stop(row, at, label, spot, cx).role(Role::ListItem)
    }
}
