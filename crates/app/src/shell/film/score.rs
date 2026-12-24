//! The film's timeline: where everything is at `t` seconds, as pure functions of it. Second
//! `LENGTH` is second 0 again. Places are in the wall's own units (`SignIn.dc.html:71-194`).
use crate::motion::{ease_standard, lerp};

pub(super) const LENGTH: f32 = 12.;
/// The frame shown when nothing may move.
pub(super) const POSTER: f32 = 0.;

/// While the camera is close to the board, the other windows go back to how the story finds them.
const RESET: f32 = 2.6;
/// The task's window changes back to a plain card while it is small.
const NEXT: f32 = 10.9;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Area {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) w: f32,
    pub(super) h: f32,
}

pub(super) const fn area(x: f32, y: f32, w: f32, h: f32) -> Area {
    Area { x, y, w, h }
}

impl Area {
    pub(super) fn center(self) -> (f32, f32) {
        (self.x + self.w / 2., self.y + self.h / 2.)
    }

    fn toward(self, to: Self, share: f32) -> Self {
        Self {
            x: lerp(self.x, to.x, share),
            y: lerp(self.y, to.y, share),
            w: lerp(self.w, to.w, share),
            h: lerp(self.h, to.h, share),
        }
    }

    pub(super) fn grown(self, by: f32) -> Self {
        area(self.x - by, self.y - by, self.w + 2. * by, self.h + 2. * by)
    }
}

fn along(t: f32, from: f32, to: f32) -> f32 {
    ((t - from) / (to - from)).clamp(0., 1.)
}

/// 0 to 1 between two moments: a quick start and a soft landing.
pub(super) fn arrive(t: f32, from: f32, to: f32) -> f32 {
    ease_standard(along(t, from, to))
}

/// 0 to 1 between two moments, from rest to rest.
pub(super) fn glide(t: f32, from: f32, to: f32) -> f32 {
    let s = along(t, from, to);
    s * s * s * (s * (s * 6. - 15.) + 10.)
}

/// Up from 0 to 1 and down again.
fn visit(t: f32, [from, there, leave, gone]: [f32; 4]) -> f32 {
    glide(t, from, there) - glide(t, leave, gone)
}

/// Windows on the wall.
pub(super) const BOARD: (f32, f32) = (460., 0.);
pub(super) const TIMELINE: (f32, f32) = (920., 70.);
pub(super) const REPORTS: (f32, f32) = (920., 376.);
pub(super) const TIMESHEET: (f32, f32) = (920., 682.);

/// The board's cards.
pub(super) const CARD: (f32, f32) = (92.5, 38.8);
pub(super) const CARDS_TOP: f32 = 153.9;
/// One card and the gap under it.
pub(super) const STEP: f32 = 42.8;

pub(super) fn column(index: u8) -> f32 {
    39. + 98.5 * f32::from(index)
}

fn slot(index: u8) -> Area {
    area(BOARD.0 + column(index), BOARD.1 + CARDS_TOP, CARD.0, CARD.1)
}

/// The task's bar on the timeline, and the one that waits for it: its place before and after.
pub(super) const BAR: Area = area(TIMELINE.0 + 219.8, TIMELINE.1 + 75.5, 118.4, 9.);
pub(super) const NEXT_BAR: Area = area(TIMELINE.0 + 302.7, TIMELINE.1 + 129.7, 71., 9.);
const PUSH: f32 = 50.3;

/// The burndown's box, and the budget line in it: shares of its width and height.
pub(super) const CHART: Area = area(REPORTS.0 + 48., REPORTS.1 + 133., 252., 133.);
pub(super) const SPENT: [(f32, f32); 7] = [
    (0., 0.978),
    (0.1, 0.911),
    (0.205, 0.822),
    (0.305, 0.722),
    (0.405, 0.622),
    (0.51, 0.511),
    (0.61, 0.411),
];

/// A place on the budget line, `share` of the way along it.
pub(super) fn on_line(share: f32) -> (f32, f32) {
    let x = share.clamp(0., 1.) * SPENT[SPENT.len() - 1].0;
    let y = SPENT
        .windows(2)
        .find(|pair| x <= pair[1].0)
        .map_or(SPENT[SPENT.len() - 1].1, |pair| {
            let part = (x - pair[0].0) / (pair[1].0 - pair[0].0);
            lerp(pair[0].1, pair[1].1, part)
        });
    (CHART.x + CHART.w * x, CHART.y + CHART.h * y)
}

/// Where the camera looks, how close, how much of the wall's tilt is left, and how far down the
/// panel its middle lies.
#[derive(Clone, Copy, Debug)]
pub(super) struct Shot {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) zoom: f32,
    pub(super) tilt: f32,
    pub(super) middle: f32,
}

/// A moment, then the shot; `zoom` in between eases on its logarithm.
const SHOTS: [(f32, [f32; 5]); 16] = [
    (0., [680., 524., 0.74, 1., 0.46]),
    (0.8, [664., 512., 0.76, 0.98, 0.46]),
    (1.45, [625., 380., 1.05, 0.72, 0.43]),
    (2.15, [585., 196., 1.95, 0.3, 0.38]),
    (3.05, [684., 190., 2., 0.26, 0.38]),
    (4.05, [1096., 178., 1.62, 0.26, 0.32]),
    (4.5, [1136., 180., 1.62, 0.24, 0.31]),
    (5.2, [1140., 192., 1.68, 0.22, 0.32]),
    (5.88, [1160., 570., 1.2, 0.3, 0.38]),
    (6.55, [1158., 736., 1.7, 0.24, 0.36]),
    (7.35, [1160., 742., 1.76, 0.22, 0.36]),
    (8.1, [1086., 590., 1.72, 0.25, 0.38]),
    (9.05, [1100., 574., 1.76, 0.22, 0.38]),
    (9.58, [972., 388., 1.55, 0.27, 0.38]),
    (10.1, [838., 192., 1.84, 0.26, 0.38]),
    (10.6, [820., 210., 1.76, 0.32, 0.39]),
];

/// The camera, on one smooth curve through every shot and round to the first.
pub(super) fn camera(t: f32) -> Shot {
    let count = SHOTS.len();
    let at = |index: isize| {
        let wrapped = index.rem_euclid(count.cast_signed());
        let round = if index < 0 {
            -LENGTH
        } else if wrapped == index {
            0.
        } else {
            LENGTH
        };
        let (time, values) = SHOTS[wrapped.cast_unsigned()];
        (time + round, values)
    };
    let from = SHOTS
        .iter()
        .rposition(|(time, _)| *time <= t)
        .unwrap_or(0)
        .cast_signed();
    let [before, start, end, after] = [-1, 0, 1, 2].map(|step| at(from + step));
    let span = end.0 - start.0;
    let s = along(t, start.0, end.0);
    let value = |index: usize| {
        let of = |key: (f32, [f32; 5])| {
            if index == 2 {
                key.1[index].ln()
            } else {
                key.1[index]
            }
        };
        // Speeds as in a time-true Catmull-Rom curve.
        let speed = |a: (f32, [f32; 5]), b: (f32, [f32; 5]), c: (f32, [f32; 5])| {
            let (first, second) = (b.0 - a.0, c.0 - b.0);
            let (rise, next) = ((of(b) - of(a)) / first, (of(c) - of(b)) / second);
            (rise * second + next * first) / (first + second)
        };
        let (v0, v1) = (speed(before, start, end), speed(start, end, after));
        let (s2, s3) = (s * s, s * s * s);
        of(start) * (2. * s3 - 3. * s2 + 1.)
            + v0 * span * (s3 - 2. * s2 + s)
            + of(end) * (3. * s2 - 2. * s3)
            + v1 * span * (s3 - s2)
    };
    Shot {
        x: value(0),
        y: value(1),
        zoom: value(2).exp(),
        tilt: value(3),
        middle: value(4),
    }
}

/// The one blue shape the film follows.
#[derive(Clone, Copy, Debug)]
pub(super) struct Hero {
    pub(super) area: Area,
    pub(super) radius: f32,
    /// How much of the card's text shows.
    pub(super) words: f32,
    /// How far the pointer has lifted it.
    pub(super) lift: f32,
    /// From blue to the tick's green.
    pub(super) done: f32,
}

/// The tick's place on the card in Done.
pub(super) fn tick_place() -> (f32, f32) {
    let card = slot(3);
    (card.x + card.w - 13., card.y + 12.)
}

fn dot((x, y): (f32, f32), radius: f32) -> Area {
    area(x - radius, y - radius, 2. * radius, 2. * radius)
}

pub(super) fn hero(t: f32) -> Hero {
    let lift = visit(t, [2.1, 2.3, 2.85, 3.05]);
    let carried = glide(t, 2.25, 2.95);
    let mut card = slot(0).toward(slot(1), carried);
    card.y -= 5. * lift;
    // Card, bar, the timer's progress, a dot on the budget line, the tick.
    let line = area(
        TIMESHEET.0 + 48.,
        TIMESHEET.1 + 58.4,
        lerp(140., 168., glide(t, 5.9, 7.4)),
        2.4,
    );
    let running = dot(on_line(share_spent(t)), 3.4);
    let leaving = dot((line.x + line.w, line.y + 1.2), 3.);
    let stops = [
        (glide(t, 3.12, 4.), BAR, 3.),
        (glide(t, 5.2, 6.2), line, 1.2),
        (glide(t, 6.95, 7.65), leaving, 3.),
        (glide(t, 7.4, 8.), running, 3.4),
        (glide(t, 9.25, 9.95), dot(tick_place(), 5.5), 5.5),
    ];
    let (area, radius) = stops
        .into_iter()
        .fold((card, 6.), |(area, radius), (share, to, round)| {
            (area.toward(to, share), lerp(radius, round, share))
        });
    Hero {
        area,
        radius,
        words: 1. - along(t, 3.08, 3.33),
        lift,
        done: glide(t, 9.9, 10.15),
    }
}

/// The pointer's tip and how much of it shows.
pub(super) fn pointer(t: f32) -> ((f32, f32), f32) {
    let card = hero(t.min(3.05)).area;
    let hold = (card.x + 62., card.y + 25.);
    let there = arrive(t, 1.3, 2.05);
    let away = glide(t, 3.1, 3.6);
    let x = lerp(hold.0 + 90., hold.0, there) + 26. * away;
    let y = lerp(hold.1 + 80., hold.1, there) + 34. * away;
    ((x, y), arrive(t, 1.3, 1.6) - arrive(t, 3.15, 3.5))
}

/// How far each of the board's other cards has moved, in steps down.
#[derive(Clone, Copy, Debug)]
pub(super) struct Board {
    /// The two cards under the task in To do.
    pub(super) to_do: [f32; 2],
    pub(super) in_progress: f32,
    pub(super) done: f32,
    /// The task's own card, left behind in In progress or waiting in Done: its column, how much
    /// of it shows, and how blue it still is.
    pub(super) task: Option<(u8, f32, f32)>,
    /// The next task's card, arriving at the top of To do.
    pub(super) next: f32,
}

pub(super) fn board(t: f32) -> Board {
    let room = 1. - glide(t, NEXT, NEXT + 0.5);
    let up = |from: f32| glide(t, from, from + 0.4) - glide(t, NEXT, NEXT + 0.5);
    let gone = arrive(t, NEXT + 0.35, NEXT + 0.8);
    Board {
        to_do: [1. - up(2.4), 1. - up(2.44)],
        in_progress: if t < 8.5 { glide(t, 2.45, 2.85) } else { 0. },
        done: if t < 8.5 {
            0.
        } else {
            1. - glide(t, NEXT + 0.4, NEXT + 0.95)
        },
        task: if (3.1..8.5).contains(&t) {
            Some((1, 1., 1.))
        } else if t >= 8.5 {
            Some((3, 1. - gone, room))
        } else {
            None
        },
        next: arrive(t, NEXT + 0.35, NEXT + 0.95),
    }
}

/// The timeline: whether the task's bar is there, how much of the link is drawn and how far the
/// next bar was pushed.
pub(super) fn timeline(t: f32) -> (bool, f32, f32) {
    if t < RESET {
        return (true, 1., PUSH);
    }
    (t >= 4., glide(t, 4.1, 4.6), PUSH * arrive(t, 4.55, 5.05))
}

/// Seconds on the running timer, and how far the last one has rolled in.
pub(super) fn timer(t: f32) -> (u8, f32) {
    if t < RESET {
        return (13, 1.);
    }
    let ticks = [6.05, 6.7, 7.35];
    let past = ticks.iter().filter(|tick| t >= **tick).count();
    let since = ticks[..past].last().copied().unwrap_or(0.);
    (
        10 + u8::try_from(past).unwrap_or(0),
        arrive(t, since, since + 0.25),
    )
}

/// The two faces joining the timed task.
pub(super) fn faces(t: f32) -> [f32; 2] {
    if t < RESET {
        return [1.; 2];
    }
    [6.2, 6.29].map(|from| arrive(t, from, from + 0.35))
}

/// How much of the budget line is drawn.
pub(super) fn share_spent(t: f32) -> f32 {
    if t < RESET { 1. } else { glide(t, 7.8, 9.15) }
}

/// The amount beside the running point, and how much of it shows.
pub(super) fn amount(t: f32) -> (u32, f32) {
    let full = 18_420.;
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "between 0 and 18,420"
    )]
    let now = (full * share_spent(t)).round() as u32;
    (now, arrive(t, 7.95, 8.2) - glide(t, 9.3, 9.6))
}

/// The tick in its circle, how much of it is drawn, and the ring that leaves it once.
pub(super) fn tick(t: f32) -> (f32, f32) {
    (glide(t, 10.05, 10.3), along(t, 10.05, 10.75))
}

/// How much the shape grows with the board while it is on it.
pub(super) fn with_board(t: f32) -> f32 {
    raised(t) * (1. - glide(t, 3.12, 4.) + glide(t, 9.25, 9.95))
}

/// How far the board's window has risen from the wall.
pub(super) fn raised(t: f32) -> f32 {
    visit(t, [0.3, 1.5, 10.5, 11.6])
}

#[cfg(test)]
mod tests;
