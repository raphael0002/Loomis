//! The project's list and its timeline.
use gpui_kit::rgb;

use super::{BOTTOM, GREEN, INSIDE, LEFT, PINK, TEAL, TOP, Tile};
use crate::shell::film::{
    letters::Face::{Mono, Regular},
    score::{self, area},
};

pub(super) fn list(tile: &mut Tile<'_, '_>, _: f32) {
    let page = tile.page;
    tile.frame("Website relaunch · List", Some(1));
    tile.segments(LEFT, TOP, &["Board", "List", "Timeline"], 1);
    for (x, name) in [(57., "ID"), (105., "Title"), (355., "Owner"), (391., "Due")] {
        tile.write(x, 60.75, (7.5, Regular), name, page.mu);
    }
    tile.row(75.5, LEFT, 427.);
    let [to_do, moving, review, _] = page.status_icons;
    let tasks = [
        (
            "WEB-102",
            "Sign-in with Google and Microsoft",
            "Dec 14",
            rgb(TEAL),
            Some(review),
        ),
        (
            "WEB-105",
            "Board drag and drop",
            "Dec 16",
            rgb(PINK),
            Some(moving),
        ),
        (
            "WEB-101",
            "Design the new pricing page",
            "Dec 18",
            page.acc,
            Some(moving),
        ),
        (
            "WEB-107",
            "Timeline zoom levels",
            "Dec 20",
            page.acc,
            Some(to_do),
        ),
        (
            "WEB-110",
            "Hide rates from non-finance roles",
            "Dec 9",
            rgb(TEAL),
            None,
        ),
    ];
    for (index, (id, name, due, face, open)) in (0_u8..).zip(tasks) {
        let y = 82.5 + 24.05 * f32::from(index);
        if let Some(colour) = open {
            tile.ring(43., y + 5.5, 4., colour);
        } else {
            tile.disc(4, 43., y + 5.5, 4., rgb(GREEN));
        }
        tile.write(53., y + 0.6, (7.5, Mono), id, page.mu);
        let colour = if open.is_some() { page.tx } else { page.mu };
        tile.write(101., y, (8.5, Regular), name, colour);
        tile.disc(4, 360.5, y + 5.5, 5.5, face);
        tile.write(391., y + 0.6, (7.5, Mono), due, page.mu);
        tile.row(y + 17., LEFT, 427.);
    }
}

pub(super) fn timeline(tile: &mut Tile<'_, '_>, t: f32) {
    let page = tile.page;
    tile.frame("Website relaunch · Timeline", Some(1));
    tile.segments(LEFT, TOP, &["Board", "List", "Timeline"], 2);
    for (x, month) in [(131., "Nov"), (229.7, "Dec"), (328.3, "Jan")] {
        tile.write(x, 58.75, (7.5, Mono), month, page.mu);
    }
    let (left, wide) = (131., INSIDE - 92.);
    tile.fill(3, area(306., 70.5, 1., BOTTOM - 70.5), 0., page.acc);
    let [_, moving, review, _] = page.status_icons;
    let (landed, linked, pushed) = score::timeline(t);
    let done = rgb(GREEN).opacity(0.6);
    let rows = [
        ("Pricing page", 0., 0., page.acc_fill),
        ("Google sign-in", 0.22, 0.38, review.opacity(0.8)),
        ("Drag and drop", 0.44, 0.28, moving.opacity(0.8)),
        ("Build pricing", 0., 0., page.b4),
        ("Accessibility", 0.66, 0.26, page.b4),
        ("Site nav", 0.04, 0.26, done),
        ("Hide rates", 0.14, 0.3, done),
        ("Beta release", 0., 0., page.acc),
    ];
    for (index, (name, from, share, colour)) in (0_u8..).zip(rows) {
        let y = 74.5 + 18.05 * f32::from(index);
        if share > 0. {
            let bar = area(left + wide * from, y + 1., wide * share, 9.);
            tile.fill(4, bar, 3., colour);
        }
        let words = match index {
            5 | 6 => page.mu,
            7 => page.acc_tx,
            _ => page.tx,
        };
        tile.write(LEFT, y, (8.5, Regular), name, words);
    }
    // The task's own bar, the one that waits for it, and the link between them.
    let (bar, mut next) = (score::BAR, score::NEXT_BAR);
    next.x += pushed;
    if landed {
        tile.stage.round(4, bar, 3., page.acc_fill);
    }
    tile.stage.round(4, next, 3., page.b4);
    let diamond = (left + wide * 0.68 + 4., 206.4);
    let points = [(0., -5.6), (5.6, 0.), (0., 5.6), (-5.6, 0.)]
        .map(|(x, y)| (tile.x + diamond.0 + x, tile.y + diamond.1 + y));
    tile.stage.shape(4, &points, page.acc);
    link(tile, linked);
}

/// From the end of the task's bar down to the start of the next one, as much as is drawn.
fn link(tile: &mut Tile<'_, '_>, drawn: f32) {
    if drawn <= 0. {
        return;
    }
    let colour = tile.page.acc_fill;
    let bar = score::BAR;
    let start = (bar.x + bar.w, bar.y + bar.h / 2.);
    let next = score::NEXT_BAR;
    let end = (next.x + score::timeline(0.).2, next.y + next.h / 2.);
    let corner = start.0 + 7.;
    let path = [start, (corner, start.1), (corner, end.1), end];
    let length = |a: (f32, f32), b: (f32, f32)| (b.0 - a.0).hypot(b.1 - a.1);
    let whole: f32 = path.windows(2).map(|pair| length(pair[0], pair[1])).sum();
    let mut left = whole * drawn;
    let mut points = vec![start];
    for pair in path.windows(2) {
        let long = length(pair[0], pair[1]);
        let share = (left / long).min(1.);
        points.push((
            pair[0].0 + (pair[1].0 - pair[0].0) * share,
            pair[0].1 + (pair[1].1 - pair[0].1) * share,
        ));
        left -= long;
        if left <= 0. {
            break;
        }
    }
    tile.stage.line(&points, 1.4, None, colour);
    tile.stage.disc(6, start, 2.4, colour);
    if let Some(&tip) = points.last() {
        tile.stage.disc(6, tip, 1.9, colour);
    }
}
