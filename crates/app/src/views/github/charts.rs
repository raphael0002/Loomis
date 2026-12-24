//! Pull requests opened and merged each week, and the linked commits day by day
//! (`GitHub.dc.html:120-146`).
use std::collections::BTreeMap;

use domain::{Day, axis_top, daily_counts, heat_level, week_start, weekly_throughput};
use gpui_kit::{AnyElement, App, Div, Rgba, Stateful, Window, div, prelude::*};
use protocol::{GitKind, GitState};

use super::{
    super::{
        insights::week_starts,
        planning::{WEEKDAYS, date_text, day_at, today},
        sprints::dates,
    },
    activity::Link,
};
use crate::{
    components::charts::{
        THIN,
        area::{self, Area, Line, Look, Step},
        card::{card, card_head, row},
        heat::{self, Heat},
        legend,
    },
    motion,
    scale::px,
    theme::{Palette, wave::zone},
    ui::{
        self,
        tokens::{self, PageColors},
    },
};

const WEEKS: u16 = 8;
/// The commit map's weeks, this one last.
const MAP_WEEKS: i32 = 13;

/// The days things happened on. A pull request or commit that names two tasks has two links and
/// counts once.
pub(super) struct Seen {
    today: Day,
    opened: Vec<Day>,
    pub(super) merged: Vec<Day>,
    commits: Vec<Day>,
}

impl Seen {
    pub(super) fn of(links: &[Link]) -> Self {
        let mut pulls = BTreeMap::new();
        let mut commits = BTreeMap::new();
        for link in links {
            let key = (link.repo, link.external.as_str());
            let changed = day_at(link.updated_ms);
            match link.kind {
                // Its link is made when GitHub first says it is there.
                GitKind::Pull => {
                    let seen = link.id.made_ms().map_or(changed, day_at);
                    let (opened, merged) = pulls.entry(key).or_insert((seen, None));
                    *opened = seen.min(*opened);
                    if link.state == GitState::Merged {
                        *merged = Some(changed);
                    }
                }
                GitKind::Commit => {
                    let first = commits.entry(key).or_insert(changed);
                    *first = changed.min(*first);
                }
                GitKind::Branch | GitKind::Unknown => {}
            }
        }
        Self {
            today: today(),
            opened: pulls.values().map(|(opened, _)| *opened).collect(),
            merged: pulls.values().filter_map(|(_, merged)| *merged).collect(),
            commits: commits.into_values().collect(),
        }
    }

    /// Merged in each of the last eight weeks.
    pub(super) fn merged_weekly(&self) -> Vec<u32> {
        weekly_throughput(&self.merged, self.today, WEEKS)
    }
}

/// None, then few to most, as the design's greens for 2, 4, 6 and 8 commits.
fn inks(page: &PageColors) -> [Rgba; 5] {
    let green = |alpha| tokens::MARK_DONE.opacity(alpha);
    [
        page.track,
        green(0.415),
        green(0.61),
        green(0.805),
        green(1.),
    ]
}

fn pulls_card(
    seen: &Seen,
    thin: bool,
    p: &Palette,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let opened = weekly_throughput(&seen.opened, seen.today, WEEKS);
    let merged = seen.merged_weekly();
    let top = axis_top(
        opened
            .iter()
            .chain(&merged)
            .copied()
            .max()
            .unwrap_or(0)
            .into(),
    );
    let whole = i64::try_from(top).unwrap_or(i64::MAX);
    let line = |name: &'static str, ink, weeks: &[u32]| Line {
        name: name.into(),
        ink,
        points: weeks
            .iter()
            .map(|n| Some((ui::share((*n).into(), whole), n.to_string())))
            .collect(),
        quiet: false,
    };
    let chart = Area {
        id: "git-weeks",
        label: "Opened and merged, week by week".to_owned(),
        play: "weeks".to_owned(),
        plot: 158.,
        look: Look::Filled(24.),
        grid: area::grid(top, |n| n.to_string()),
        steps: week_starts(seen.today)
            .into_iter()
            .map(|day| {
                let day = date_text(day, seen.today);
                Step {
                    long: format!("Week of {day}"),
                    short: day,
                }
            })
            .collect(),
        lines: vec![
            line("Opened", page.mu2, &opened),
            line("Merged", tokens::MARK_DONE, &merged),
        ],
        over: None,
        thin,
    };
    let names = [
        ("Opened", page.mu2, false),
        ("Merged", tokens::MARK_DONE, false),
    ];
    card("git-opened-merged", "Opened and merged", &page)
        .h_full()
        .child(card_head(
            ("Opened and merged", "Pull requests each week"),
            legend(&names, &page),
            &page,
        ))
        .child(chart.render(&page, window, cx))
}

fn commits_card(seen: &Seen, p: &Palette, window: &mut Window, cx: &mut App) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let first = week_start(seen.today).plus(7 * (1 - MAP_WEEKS));
    let counts = daily_counts(&seen.commits, first, seen.today);
    let total: u32 = counts.iter().sum();
    let mut days: Vec<_> = counts
        .iter()
        .zip(0..)
        .map(|(n, at)| {
            let commits = match n {
                0 => "no commits".to_owned(),
                1 => "1 commit".to_owned(),
                _ => format!("{n} commits"),
            };
            let name = usize::try_from(at % 7).map_or("", |day| WEEKDAYS[day]);
            let date = date_text(first.plus(at), seen.today);
            let text = format!("{}, {date}: {commits}", &name[..3]);
            Some((heat_level(*n), text))
        })
        .collect();
    // The rest of this week is still to come.
    days.resize_with(days.len().next_multiple_of(7), || None);
    let inks = inks(&page);
    let map = Heat {
        id: "git-commits-map",
        label: format!("Commits each day for the last {MAP_WEEKS} weeks, {total} in all"),
        days,
        inks,
    };
    let (map, said) = map.render(&page, window, cx);
    let sub = said.unwrap_or_else(|| format!("{total} on tasks in the last {MAP_WEEKS} weeks"));
    card("git-commits", "Commits", &page)
        .h_full()
        .child(card_head(("Commits", sub), div(), &page))
        .child(map)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(12.))
                .text_color(page.mu)
                .child(
                    div()
                        .flex_1()
                        .whitespace_nowrap()
                        .child(dates(first, seen.today)),
                )
                .child(heat::scale(&inks, &page)),
        )
}

/// Both cards under the pull requests.
pub(super) fn render(
    seen: &Seen,
    width: f32,
    p: &Palette,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let pulls = zone("git-opened-merged", p, |p| {
        pulls_card(seen, width <= THIN, p, window, cx)
    });
    let commits = zone("git-commits", p, |p| commits_card(seen, p, window, cx));
    let cells: [AnyElement; 2] = [
        motion::rise_over("git-opened-merged-in", pulls, 60, 300).into_any_element(),
        motion::rise_over("git-commits-in", commits, 90, 300).into_any_element(),
    ];
    row([1.9, 1.], width, cells)
}
