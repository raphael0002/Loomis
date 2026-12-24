//! What falls due in this person's next two weeks and which projects it is for, between the
//! figures and the toolbar of My tasks (`MyTasks.dc.html`, "Your next two weeks", "By project").
use std::rc::Rc;

use client::Model;
use domain::{Day, plan_days, planned_on};
use gpui_kit::{Div, FontWeight, Rgba, Role, SharedString, Stateful, Window, div, prelude::*};

use super::{
    super::{
        Workspace,
        planning::{WEEKDAYS, date_text, weekday},
    },
    task::Mine,
    work::{Shown, Work},
};
use crate::{
    components::charts::{
        THIN,
        card::{self, card, card_head, none, row},
        donut::{self, Donut},
        stacked::{Bar, Part, Pick, Stacked},
    },
    icons::Icon,
    motion,
    scale::px,
    theme::{self, Palette, wave::zone},
    ui::{
        self,
        tokens::{self, PageColors},
    },
};

/// What a full bar holds, unless a day has more (`max: 9`).
const FULL: u32 = 9;
/// The pieces a bar is cut in at most; the last stands for the tasks that are left.
const PIECES: usize = 6;

/// One task's piece of a day.
struct Piece {
    name: SharedString,
    /// Its project's colour; `None` for what stands for several tasks.
    colour: Option<String>,
    late: bool,
    amount: u32,
}

struct Slice {
    name: SharedString,
    colour: String,
    amount: u32,
}

/// The charts' figures: points, or tasks while none of them has an estimate.
#[derive(Default)]
pub(super) struct Plan {
    days: Vec<(Day, Vec<Piece>)>,
    projects: Vec<Slice>,
    estimated: bool,
}

/// The first pieces of a day, and one for all those that do not fit.
fn cut(mut pieces: Vec<Piece>) -> Vec<Piece> {
    if pieces.len() > PIECES {
        let rest = pieces.split_off(PIECES - 1);
        pieces.push(Piece {
            name: format!("{} more", rest.len()).into(),
            colour: None,
            late: rest.iter().all(|piece| piece.late),
            amount: rest.iter().map(|piece| piece.amount).sum(),
        });
    }
    pieces
}

impl Plan {
    /// Reads `open`, this person's open tasks, as of `today`.
    pub(super) fn of(model: &Model, open: &[&Mine], today: Day) -> Self {
        let estimated = open
            .iter()
            .any(|task| task.issue.estimate.is_some_and(|n| n > 0));
        let size = |task: &Mine| {
            if estimated {
                u32::from(task.issue.estimate.unwrap_or(0))
            } else {
                1
            }
        };
        let dues: Vec<Day> = open.iter().filter_map(|task| task.issue.due).collect();
        let days = plan_days(today, &model.calendar().calendar(), &dues)
            .into_iter()
            .map(|day| {
                let due = open
                    .iter()
                    .filter(|task| planned_on(task.issue.due, day, today) && size(task) > 0);
                let pieces = due.map(|task| Piece {
                    name: task.issue.title.clone().into(),
                    colour: Some(task.project.color.clone()),
                    late: task.issue.due.is_some_and(|due| due < today),
                    amount: size(task),
                });
                (day, cut(pieces.collect()))
            })
            .collect();
        let mut projects: Vec<Slice> = Vec::new();
        let mut ids = Vec::new();
        for task in open.iter().filter(|task| size(task) > 0) {
            let at = ids.iter().position(|id| *id == task.project.id);
            let at = at.unwrap_or_else(|| {
                ids.push(task.project.id);
                projects.push(Slice {
                    name: task.project.name.clone().into(),
                    colour: task.project.color.clone(),
                    amount: 0,
                });
                projects.len() - 1
            });
            projects[at].amount += size(task);
        }
        projects.sort_by(|a, b| b.amount.cmp(&a.amount).then_with(|| a.name.cmp(&b.name)));
        Self {
            days,
            projects,
            estimated,
        }
    }

    /// "5 points", "1 task".
    fn said(&self, n: u32) -> String {
        let unit = if self.estimated { "point" } else { "task" };
        let s = if n == 1 { "" } else { "s" };
        format!("{n} {unit}{s}")
    }
}

/// "Mon" of a day.
fn short(day: Day) -> &'static str {
    let name = usize::try_from(weekday(day))
        .ok()
        .and_then(|at| WEEKDAYS.get(at));
    name.and_then(|name| name.get(..3)).unwrap_or_default()
}

fn ink(colour: &str, p: &Palette) -> Rgba {
    tokens::series(theme::hex(colour, p.accent), p.mode)
}

/// The day the list is narrowed to, and the way back to all of them.
fn chosen(day: Day, today: Day, page: &PageColors, cx: &mut Context<Workspace>) -> Stateful<Div> {
    let name = if day == today {
        "Today and overdue".to_owned()
    } else {
        format!("{}, {}", short(day), date_text(day, today))
    };
    div()
        .id("work-day")
        .debug_selector(|| "work-day".to_owned())
        .role(Role::Button)
        .aria_label(format!("{name}, show every day"))
        .tab_index(0)
        .flex_none()
        .h(px(28.))
        .pl(px(10.))
        .pr(px(8.))
        .rounded(px(8.))
        .border_1()
        .border_color(page.info_bg)
        .focus_visible(|button| button.border_color(tokens::FOCUS_RING))
        .bg(page.info_bg)
        .hover(|button| button.opacity(0.85))
        .flex()
        .items_center()
        .gap(px(6.))
        .cursor_pointer()
        .text_size(px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(page.info_fg)
        .on_click(cx.listener(|this, _, window, cx| {
            this.plan_day(None, cx);
            this.focus_mine(window, cx);
        }))
        .child(name)
        .child(ui::icon(Icon::Cancel, 12., page.info_fg))
}

/// The points due each day; a press on a day narrows the tasks to it.
fn plan_card(
    (plan, day): (&Plan, Option<Day>),
    (today, width): (Day, f32),
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let title = "Your next two weeks";
    let sub = if plan.estimated {
        "Points due each day. Click a day to see only its tasks."
    } else {
        "Tasks due each day. Click a day to see only its tasks."
    };
    let total = |pieces: &[Piece]| pieces.iter().map(|piece| piece.amount).sum::<u32>();
    let longest = plan.days.iter().map(|(_, pieces)| total(pieces)).max();
    let full = longest.unwrap_or(0).max(FULL);
    let bars = plan.days.iter().map(|(day, pieces)| {
        let now = *day == today;
        let name = usize::try_from(weekday(*day))
            .ok()
            .and_then(|at| WEEKDAYS.get(at));
        Bar {
            short: if now {
                "Today".into()
            } else {
                format!("{} {}", short(*day), day.ymd().2).into()
            },
            long: if now {
                "Today and overdue".to_owned()
            } else {
                format!("{}, {}", name.unwrap_or(&""), date_text(*day, today))
            },
            today: now,
            total: plan.said(total(pieces)),
            parts: pieces
                .iter()
                .map(|piece| Part {
                    name: piece.name.clone(),
                    ink: match &piece.colour {
                        _ if piece.late => tokens::MARK_LATE,
                        Some(colour) => ink(colour, p),
                        None => page.mu2,
                    },
                    share: ui::share(piece.amount.into(), full.into()),
                    text: plan.said(piece.amount),
                })
                .collect(),
        }
    });
    let days: Vec<Day> = plan.days.iter().map(|(day, _)| *day).collect();
    let on = day.and_then(|day| days.iter().position(|shown| *shown == day));
    let go = cx.listener(move |this, at: &usize, _, cx| {
        this.plan_day(days.get(*at).copied(), cx);
    });
    let chart = Stacked {
        id: "work-days",
        label: sub.to_owned(),
        play: String::new(),
        bars: bars.collect(),
        plot: 112.,
        goal: None,
        none: "nothing due",
        sparse: width <= THIN,
        pick: Some(Pick {
            on,
            go: Rc::new(move |at, window, cx| go(&at, window, cx)),
        }),
    };
    let right = div().children(day.map(|day| chosen(day, today, &page, cx)));
    card("work-plan", title, &page)
        .h_full()
        .child(card_head((title, sub), right, &page))
        .child(chart.render(&page, window, cx))
}

/// The open work by project.
fn split_card(
    plan: &Plan,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let title = "By project";
    let shell = card("work-split", title, &page)
        .h_full()
        .child(card::title(title, &page));
    if plan.projects.is_empty() {
        return shell.child(none("work-split-empty", "Nothing open.", &page));
    }
    let said = |n: u32| {
        if plan.estimated {
            format!("{n} {}", if n == 1 { "pt" } else { "pts" })
        } else {
            plan.said(n)
        }
    };
    let ring = Donut {
        id: "work-projects",
        label: "Open work by project".to_owned(),
        play: String::new(),
        total: (
            said(plan.projects.iter().map(|slice| slice.amount).sum()),
            "open work",
        ),
        parts: plan
            .projects
            .iter()
            .map(|slice| donut::Part {
                name: slice.name.clone(),
                ink: ink(&slice.colour, p),
                amount: slice.amount.into(),
                text: said(slice.amount),
            })
            .collect(),
        look: donut::Look::Small,
    };
    shell.child(
        div()
            .flex_1()
            .flex()
            .items_center()
            .child(ring.render(&page, window, cx)),
    )
}

/// Both cards, unless the toolbar's button hides them.
pub(super) fn render(
    work: &Work,
    (today, width): (Day, f32),
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    if !work.charts.0 {
        return None;
    }
    let Shown { plan, .. } = work.shown();
    let days = zone("work-plan", p, |p| {
        plan_card((plan, work.day), (today, width), p, window, cx)
    });
    let split = zone("work-split", p, |p| split_card(plan, p, window, cx));
    let cells = [
        motion::rise_over("work-plan-in", days, 0, 300).into_any_element(),
        motion::rise_over("work-split-in", split, 40, 300).into_any_element(),
    ];
    Some(row([1.45, 1.], width, cells))
}
