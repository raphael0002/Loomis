//! One person's work: the figures, when and where their time went, their tasks and the log of
//! what they did (`People.dc.html`, the person page).
use domain::{
    Day, IssueId, UsualRange, WIP_LIMIT, agreed_minutes, day_clock_text, duration_text, percent_of,
};
use gpui_kit::{
    AnyElement, Div, FontWeight, Rgba, Role, SharedString, Stateful, Window, div, prelude::*,
    relative,
};
use protocol::{PersonReport, WorkEvent, WorkEventKind, WorkedTask};

use super::{
    super::{
        super::{
            Workspace,
            mine::Target,
            pager::{self, Listed, Paging},
            planning::{clock_at, date_text, day_at, day_heading},
            reports::hours,
            sprints::dates,
            status,
        },
        ask, kit,
    },
    Mark, NARROW, Named, SMALL, Tab, between, cover, figure, percent, period, pieces, span, tasks,
    week_text,
};
use crate::{
    components::{
        charts::{
            THIN,
            area::{Area, Line, Look, Step, grid},
            card,
            donut::{self, Donut, Part},
            heat::Heat,
            legend,
        },
        segmented::{self, Size},
    },
    icons::Icon,
    motion,
    scale::px,
    theme::{self, Palette, StatusLook},
    ui::{
        self,
        tokens::{self, PageColors},
    },
};

const TABS: [(Tab, &str, &str); 3] = [
    (Tab::Overview, "Overview", "work-tab-overview"),
    (Tab::Work, "Work", "work-tab-work"),
    (Tab::Log, "Activity log", "work-tab-log"),
];
/// The most projects the ring names; the rest go together.
const SLICES: usize = 5;
/// The hours always on the map, from the first to past the last.
const DAY: (usize, usize) = (8, 19);
const WEEKDAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

pub(super) fn render(
    this: &Workspace,
    user: domain::UserId,
    width: f32,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let who = Named::of(this, user);
    let Some(work) = &this.work else {
        return div();
    };
    let head = kit::paged(p, |page| header(this, &who, p, page, window, cx));
    let body = div().child(head);
    let retry =
        move |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| this.ask_person(user, cx);
    if let Some(waiting) =
        ask::waiting(&work.one, ("worker-waiting", "this page"), &page, retry, cx)
    {
        return body.child(kit::card(&page).child(waiting));
    }
    let Some(report) = work.one.here() else {
        return body;
    };
    let tabs = kit::paged(p, |page| tabs(this, &who, report, p, page, cx));
    let body = body.child(tabs);
    match work.tab {
        Tab::Overview => {
            let strip = kit::paged(p, |_| figures(report, work.weeks, width, p));
            let weeks = kit::paged(p, |page| weeks_card(report, width, page, window, cx));
            let went = kit::paged(p, |page| {
                projects_card(this, report, work.weeks, page, window, cx)
            });
            let clock = kit::paged(p, |page| clock_card(report, width, page, window, cx));
            let ranges = kit::paged(p, |page| ranges_card(report, page));
            let first = [weeks.into_any_element(), went.into_any_element()];
            let second = [clock.into_any_element(), ranges.into_any_element()];
            body.child(motion::rise_over("worker-in", strip, 0, motion::RISE))
                .child(motion::rise_over(
                    "worker-in-weeks",
                    card::row([1.9, 1.], width, first),
                    30,
                    motion::RISE,
                ))
                .child(motion::rise_over(
                    "worker-in-clock",
                    card::row([1.9, 1.], width, second),
                    60,
                    motion::RISE,
                ))
        }
        Tab::Work => body.child(kit::paged(p, |page| {
            task_table(this, (report, work.paging), width <= NARROW, page, cx)
        })),
        Tab::Log => body.child(kit::paged(p, |page| log(this, report, width, page, cx))),
    }
}

/// Who they are: their picture, name and a line.
fn title(who: &Named, line: &str, p: &Palette, page: &PageColors) -> Div {
    div()
        .flex_1()
        .min_w(px(240.))
        .flex()
        .items_center()
        .gap(px(14.))
        .child(ui::avatar(&who.name, who.slot, 46., p))
        .child(
            div()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .id("worker-name")
                        .debug_selector(|| "worker-name".to_owned())
                        .role(Role::Heading)
                        .aria_label(who.name.clone())
                        .truncate()
                        .text_size(px(22.))
                        .line_height(px(28.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(who.name.clone()),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(13.))
                        .text_color(page.mu)
                        .child(line.to_owned()),
                ),
        )
}

/// The ways to reach them: a message, a call.
fn reach(
    this: &Workspace,
    who: &Named,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> [Option<Stateful<Div>>; 2] {
    let person = this.work.as_ref().and_then(|work| work.person);
    let talk = person.filter(|user| this.may_message(*user)).map(|user| {
        let press = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
            this.message_person(user, window, cx);
        };
        kit::button(
            "work-message",
            format!("Message {}", who.name),
            page,
            press,
            cx,
        )
        .child(ui::icon(Icon::Chat, 15., page.tx))
        .child("Message")
    });
    let call = person.filter(|user| this.may_call(*user)).map(|user| {
        let press = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
            this.call_person(user, window, cx);
        };
        kit::button("work-call", format!("Call {}", who.name), page, press, cx)
            .child(ui::icon(Icon::Phone, 15., page.tx))
            .child("Call")
    });
    [talk, call]
}

/// People › their name, who they are, who can see the page, and the period.
fn header(
    this: &Workspace,
    who: &Named,
    p: &Palette,
    page: &PageColors,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Div {
    let others = this.work_level() > domain::Level::Own;
    let leave = |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
        this.leave_worker(window, cx);
    };
    let back = others.then(|| {
        kit::cell_button("work-back", "Back to People", page, leave, cx)
            .h(px(26.))
            .ml(px(-5.))
            .px(px(4.))
            .text_color(page.mu)
            .child(ui::icon(Icon::ArrowLeft, 14., page.mu))
            .child("People")
    });
    let crumbs = div()
        .flex()
        .items_center()
        .gap(px(4.))
        .text_size(px(13.))
        .text_color(page.mu)
        .map(|crumbs| match back {
            Some(back) => crumbs
                .child(back)
                .child(ui::icon(Icon::Chevron, 12., page.mu))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(page.tx2)
                        .child(who.name.clone()),
                ),
            None => crumbs.child(ui::breadcrumb(
                "work-crumbs",
                [this.title.clone()],
                "People",
                page,
            )),
        });
    let member = this.work.as_ref().and_then(|work| work.person);
    let member = member.and_then(|user| {
        let model = this.engine.model();
        let week = model.member(user)?.week_minutes;
        Some((week, status::line(&model.status(user))))
    });
    let (week, now) = member.unzip();
    let line: Vec<String> = [who.title.clone()]
        .into_iter()
        .filter(|title| !title.is_empty())
        .chain(week.map(week_text))
        .chain(now)
        .collect();
    let access = kit::button(
        "work-access",
        "Who can see this",
        page,
        Workspace::open_access,
        cx,
    )
    .child(ui::icon(Icon::Eye, 15., page.tx))
    .child("Who can see this");
    let [talk, call] = reach(this, who, page, cx);
    div().flex().flex_col().gap(px(10.)).child(crumbs).child(
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(16.))
            .gap_y(px(12.))
            .child(title(who, &line.join(" · "), p, page))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(10.))
                    .children(talk)
                    .children(call)
                    .child(access)
                    .children(period(this, page, window, cx)),
            ),
    )
}

fn tabs(
    this: &Workspace,
    who: &Named,
    report: &PersonReport,
    p: &Palette,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let Some(work) = &this.work else {
        return div();
    };
    let all = report.tasks.len();
    let track = segmented::track("work-tabs", "Parts of the page", Size::Large, p.mode).children(
        TABS.iter()
            .zip(&work.tabs)
            .map(|(&(tab, name, id), focus)| {
                let count = (tab == Tab::Work && all > 0).then_some(all);
                let label = count.map_or_else(|| name.to_owned(), |n| format!("{name}, {n} tasks"));
                segmented::tab(
                    id.into(),
                    label,
                    work.tab == tab,
                    focus,
                    Size::Large,
                    p.mode,
                )
                .gap(px(7.))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(work) = &mut this.work {
                        work.tab = tab;
                    }
                    cx.notify();
                }))
                .child(name)
                .children(count.map(|n| {
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(page.mu)
                        .font_features(theme::tabular())
                        .child(n.to_string())
                }))
            }),
    );
    let me = this.engine.model().me() == report.work.user;
    let note = if me {
        "This is your own page, with the same numbers others see here.".to_owned()
    } else {
        format!("{} sees this same page about their own work.", who.first())
    };
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_x(px(16.))
        .gap_y(px(8.))
        .child(track)
        .child(
            div()
                .min_w_0()
                .text_size(px(12.5))
                .text_color(page.mu)
                .child(note),
        )
}

fn figures(report: &PersonReport, weeks: u16, width: f32, p: &Palette) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let work = &report.work;
    let agreed = agreed_minutes(work.week_minutes, weeks);
    let logged = work.minutes();
    let of_agreed = percent_of(logged, agreed).map_or_else(String::new, |share| {
        format!("{} of {}", percent(share), hours(agreed.into()))
    });
    let (finished, before) = (work.done.finished, work.finished_before);
    let all = i64::from(finished) + i64::from(before);
    let on_time = work.done.on_time_percent();
    let usual = report.usual.on_time;
    let detail = usual.map_or_else(
        || {
            format!(
                "{} of {} with a due date",
                work.done.on_time, work.done.dated
            )
        },
        |range| format!("Usual {}", between(range, percent)),
    );
    let ticks = usual.map_or_else(Vec::new, |range| {
        [range.low, range.high]
            .map(|end| (ui::share(end.into(), 100), page.tx2))
            .to_vec()
    });
    let limit = u32::try_from(WIP_LIMIT).unwrap_or(u32::MAX);
    let cells = vec![
        figure(
            ("Hours logged", hours(logged.into()), of_agreed),
            Mark::Trend(work.weeks.clone()),
            width,
            p,
        ),
        figure(
            (
                "Tasks finished",
                finished.to_string(),
                format!("{before} the {weeks} weeks before"),
            ),
            Mark::Bar(
                vec![
                    (ui::share(finished.into(), all) * 0.99, page.acc),
                    (ui::share(before.into(), all) * 0.99, page.b4),
                ],
                Vec::new(),
            ),
            width,
            p,
        ),
        figure(
            (
                "Finished on time",
                on_time.map_or_else(|| "–".to_owned(), percent),
                detail,
            ),
            Mark::Bar(
                vec![(ui::share(on_time.unwrap_or(0).into(), 100), page.acc)],
                ticks,
            ),
            width,
            p,
        ),
        figure(
            (
                "Working on now",
                tasks(work.doing),
                format!("Limit is {limit}"),
            ),
            Mark::Bar(pieces(work.doing, limit.max(work.doing), &page), Vec::new()),
            width,
            p,
        ),
    ];
    let strip = ui::strip("worker-strip", p)
        .role(Role::Group)
        .aria_label("This period");
    ui::two_by_two(strip, cells)
}

/// Hours in each of the last eight weeks, against the agreed ones.
fn weeks_card(
    report: &PersonReport,
    width: f32,
    page: &PageColors,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let agreed = u32::from(report.work.week_minutes);
    let most = report.trend.iter().copied().max().unwrap_or(0).max(agreed);
    // Four even steps of whole hours, with some room over the highest week.
    let top = (u64::from(most).div_ceil(60) + 1).div_ceil(4).max(1) * 4;
    let whole = i64::try_from(top * 60).unwrap_or(i64::MAX);
    let point = |minutes: u32| Some((ui::share(minutes.into(), whole), duration_text(minutes)));
    let count = u16::try_from(report.trend.len()).unwrap_or(0);
    let first = domain::period_start(report.today, count);
    let steps = (0..count).map(|week| {
        let from = first.plus(7 * i32::from(week));
        Step {
            short: date_text(from, report.today),
            long: dates(from, from.plus(6)),
        }
    });
    let title = "Hours each week";
    let area = Area {
        id: "worker-weeks-chart",
        label: format!("{title}, the last {count} weeks"),
        play: format!("{}-{:?}", report.work.user, report.trend),
        plot: 194.,
        look: Look::Filled(36.),
        grid: grid(top, |hours| format!("{hours} h")),
        steps: steps.collect(),
        lines: vec![
            Line {
                name: "Logged".into(),
                ink: page.acc,
                points: report.trend.iter().map(|week| point(*week)).collect(),
                quiet: false,
            },
            Line {
                name: "Agreed hours".into(),
                ink: page.mu,
                points: report.trend.iter().map(|_| point(agreed)).collect(),
                quiet: true,
            },
        ],
        over: None,
        thin: width <= THIN,
    };
    let entries = [("Logged", page.acc, false), ("Agreed hours", page.mu, true)];
    let sub = format!("The last {count} weeks, whatever the period");
    let head = card::card_head((title, sub), legend(&entries, page), page);
    card::card("worker-weeks-card", title, page)
        .child(head)
        .child(area.render(page, window, cx))
}

/// The period's time by project, most first.
fn projects_card(
    this: &Workspace,
    report: &PersonReport,
    weeks: u16,
    page: &PageColors,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let title = "Where time went";
    let card = card::card("worker-projects-card", title, page);
    let head = card::card_head((title, "By project"), div(), page);
    if report.projects.is_empty() {
        let text = "No time logged in these weeks.";
        return card
            .child(head)
            .child(card::none("worker-projects-none", text, page));
    }
    let parts: Vec<Part> = {
        let model = this.engine.model();
        let named = |(id, minutes): &(Option<domain::ProjectId>, u32)| {
            let project = id.and_then(|id| model.project(id));
            Part {
                name: project.map_or_else(
                    || SharedString::from("Other projects"),
                    |project| project.name.clone().into(),
                ),
                ink: project.map_or(page.b4, |project| theme::hex(&project.color, page.b4)),
                amount: i64::from(*minutes),
                text: duration_text(*minutes),
            }
        };
        let shown = if report.projects.len() > SLICES {
            SLICES - 1
        } else {
            SLICES
        };
        let rest: u32 = report.projects.iter().skip(shown).map(|(_, m)| m).sum();
        let more = report.projects.len().saturating_sub(shown);
        let rest = (more > 0).then(|| Part {
            name: format!("{more} more").into(),
            ink: page.b4,
            amount: i64::from(rest),
            text: duration_text(rest),
        });
        report
            .projects
            .iter()
            .take(shown)
            .map(named)
            .chain(rest)
            .collect()
    };
    let total = report.work.minutes();
    let donut = Donut {
        id: "worker-projects-ring",
        label: format!("{title}, {} in all", hours(total.into())),
        play: format!("{}-{weeks}-{total}", report.work.user),
        parts,
        total: (hours(total.into()), "logged"),
        look: donut::Look::Over,
    };
    card.child(head).child(donut.render(page, window, cx))
}

/// "9 am", "12 pm".
fn hour_text(hour: usize) -> String {
    match hour % 24 {
        0 => "12 am".to_owned(),
        12 => "12 pm".to_owned(),
        hour if hour < 12 => format!("{hour} am"),
        hour => format!("{} pm", hour - 12),
    }
}

/// The hours the map shows: the working day, and any others with time in them.
pub(super) fn hours_shown(clock: &[[u16; 24]; 7]) -> (usize, usize) {
    let used = |hour: &usize| clock.iter().any(|day| day[*hour] > 0);
    let first = (0..24).find(used).unwrap_or(DAY.0);
    let last = (0..24).rev().find(used).unwrap_or(DAY.1 - 1);
    (first.min(DAY.0), (last + 1).max(DAY.1))
}

/// Their usual day, how much it varies, and the time on days the week leaves free.
fn day_facts(report: &PersonReport, page: &PageColors) -> Div {
    let facts = report.day.map(|day| {
        [
            (
                "Usual day",
                format!(
                    "{} – {}",
                    day_clock_text(day.starts),
                    day_clock_text(day.ends)
                ),
            ),
            ("Start time varies by", duration_text(day.varies.into())),
        ]
    });
    let weekend = match report.weekend {
        0 => "None".to_owned(),
        some => duration_text(some),
    };
    let facts = facts
        .into_iter()
        .flatten()
        .chain([("Weekend work", weekend)])
        .map(|(name, value)| {
            div()
                .id(name)
                .role(Role::Label)
                .aria_label(format!("{name}, {value}"))
                .flex_1()
                .min_w(px(130.))
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(div().text_size(px(12.5)).text_color(page.mu).child(name))
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::MEDIUM)
                        .child(value),
                )
        });
    div()
        .pt(px(12.))
        .border_t_1()
        .border_color(page.line)
        .flex()
        .flex_wrap()
        .gap(px(12.))
        .font_features(theme::tabular())
        .children(facts)
}

/// When their time is logged, in an average week.
fn clock_card(
    report: &PersonReport,
    width: f32,
    page: &PageColors,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let title = "When they work";
    let card = card::card("worker-clock-card", title, page);
    let clock = &report.clock;
    let most = clock.iter().flatten().copied().max().unwrap_or(0);
    if most == 0 {
        let head = card::card_head((title, "From time entries"), div(), page);
        let text = "No time entries with a start time in these weeks.";
        return card
            .child(head)
            .child(card::none("worker-clock-none", text, page));
    }
    let (from, to) = hours_shown(clock);
    let level = |minutes: u16| match minutes {
        0 => 0,
        some => 1 + usize::from((some * 4 - 1) / most).min(3),
    };
    let cells = (from..to).flat_map(|hour| {
        (0..7).map(move |day: usize| {
            let minutes = clock[day][hour];
            let when = format!(
                "{}, {} to {}",
                WEEKDAYS[day],
                hour_text(hour),
                hour_text(hour + 1)
            );
            let text = match minutes {
                0 => format!("{when}: nothing logged"),
                some => format!("{when}: {} in an average week", duration_text(some.into())),
            };
            Some((level(minutes), text))
        })
    });
    let shade = |alpha| -> Rgba { page.acc.opacity(alpha) };
    let shades = Heat {
        id: "worker-clock-map",
        label: format!("{title}, by weekday and hour"),
        days: cells.collect(),
        inks: [page.track, shade(0.25), shade(0.45), shade(0.7), page.acc],
    };
    let (map, said) = shades.render(page, window, cx);
    let sub = said.unwrap_or_else(|| "From time entries, in an average week".to_owned());
    let head = card::card_head((title, sub), div(), page);
    let names = WEEKDAYS.map(|day| {
        div()
            .flex_1()
            .flex()
            .items_center()
            .child(day.chars().take(3).collect::<String>())
    });
    // Every third hour has room for its name on a narrow page.
    let every = if width <= super::NARROW { 3 } else { 1 };
    let marks = (from..to).map(|hour| {
        let hour12 = if hour % 12 == 0 { 12 } else { hour % 12 };
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .justify_center()
            .when((hour - from) % every == 0, |mark| {
                mark.child(hour12.to_string())
            })
    });
    card.child(head)
        .child(
            div()
                .flex()
                .gap(px(8.))
                .h(px(192.))
                .child(
                    div()
                        .w(px(34.))
                        .flex_none()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .text_size(px(12.))
                        .text_color(page.mu)
                        .children(names),
                )
                .child(map),
        )
        .child(
            div()
                .mt(px(-4.))
                .pl(px(42.))
                .flex()
                .gap(px(4.))
                .text_size(px(11.5))
                .text_color(page.mu)
                .font_features(theme::tabular())
                .children(marks),
        )
        .child(day_facts(report, page))
}

/// A measure on its track: the usual range as a band, the person's own as a dot.
fn ranged(
    (name, value, usual): (&'static str, Option<(u32, String)>, Option<UsualRange>),
    top: u32,
    text: impl Fn(u32) -> String,
    page: &PageColors,
) -> Stateful<Div> {
    let at = |value: u32| ui::share(value.into(), top.max(1).into()).min(1.);
    let usual_text = usual.map(|range| format!("Usual {}", between(range, text)));
    let shown = value
        .as_ref()
        .map_or_else(|| "–".to_owned(), |(_, text)| text.clone());
    let label = match &usual_text {
        Some(usual) => format!("{name}, {shown}. {usual}"),
        None => format!("{name}, {shown}"),
    };
    let band = usual.map(|range| {
        div()
            .absolute()
            .top_0()
            .h_full()
            .left(relative(at(range.low)))
            // A range of one value still shows.
            .w(relative((at(range.high) - at(range.low)).max(0.02)))
            .rounded(px(4.))
            .bg(page.acc.opacity(0.3))
    });
    let dot = value.map(|(value, _)| {
        div().absolute().inset_0().px(px(7.)).child(
            div().relative().size_full().child(
                div()
                    .absolute()
                    .top(px(-3.))
                    .left(relative(at(value)))
                    .ml(px(-7.))
                    .size(px(14.))
                    .rounded_full()
                    .border_2()
                    .border_color(page.card)
                    .bg(page.acc),
            ),
        )
    });
    div()
        .id(name)
        .role(Role::Label)
        .aria_label(label)
        .flex()
        .flex_col()
        .gap(px(9.))
        .child(
            div()
                .flex()
                .flex_wrap()
                .justify_between()
                .gap_x(px(8.))
                .text_size(px(13.))
                .child(name)
                .child(div().font_weight(FontWeight::MEDIUM).child(shown)),
        )
        .child(
            div()
                .relative()
                .h(px(8.))
                .rounded(px(4.))
                .bg(page.track)
                .children(band)
                .children(dot),
        )
        .children(usual_text.map(|usual| div().text_size(px(12.)).text_color(page.mu).child(usual)))
}

/// How their finished tasks went, beside what is usual here.
fn ranges_card(report: &PersonReport, page: &PageColors) -> Stateful<Div> {
    let (work, usual) = (&report.work, &report.usual);
    let title = "How work went";
    let sub = if usual.finished.is_some() {
        "The band is the usual range in the workspace"
    } else {
        "A usual range shows once five people have work here"
    };
    let finish = work.done.hours;
    let longest = finish
        .unwrap_or(0)
        .max(usual.to_finish.map_or(0, |range| range.high));
    let reopened = percent_of(work.reopened, work.reopened_of);
    let most = reopened
        .unwrap_or(0)
        .max(usual.reopened.map_or(0, |range| range.high));
    card::card("worker-ranges-card", title, page)
        .gap(px(20.))
        .font_features(theme::tabular())
        .child(card::card_head((title, sub), div(), page))
        .child(ranged(
            (
                "Time to finish a task",
                finish.map(|hours| (hours, span(hours))),
                usual.to_finish,
            ),
            // A quarter more than the longest, so nothing stands at the very end.
            longest + longest / 4,
            span,
            page,
        ))
        .child(ranged(
            (
                "Finished on time",
                work.done
                    .on_time_percent()
                    .map(|share| (share, percent(share))),
                usual.on_time,
            ),
            100,
            percent,
            page,
        ))
        .child(ranged(
            (
                "Reopened after done",
                reopened.map(|share| (share, format!("{} of {}", work.reopened, work.reopened_of))),
                usual.reopened,
            ),
            // Few tasks come back, so the track ends well before 100%.
            (most + most / 4).clamp(20, 100),
            percent,
            page,
        ))
}

/// Opens a task the model holds.
fn opens(this: &Workspace, issue: IssueId) -> bool {
    this.engine.model().issue(issue).is_some()
}

const PAGES: Listed = Listed {
    id: "worker-tasks",
    rows: "tasks",
    turn: |this, to, cx| {
        if let Some(work) = &mut this.work {
            work.paging = to;
            work.scroll.set_offset(gpui_kit::Point::default());
            cx.notify();
        }
    },
};

fn task_table(
    this: &Workspace,
    (report, paging): (&PersonReport, Paging),
    narrow: bool,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    if report.tasks.is_empty() {
        let line = "Tasks they work on, finish or log time on in these weeks appear here.";
        return kit::card(page).child(kit::nothing("No tasks in these weeks", line, page));
    }
    let head = kit::table_head(page)
        .child(kit::wide().child("Task"))
        .child(kit::column(150.).child("Project"))
        .child(kit::column(130.).child("Status"))
        .child(kit::column(90.).child("Time"))
        .child(kit::column(120.).child("Date"));
    let total = u32::try_from(report.tasks.len()).unwrap_or(u32::MAX);
    let paging = paging.within(total);
    let rows: Vec<AnyElement> = (report.tasks.iter())
        .skip(paging.skip() as usize)
        .take(paging.size().into())
        .enumerate()
        .map(|(at, task)| task_row(this, at, task, report.today, page, cx).into_any_element())
        .collect();
    let more = (report.more_tasks > 0).then(|| {
        let text = match report.more_tasks {
            1 => "1 more task isn’t shown: the list is long, or it is in a project you aren’t in."
                .to_owned(),
            n => format!(
                "{n} more tasks aren’t shown: the list is long, or they are in projects you \
                 aren’t in."
            ),
        };
        foot("worker-tasks-more", text, page)
    });
    let pages = pager::foot(PAGES, (paging, total), narrow, page, cx);
    kit::table("worker-tasks", "Tasks", 760., head, rows, page)
        .children(pages)
        .children(more)
}

fn foot(id: &'static str, text: String, page: &PageColors) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Label)
        .aria_label(text.clone())
        .px(px(16.))
        .py(px(11.))
        .border_t_1()
        .border_color(page.line)
        .text_size(px(12.5))
        .line_height(px(18.))
        .text_color(page.mu)
        .child(text)
}

fn task_row(
    this: &Workspace,
    at: usize,
    task: &WorkedTask,
    today: Day,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let model = this.engine.model();
    let project = model.project(task.project);
    let key = project.map_or_else(String::new, |p| format!("{}-{}", p.key, task.number));
    let ink = project.map_or(page.b4, |p| theme::hex(&p.color, page.b4));
    let name = project.map_or_else(String::new, |p| p.name.clone());
    let state = model
        .states()
        .find(|state| state.id == task.state)
        .map(|state| (state.name.clone(), StatusLook::of(state)));
    drop(model);
    let time = match task.minutes {
        0 => "–".to_owned(),
        some => duration_text(some),
    };
    let date = match (task.completed, task.due) {
        (Some(done), _) => format!("Done {}", date_text(done, today)),
        (None, Some(due)) => format!("Due {}", date_text(due, today)),
        (None, None) => "–".to_owned(),
    };
    let status = state.as_ref().map_or("", |(name, _)| name.as_str());
    let label = format!("{key} {}, {name}, {status}, {time}, {date}", task.title);
    let pill = state.map(|(name, look)| {
        let (fill, ink) = page.status_pills[look.slot()];
        div()
            .h(px(24.))
            .px(px(9.))
            .rounded_full()
            .bg(fill)
            .text_color(ink)
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .flex()
            .items_center()
            .child(name)
    });
    let issue = task.issue;
    let press = opens(this, issue).then(|| {
        cover(
            format!("work-task-{at}"),
            format!("Open {label}"),
            None,
            move |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
                this.open_line(Target::Issue(issue), window, cx);
            },
            cx,
        )
    });
    let hov = page.row_hov;
    div()
        .id(SharedString::from(format!("worker-task-{at}")))
        .role(Role::ListItem)
        .aria_label(label)
        .relative()
        .h(px(48.))
        .px(px(16.))
        .when(at > 0, |row| row.border_t_1().border_color(page.line))
        .when(press.is_some(), |row| row.hover(move |row| row.bg(hov)))
        .flex()
        .items_center()
        .text_size(px(13.))
        .font_features(theme::tabular())
        .child(
            kit::wide()
                .gap(px(10.))
                .pr(px(16.))
                .child(
                    div()
                        .w(px(64.))
                        .flex_none()
                        .text_size(px(12.5))
                        .text_color(page.mu)
                        .child(key),
                )
                .child(div().min_w_0().truncate().child(task.title.clone())),
        )
        .child(
            kit::column(150.)
                .gap(px(8.))
                .pr(px(12.))
                .child(div().flex_none().size(px(9.)).rounded(px(3.)).bg(ink))
                .child(div().min_w_0().truncate().child(name)),
        )
        .child(kit::column(130.).children(pill))
        .child(kit::column(90.).child(time))
        .child(kit::column(120.).text_color(page.mu).child(date))
        .children(press)
}

/// An event's icon and what it says before the task's title.
fn event_text(event: &WorkEvent) -> (Icon, String) {
    match event.kind {
        WorkEventKind::Logged => {
            let time = event.minutes.map_or_else(String::new, duration_text);
            (Icon::Clock, format!("Logged {time} on"))
        }
        WorkEventKind::Created => (Icon::Plus, "Created".to_owned()),
        WorkEventKind::Started => (Icon::Play, "Started".to_owned()),
        WorkEventKind::Review => (Icon::Eye, "Sent to review".to_owned()),
        WorkEventKind::Finished => (Icon::Check, "Finished".to_owned()),
        WorkEventKind::Reopened => (Icon::Reset, "Reopened".to_owned()),
        WorkEventKind::Moved => {
            let to = event.state.as_deref();
            let to = to.map_or_else(|| "Moved".to_owned(), |to| format!("Moved to {to}"));
            (Icon::EventStatus, to)
        }
        WorkEventKind::Unknown => (Icon::Dot, "Changed".to_owned()),
    }
}

/// What they did, newest first, by day.
fn log(
    this: &Workspace,
    report: &PersonReport,
    width: f32,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    if report.log.is_empty() {
        let line = "Time they log and changes they make to tasks appear here.";
        return kit::card(page).child(kit::nothing("Nothing in these weeks", line, page));
    }
    let mut rows: Vec<AnyElement> = Vec::new();
    let mut shown = None;
    for (at, event) in report.log.iter().enumerate() {
        let day = day_at(event.at_ms);
        if shown.replace(day) != Some(day) {
            let heading = day_heading(day, report.today);
            rows.push(
                div()
                    .id(SharedString::from(format!("worker-day-{at}")))
                    .role(Role::Heading)
                    .aria_label(heading.clone())
                    .px(px(16.))
                    .pt(px(if at == 0 { 14. } else { 18. }))
                    .pb(px(6.))
                    .when(at > 0, |head| head.border_t_1().border_color(page.line))
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(page.mu)
                    .child(heading)
                    .into_any_element(),
            );
        }
        rows.push(event_row(this, at, event, width, page, cx).into_any_element());
    }
    let more = report.more_log.then(|| {
        let text = "Older ones aren’t shown.";
        foot("worker-log-more", text.to_owned(), page)
    });
    kit::card(page)
        .overflow_hidden()
        .child(
            div()
                .id("worker-log")
                .role(Role::List)
                .aria_label("Activity log")
                .pb(px(8.))
                .children(rows),
        )
        .children(more)
}

fn event_row(
    this: &Workspace,
    at: usize,
    event: &WorkEvent,
    width: f32,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let (icon, what) = event_text(event);
    let clock = clock_at(event.at_ms);
    let project = this
        .engine
        .model()
        .project(event.project)
        .map_or_else(String::new, |project| project.name.clone());
    let label = format!("{clock}, {what} {}, {project}", event.title);
    let issue = event.issue;
    let press = opens(this, issue).then(|| {
        cover(
            format!("work-event-{at}"),
            format!("Open {}", event.title),
            None,
            move |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
                this.open_line(Target::Issue(issue), window, cx);
            },
            cx,
        )
    });
    let hov = page.row_hov;
    div()
        .id(SharedString::from(format!("worker-event-{at}")))
        .role(Role::ListItem)
        .aria_label(label)
        .relative()
        .min_h(px(44.))
        .px(px(16.))
        .py(px(6.))
        .when(press.is_some(), |row| row.hover(move |row| row.bg(hov)))
        .flex()
        .items_center()
        .gap(px(12.))
        .text_size(px(13.))
        .child(
            div()
                .w(px(38.))
                .flex_none()
                .text_size(px(12.5))
                .text_color(page.mu)
                .font_features(theme::tabular())
                .child(clock),
        )
        .child(
            div()
                .flex_none()
                .size(px(28.))
                .rounded(px(8.))
                .bg(page.track)
                .flex()
                .items_center()
                .justify_center()
                .child(ui::icon(icon, 14., page.tx2)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .gap(px(5.))
                .child(div().flex_none().text_color(page.tx2).child(what))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .child(event.title.clone()),
                ),
        )
        .when(width > SMALL, |row| {
            row.child(
                div()
                    .flex_none()
                    .max_w(px(160.))
                    .truncate()
                    .text_size(px(12.5))
                    .text_color(page.mu)
                    .child(project),
            )
        })
        .children(press)
}
