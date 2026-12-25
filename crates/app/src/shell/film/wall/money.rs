//! Reports and the timesheet: the running timer and the budget line it feeds.
use gpui_kit::rgb;

use super::{BOTTOM, GREEN, INDIGO, INSIDE, LEFT, PINK, TOP, Tile};
use crate::{
    shell::film::{
        letters::Face::{Medium, Mono, Regular, SemiBold},
        score::{self, CHART, SPENT, area},
        stage::{Stage, Words},
    },
    ui::tokens::PageColors,
};

pub(super) fn reports(tile: &mut Tile<'_, '_>, t: f32) {
    let page = tile.page;
    tile.frame("Reports", Some(2));
    tile.write(LEFT, 35.7, (11., SemiBold), "Reports", page.tx);
    tile.segments(355., TOP, &["Month", "Quarter"], 1);
    let measures = [
        ("Hours logged", "1,046 h"),
        ("Cost to date", "$45,510"),
        ("Cycle time", "2.6 d"),
    ];
    for (index, (name, value)) in (0_u8..).zip(measures) {
        let x = LEFT + 131.33 * f32::from(index);
        tile.boxed(area(x, 60.75, 125.33, 42.));
        tile.write(x + 9., 67.75, (7.5, Regular), name, page.mu);
        tile.write(x + 9., 81.5, (11., Mono), value, page.tx);
    }
    let y = 110.8;
    tile.boxed(area(LEFT, y, 270., BOTTOM - y));
    tile.boxed(area(317., y, 110., BOTTOM - y));
    tile.write(48., y + 7., (8.5, Medium), "Budget burn", page.tx);
    tile.write(326., y + 7., (8.5, Medium), "Throughput", page.tx);
    let shares = [0.57, 0.67, 0.62, 0.81, 0.71, 0.9, 0.86, 1.];
    for (index, share) in (0_u8..).zip(shares) {
        let tall = 135. * share;
        let bar = area(326. + 11.87 * f32::from(index), 268. - tall, 8.9, tall);
        tile.fill(4, bar, 2., if index < 4 { page.b4 } else { page.acc });
    }
    budget_line(tile.stage, page, score::share_spent(t));
}

/// The plan, dashed, and what was spent so far over it.
fn budget_line(stage: &mut Stage<'_>, page: &PageColors, drawn: f32) {
    let plan = [
        (CHART.x, CHART.y + CHART.h * 0.978),
        (CHART.x + CHART.w, CHART.y + CHART.h * 0.022),
    ];
    stage.line(&plan, 1., Some(3.), page.mu2);
    if drawn <= 0.002 {
        return;
    }
    let end = score::on_line(drawn);
    let mut points: Vec<_> = SPENT
        .iter()
        .map(|(x, y)| (CHART.x + CHART.w * x, CHART.y + CHART.h * y))
        .take_while(|(x, _)| *x < end.0)
        .collect();
    points.push(end);
    let mut under = points.clone();
    under.extend([(end.0, plan[0].1), plan[0]]);
    stage.shape(4, &under, page.acc.opacity(0.16));
    stage.line(&points, 2., None, page.acc);
    if drawn >= 1. {
        let last = (CHART.x + CHART.w, CHART.y + CHART.h * 0.056);
        stage.line(&[end, last], 1., Some(2.5), page.acc);
        stage.disc(5, end, 3., page.acc);
    }
}

const DIGITS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];

fn digit(value: u32) -> &'static str {
    DIGITS[value as usize % 10]
}

/// What was spent, beside the point that draws it.
pub(super) fn amount(stage: &mut Stage<'_>, page: &PageColors, t: f32) {
    let (value, shown) = score::amount(t);
    if shown <= 0. {
        return;
    }
    let (x, y) = score::on_line(score::share_spent(t));
    let mut marks = vec![digit(value), digit(value / 10), digit(value / 100)];
    if value >= 1_000 {
        marks.extend([",", digit(value / 1_000)]);
    }
    if value >= 10_000 {
        marks.push(digit(value / 10_000));
    }
    marks.push("$");
    // Every letter of the fixed-width face is as wide as the next.
    let step = 7.2;
    let wide = marks.iter().fold(14., |wide: f32, _| wide + step);
    let plate = area((x - wide - 7.).max(CHART.x), y - 27., wide, 20.);
    stage.faded(shown, |stage| {
        stage.round(0, plate, 6., page.card);
        stage.edge(1, plate, 6., 1., page.b2);
        for (index, mark) in (0_u8..).zip(marks.iter().rev()) {
            let words = Words {
                at: (plate.x + 7. + step * f32::from(index), plate.y + 2.2),
                size: 12.,
                face: Mono,
            };
            stage.words(words, mark, page.tx);
        }
    });
}

pub(super) fn timesheet(tile: &mut Tile<'_, '_>, t: f32) {
    let page = tile.page;
    tile.frame("Timesheet", Some(3));
    timer(tile, t);
    let whole = area(LEFT, 68.6, INSIDE, BOTTOM - 68.6);
    tile.fill(2, area(LEFT + 1., 69.6, INSIDE - 2., 19.), 6., page.card);
    tile.edge(3, whole, 7., page.b1);
    let day = |index: u8| 231. + 32. * f32::from(index);
    tile.fill(
        4,
        area(346., 73.6, 26., 9.75),
        3.,
        rgb(INDIGO).opacity(0.15),
    );
    tile.write(48., 73.6, (7.5, Regular), "Task", page.mu);
    for (index, name) in (0_u8..).zip(["Mon", "Tue", "Wed", "Thu", "Fri"]) {
        let colour = if index == 4 { page.tx } else { page.mu };
        tile.write_mid(day(index), 73.6, (7.5, Regular), name, colour);
    }
    tile.write_to(418., 73.6, (7.5, Regular), "Total", page.mu);
    let tasks = [
        (
            "Pricing page",
            ["2:00", "1:30", "–", "1:30", "1:20"],
            "6h 20m",
        ),
        (
            "Invoice PDF",
            ["1:30", "2:00", "1:15", "–", "1:00"],
            "5h 45m",
        ),
        (
            "Input tokens",
            ["2:00", "1:40", "2:00", "2:30", "–"],
            "8h 10m",
        ),
        (
            "Meetings",
            ["1:00", "1:00", "0:18", "1:00", "1:42"],
            "5h 00m",
        ),
        (
            "Day total",
            ["6:30", "7:10", "5:48", "7:00", "5:12"],
            "31h 40m",
        ),
    ];
    for (index, (name, hours, total)) in (0_u8..).zip(tasks) {
        let last = index == 4;
        let y = if last {
            250.6
        } else {
            88.4 + 22.05 * f32::from(index)
        };
        tile.row(y, LEFT + 1., 426.);
        let face = if last { SemiBold } else { Regular };
        tile.write(48., y + 6., (8.5, face), name, page.tx);
        for (index, hour) in (0_u8..).zip(hours) {
            let colour = if hour == "–" { page.b4 } else { page.tx };
            tile.write_mid(day(index), y + 6.3, (8., Mono), hour, colour);
        }
        tile.write_to(418., y + 6.3, (8., Mono), total, page.tx);
    }
}

/// The running timer: `0:42:10`, its last digit rolling, and who works on the task.
fn timer(tile: &mut Tile<'_, '_>, t: f32) {
    let page = tile.page;
    let whole = area(LEFT, TOP, INSIDE, 29.6);
    tile.fill(2, whole, 7., page.card);
    tile.edge(3, whole, 7., rgb(GREEN).opacity(0.25));
    tile.disc(4, 51., 47.8, 3., rgb(GREEN));
    tile.write(60., 43., (7.5, Mono), "WEB-101", page.mu);
    let task = "Design the new pricing page";
    let reach = tile.write(97.5, 42.3, (8.5, Regular), task, page.tx);
    let faces = [(0., page.acc), (8., rgb(PINK))];
    for ((place, colour), shown) in faces.into_iter().zip(score::faces(t)) {
        let x = 97.5 + reach + 14. + place + 8. * (1. - shown);
        let at = (tile.x + x, tile.y + 47.8);
        tile.stage.faded(shown, |stage| {
            stage.disc(4, at, 6.5, page.card);
            stage.disc(5, at, 5.5, colour);
        });
    }
    let (seconds, rolled) = score::timer(t);
    let style = (12., Mono);
    let y = 40.;
    let last = 384. - 7.2;
    tile.write(384. - 50.4, y, style, "0:42:1", page.tx);
    let now = u32::from(seconds);
    if rolled < 1. {
        let before = digit(now + 9);
        let (x, top) = (tile.x + last, tile.y + y - 5. * rolled);
        tile.stage.faded(1. - rolled, |stage| {
            let words = Words {
                at: (x, top),
                size: 12.,
                face: Mono,
            };
            stage.words(words, before, page.tx);
        });
    }
    let (x, top) = (tile.x + last, tile.y + y + 5. * (1. - rolled));
    tile.stage.faded(rolled, |stage| {
        let words = Words {
            at: (x, top),
            size: 12.,
            face: Mono,
        };
        stage.words(words, digit(now), page.tx);
    });
    tile.fill(4, area(390., 40.7, 28., 14.), 4., page.bad_bg);
    tile.write_mid(404., 43.2, (7., Regular), "Stop", page.bad_fg);
}
