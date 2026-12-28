//! Everyone's work: the figures, the people by name, what is planned and what to talk about
//! (`People.dc.html`, the team page).
use std::fmt::Write as _;

use domain::{
    DayLoad, PlannedDay, Talk, WIP_LIMIT, agreed_minutes, day_load, percent_of, worth_a_talk,
};
use gpui_kit::{
    Div, FocusHandle, FontWeight, Role, SharedString, Stateful, Window, div, prelude::*, relative,
    transparent_black,
};
use protocol::{PeopleReport, PersonWork, UsualRanges};

use super::{
    super::{
        super::{
            Workspace,
            conversation::initials,
            insights::tenths_text,
            planning::{day_heading, weekday},
            reports::hours,
        },
        ask, kit,
    },
    Mark, Named, between, cover, figure, percent, period, pieces, span, tasks, week_text,
};
use crate::{
    components::charts::{Walk, card, trend::trend, walk_keys},
    icons::Icon,
    motion,
    scale::px,
    theme::{self, Palette},
    ui::{
        self,
        tokens::{self, PageColors},
    },
};

/// The table's columns after the person, by how much of its width they take.
const COLUMNS: [(&str, f32); 6] = [
    ("Hours", 1.9),
    ("Finished", 1.),
    ("On time", 1.),
    ("Time to finish", 1.4),
    ("In progress", 1.2),
    ("Hours by week", 1.1),
];
/// And the person's.
const PERSON: f32 = 2.45;

pub(super) fn render(
    this: &Workspace,
    width: f32,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let body = div().child(kit::paged(p, |page| header(this, page, window, cx)));
    let Some(work) = &this.work else {
        return body;
    };
    let retry = |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| this.ask_team(cx);
    let about = ("work-waiting", "what people worked on");
    if let Some(waiting) = ask::waiting(&work.team, about, &page, retry, cx) {
        return body.child(kit::card(&page).child(waiting));
    }
    let Some(report) = work.team.here() else {
        return body;
    };
    let people: Vec<(Named, &PersonWork)> = report
        .people
        .iter()
        .map(|work| (Named::of(this, work.user), work))
        .collect();
    if people.is_empty() {
        let line = "Logged time and tasks appear here once people have some.";
        let nothing = kit::nothing("No work in these weeks", line, &page);
        return body.child(kit::card(&page).child(nothing));
    }
    let weeks = work.weeks;
    let strip = kit::paged(p, |_| figures(&people, weeks, width, p));
    let table = kit::paged(p, |page| {
        table(this, report, &people, &work.rows, p, page, cx)
    });
    let planned = kit::paged(p, |page| {
        planned(&people, report.today, p, page, window, cx)
    });
    let talk = kit::paged(p, |page| talk(&people, p, page, cx));
    let under = card::row(
        [1.9, 1.],
        width,
        [planned.into_any_element(), talk.into_any_element()],
    );
    body.child(motion::rise_over("work-figures-in", strip, 0, 300))
        .child(motion::rise_over("work-table-in", table, 30, 300))
        .child(motion::rise_over("work-under-in", under, 60, 300))
}

/// Workspace › People, the title with who can see the page, the period and Export.
fn header(
    this: &Workspace,
    page: &PageColors,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Div {
    let access = kit::button(
        "work-access",
        "Who can see this",
        page,
        Workspace::open_access,
        cx,
    )
    .h(px(26.))
    .gap(px(6.))
    .px(px(9.))
    .rounded_full()
    .text_size(px(12.))
    .font_weight(FontWeight::NORMAL)
    .text_color(page.tx3)
    .child(ui::icon(Icon::DatesLocked, 12., page.tx3))
    .child("Who can see this");
    let exporting = this.work.as_ref().is_some_and(|work| work.exporting);
    let press = |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| this.export_work(cx);
    let export = kit::button("work-export", "Export", page, press, cx)
        .child(ui::icon(Icon::Export, 15., page.tx))
        .child(if exporting { "Exporting…" } else { "Export" });
    div()
        .flex()
        .flex_wrap()
        .items_end()
        .gap_x(px(16.))
        .gap_y(px(12.))
        .child(
            div()
                .flex_1()
                .min_w(px(240.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(ui::breadcrumb(
                    "work-crumbs",
                    [this.title.clone()],
                    "People",
                    page,
                ))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_x(px(10.))
                        .gap_y(px(8.))
                        .child(
                            div()
                                .id("work-title")
                                .role(Role::Heading)
                                .aria_label("People")
                                .text_size(px(24.))
                                .line_height(px(30.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("People"),
                        )
                        .child(access),
                ),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(10.))
                .children(period(this, page, window, cx))
                .child(export),
        )
}

/// What everyone listed did, together.
fn figures(people: &[(Named, &PersonWork)], weeks: u16, width: f32, p: &Palette) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let sum = |of: fn(&PersonWork) -> u32| -> u32 { people.iter().map(|(_, work)| of(work)).sum() };
    let agreed = |work: &PersonWork| agreed_minutes(work.week_minutes, weeks);
    let logged = sum(PersonWork::minutes);
    let whole: u32 = people.iter().map(|(_, work)| agreed(work)).sum();
    let by_week = (0..usize::from(weeks)).map(|at| {
        let each = people.iter().filter_map(|(_, work)| work.weeks.get(at));
        each.sum()
    });
    let (finished, before) = (sum(|w| w.done.finished), sum(|w| w.finished_before));
    let (dated, on_time) = (sum(|w| w.done.dated), sum(|w| w.done.on_time));
    let over = people
        .iter()
        .filter(|(_, work)| work.minutes() > agreed(work));
    let over = u32::try_from(over.count()).unwrap_or(u32::MAX);
    let count = u32::try_from(people.len()).unwrap_or(u32::MAX);
    let on_time_share = percent_of(on_time, dated);
    let of_agreed = percent_of(logged, whole).map_or_else(String::new, |share| {
        format!("{} of agreed hours", percent(share))
    });
    let all = i64::from(finished) + i64::from(before);
    let cells = vec![
        figure(
            ("Hours logged", hours(logged.into()), of_agreed),
            Mark::Trend(by_week.collect()),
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
                on_time_share.map_or_else(|| "–".to_owned(), percent),
                format!("{on_time} of {dated} with a due date"),
            ),
            Mark::Bar(
                vec![(ui::share(on_time.into(), dated.into()), page.acc)],
                Vec::new(),
            ),
            width,
            p,
        ),
        figure(
            (
                "Over agreed hours",
                format!("{over} of {count}"),
                format!("Over {weeks} weeks"),
            ),
            Mark::Bar(pieces(over, count, &page), Vec::new()),
            width,
            p,
        ),
    ];
    let strip = ui::strip("work-strip", p)
        .role(Role::Group)
        .aria_label("Everyone listed, together");
    ui::two_by_two(strip, cells)
}

/// A cell `grow` of the table's width.
fn cell(grow: f32) -> Div {
    div()
        .flex_grow(grow)
        .flex_basis(relative(0.))
        .min_w_0()
        .flex()
        .items_center()
        .pr(px(16.))
}

/// The people by name, and under them the usual range of each measure.
fn table(
    this: &Workspace,
    report: &PeopleReport,
    people: &[(Named, &PersonWork)],
    focus: &[FocusHandle],
    p: &Palette,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let head = kit::table_head(page)
        .child(cell(PERSON).child("Person"))
        .children(COLUMNS.map(|(name, grow)| cell(grow).child(name)));
    let rows = people.iter().zip(focus).enumerate();
    let rows = rows.map(|(at, ((who, work), focus))| {
        row(at, who, work, focus, p, page, cx).into_any_element()
    });
    let usual = usual_row(&report.usual, page).map(IntoElement::into_any_element);
    let rows: Vec<_> = rows.chain(usual).collect();
    let mut foot = String::new();
    if report.usual.finished.is_none() {
        foot.push_str("A usual range for each measure shows once five people have work here. ");
    }
    if !report.quiet.is_empty() {
        let quiet = report.quiet.iter().map(|user| Named::of(this, *user));
        let quiet: Vec<String> = quiet.map(|who| who.first().to_owned()).collect();
        // The write is to a String, which cannot fail.
        let _ = write!(foot, "{}", quiet_text(&quiet));
    }
    kit::table("work-people", "People", 860., head, rows, page).when(!foot.is_empty(), |card| {
        card.child(
            div()
                .id("work-foot")
                .role(Role::Label)
                .aria_label(foot.clone())
                .px(px(16.))
                .py(px(11.))
                .border_t_1()
                .border_color(page.line)
                .text_size(px(12.5))
                .line_height(px(18.))
                .text_color(page.mu)
                .child(foot),
        )
    })
}

/// "Nisha and Kiran have no time or tasks in these weeks, so they aren’t listed."
pub(super) fn quiet_text(names: &[String]) -> String {
    let who = match names {
        [] => return String::new(),
        [one] => {
            return format!("{one} has no time or tasks in these weeks, so they aren’t listed.");
        }
        [first, second] => format!("{first} and {second}"),
        [first, second, more @ ..] if more.len() > 1 => {
            format!("{first}, {second} and {} others", more.len())
        }
        [first, second, last @ ..] => format!("{first}, {second} and {}", last.join("")),
    };
    format!("{who} have no time or tasks in these weeks, so they aren’t listed.")
}

/// How much of the agreed hours `work` holds, in percent.
fn of_agreed(work: &PersonWork) -> Option<u32> {
    let weeks = u16::try_from(work.weeks.len()).ok()?;
    percent_of(work.minutes(), agreed_minutes(work.week_minutes, weeks))
}

/// Who a row is about: their picture and name, what they do and the week they agreed to.
fn person(who: &Named, work: &PersonWork, p: &Palette, page: &PageColors) -> Div {
    let agreed =
        (work.week_minutes != protocol::usual_week()).then(|| week_text(work.week_minutes));
    let under: Vec<String> = [who.title.clone()]
        .into_iter()
        .filter(|title| !title.is_empty())
        .chain(agreed)
        .collect();
    cell(PERSON)
        .gap(px(12.))
        .child(initials(&who.name, who.slot, 36., 12.5, p))
        .child(
            div()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(1.))
                .child(
                    div()
                        .truncate()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::MEDIUM)
                        .child(who.name.clone()),
                )
                .when(!under.is_empty(), |text| {
                    text.child(
                        div()
                            .truncate()
                            .text_size(px(12.5))
                            .text_color(page.mu)
                            .child(under.join(" · ")),
                    )
                }),
        )
}

/// One person: their hours against the agreed ones, then each measure as it is.
fn row(
    at: usize,
    who: &Named,
    work: &PersonWork,
    focus: &FocusHandle,
    p: &Palette,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let user = work.user;
    let share = of_agreed(work).unwrap_or(0);
    let on_time = work.done.on_time_percent();
    let values = [
        work.done.finished.to_string(),
        on_time.map_or_else(|| "–".to_owned(), percent),
        work.done.hours.map_or_else(|| "–".to_owned(), span),
        tasks(work.doing),
    ];
    let label = format!(
        "{}, {} logged, {share}% of the agreed hours, {} finished, {} on time, {} to finish, \
         {} in progress",
        who.name,
        hours(work.minutes().into()),
        values[0],
        values[1],
        values[2],
        values[3],
    );
    let bar = ui::share(share.into(), 100).min(1.);
    let logged = cell(COLUMNS[0].1).child(
        div()
            .w_full()
            .max_w(px(170.))
            .flex()
            .flex_col()
            .gap(px(7.))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(hours(work.minutes().into()))
                    .child(div().text_color(page.mu).child(percent(share))),
            )
            .child(ui::meter(&[(bar, page.acc)], p)),
    );
    let weeks: Vec<i64> = work.weeks.iter().copied().map(i64::from).collect();
    let line = trend(
        format!("work-line-{user}-{}", weeks.len()),
        &weeks,
        28.,
        page.acc,
    );
    let hov = page.row_hov;
    let press = cover(
        format!("work-open-{at}"),
        format!("Open {}’s page", who.name),
        Some(focus),
        move |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
            this.open_work(Some(user), window, cx);
        },
        cx,
    );
    div()
        .id(SharedString::from(format!("work-person-{at}")))
        .debug_selector(move || format!("work-person-{at}"))
        .role(Role::ListItem)
        .aria_label(label)
        .relative()
        .h(px(66.))
        .px(px(16.))
        .when(at > 0, |row| row.border_t_1().border_color(page.line))
        .hover(move |row| row.bg(hov))
        .flex()
        .items_center()
        .text_size(px(13.))
        .font_features(theme::tabular())
        .child(person(who, work, p, page))
        .child(logged)
        .children(
            values
                .into_iter()
                .zip(&COLUMNS[1..5])
                .map(|(value, (_, grow))| cell(*grow).child(value)),
        )
        .child(cell(COLUMNS[5].1).child(div().w(px(92.)).h(px(28.)).children(line)))
        .child(press)
}

/// The middle half of everyone in the workspace, whoever is listed.
fn usual_row(usual: &UsualRanges, page: &PageColors) -> Option<Stateful<Div>> {
    let finished = usual.finished?;
    let or_none = |text: Option<String>| text.unwrap_or_else(|| "–".to_owned());
    let values = [
        or_none(usual.hours.map(|range| between(range, percent))),
        between(finished, |n| n.to_string()),
        or_none(usual.on_time.map(|range| between(range, percent))),
        or_none(usual.to_finish.map(|range| between(range, span))),
        or_none(
            usual
                .doing
                .map(|range| format!("{} tasks", between(range, |n| n.to_string()))),
        ),
        String::new(),
    ];
    let said = COLUMNS.iter().zip(&values).take(5);
    let said: Vec<String> = said.map(|((name, _), v)| format!("{name} {v}")).collect();
    Some(
        div()
            .id("work-usual")
            .debug_selector(|| "work-usual".to_owned())
            .role(Role::ListItem)
            .aria_label(format!("Usual range in the workspace: {}", said.join(", ")))
            .h(px(48.))
            .px(px(16.))
            .border_t_1()
            .border_color(page.line)
            // Masks are square, and this row is often the card's last.
            .rounded_b(px(13.))
            .bg(page.thead)
            .flex()
            .items_center()
            .text_size(px(12.5))
            .text_color(page.mu)
            .font_features(theme::tabular())
            .child(cell(PERSON).child("Usual range in the workspace"))
            .children(
                values
                    .into_iter()
                    .zip(&COLUMNS)
                    .map(|(value, (_, grow))| cell(*grow).child(value)),
            ),
    )
}

/// A person's name before their days, and the narrowest the days get.
const NAME: f32 = 92.;
const PLAN: f32 = 520.;

/// What the days' colours stand for.
fn legend(page: &PageColors) -> Div {
    let key = |fill, ring: bool, name| {
        let square = div().size(px(9.)).rounded(px(3.)).bg(fill);
        let square = square.when(ring, |square| square.border(px(1.5)).border_color(page.tx));
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(square)
            .child(name)
    };
    div()
        .flex()
        .flex_wrap()
        .gap_x(px(12.))
        .gap_y(px(4.))
        .text_size(px(12.))
        .text_color(page.mu)
        .child(key(page.acc.opacity(0.3), false, "Has room"))
        .child(key(page.acc_fill, false, "Full"))
        .child(key(page.acc_fill, true, "More than the day holds"))
}

/// The days over their columns.
fn day_names(days: &[PlannedDay], page: &PageColors) -> Div {
    let names = days.iter().map(|planned| {
        let (weekday, date) = (day_heading_short(planned.day), planned.day.ymd().2);
        plan_cell()
            .justify_center()
            .child(format!("{weekday} {date}"))
    });
    div()
        .flex()
        .gap(px(4.))
        .text_size(px(11.5))
        .text_color(page.mu)
        .child(div().w(px(NAME)).flex_none())
        .children(names)
}

/// Hours planned on each working day of the next two weeks, against what the day holds.
fn planned(
    people: &[(Named, &PersonWork)],
    day: domain::Day,
    p: &Palette,
    page: &PageColors,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let shown: Vec<&(Named, &PersonWork)> = people
        .iter()
        .filter(|(_, work)| !work.plan.is_empty())
        .collect();
    let days = shown.first().map_or(&[][..], |(_, work)| &work.plan);
    let empty = days.is_empty();
    let title = "Planned work, next two weeks";
    let card = card::card("work-plan", title, page).gap(px(12.));
    if empty {
        let head = card::card_head((title, "From open tasks and their due dates"), div(), page);
        let text = "Shown once five tasks with points and logged time are finished.";
        return card
            .child(head)
            .child(card::none("work-plan-none", text, page));
    }
    let head = card::card_head(
        (title, "From open tasks and their due dates"),
        legend(page),
        page,
    );
    let walk = Walk::of("work-plan-walk", window, cx);
    // Down and Up go from person to person, Left and Right from day to day.
    let last = (shown.len() * days.len()).saturating_sub(1);
    let at = walk.read(cx).shown(last, window);
    let said = at.and_then(|at| {
        let (who, work) = shown.get(at % shown.len())?;
        Some(day_said(who, work, work.plan.get(at / shown.len())?, day))
    });
    let rows = shown.iter().enumerate().map(|(row, (who, work))| {
        let cells = work.plan.iter().enumerate().map(|(column, planned)| {
            let place = column * shown.len() + row;
            let walk = walk.clone();
            load(planned, work.day_minutes, at == Some(place), page)
                .id(SharedString::from(format!("work-day-{place}")))
                .debug_selector(move || format!("work-day-{place}"))
                .on_hover(move |over, _, cx| {
                    walk.update(cx, |walk, cx| walk.point(place, *over, cx));
                })
        });
        div()
            .flex()
            .gap(px(4.))
            .child(
                div()
                    .w(px(NAME))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(13.))
                    .child(initials(&who.name, who.slot, 24., 9., p))
                    .child(div().min_w_0().truncate().child(who.first().to_owned())),
            )
            .children(cells)
    });
    let label = match &said {
        Some(said) => format!("{title}. {said}"),
        None => title.to_owned(),
    };
    let map = div()
        .id("work-plan-days")
        .role(Role::Image)
        .aria_label(label)
        .min_w(px(PLAN))
        .p(px(1.))
        .flex()
        .flex_col()
        .gap(px(4.))
        .font_features(theme::tabular())
        .child(day_names(days, page))
        .children(rows);
    let map = walk_keys(map, &walk, (last, shown.len()), cx);
    let unplanned: u32 = people.iter().map(|(_, work)| work.unplanned).sum();
    let left_out = match unplanned {
        0 => String::new(),
        1 => " 1 open task has no points or no due date, so no day holds it.".to_owned(),
        n => format!(" {n} open tasks have no points or no due date, so no day holds them."),
    };
    let line = said
        .unwrap_or_else(|| format!("Point at a day to see the hours planned for it.{left_out}"));
    card.child(head)
        .child(
            div()
                .id("work-plan-scroll")
                .overflow_x_scroll()
                .restrict_scroll_to_axis()
                .child(map),
        )
        .child(
            div()
                .min_h(px(36.))
                .text_size(px(12.5))
                .line_height(px(18.))
                .text_color(page.mu)
                .child(line),
        )
}

/// "Mon".
fn day_heading_short(day: domain::Day) -> &'static str {
    const NAMES: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    NAMES[usize::try_from(weekday(day)).unwrap_or(0) % NAMES.len()]
}

fn plan_cell() -> Div {
    div().flex_1().min_w_0().flex().items_center()
}

/// "9.5": hours with a tenth when they have one.
fn short_hours(minutes: u32) -> String {
    tenths_text((minutes + 3) / 6)
}

/// One day of a person's plan: darker with more hours, ringed when they pass what it holds.
fn load(planned: &PlannedDay, agreed: u32, read: bool, page: &PageColors) -> Div {
    let day = plan_cell()
        .h(px(38.))
        .justify_center()
        .rounded(px(8.))
        .border_2()
        .border_color(transparent_black())
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM);
    let Some(minutes) = planned.minutes else {
        return day.bg(page.track).text_color(page.tx3).child("Off");
    };
    let share = ui::share(minutes.into(), agreed.into());
    let day = match day_load(minutes, agreed) {
        DayLoad::Room => day
            .bg(page.acc.opacity(0.12 + 0.28 * share))
            .text_color(page.tx),
        DayLoad::Full => day.bg(page.acc_fill).text_color(tokens::WHITE),
        DayLoad::Over => day
            .bg(page.acc_fill)
            .border_color(page.tx)
            .text_color(tokens::WHITE),
    };
    day.when(read, |day| day.border_color(page.tx2))
        .child(short_hours(minutes))
}

/// "Rohan, Tuesday, Dec 15: 9.5 h planned, the day holds 8 h."
fn day_said(who: &Named, work: &PersonWork, planned: &PlannedDay, today: domain::Day) -> String {
    let day = day_heading(planned.day, today);
    let name = who.first();
    match planned.minutes {
        None => format!("{name}, {day}: a day off."),
        Some(minutes) => format!(
            "{name}, {day}: {} h planned, the day holds {} h.",
            short_hours(minutes),
            short_hours(work.day_minutes),
        ),
    }
}

/// What a note about someone with that many weeks and agreed minutes a week says, and what stands under it.
pub(super) fn talk_text(
    name: &str,
    (of, week_minutes): (usize, u16),
    note: Talk,
) -> (String, String) {
    match note {
        Talk::PastAgreed { weeks } => (
            format!("{name} logged more than agreed in {weeks} of {of} weeks"),
            format!("{} are agreed.", week_text(week_minutes)),
        ),
        Talk::PlannedOver { days } => (
            format!(
                "{name} has more planned than {}",
                if days == 1 {
                    "1 day holds".to_owned()
                } else {
                    format!("{days} days hold")
                }
            ),
            "In the next two weeks. Some of it may have to move.".to_owned(),
        ),
        Talk::ManyAtOnce { tasks } => (
            format!("{name} has {tasks} tasks in progress"),
            format!("The limit is {WIP_LIMIT} at once."),
        ),
    }
}

/// What the numbers suggest talking about, person by person.
fn talk(
    people: &[(Named, &PersonWork)],
    p: &Palette,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let notes = people.iter().flat_map(|(who, work)| {
        let over = work.plan.iter().filter_map(|planned| planned.minutes);
        let over = over.filter(|minutes| day_load(*minutes, work.day_minutes) == DayLoad::Over);
        worth_a_talk(&work.weeks, work.week_minutes, over.count(), work.doing)
            .into_iter()
            .map(move |note| (who, *work, note))
    });
    let title = "Worth a conversation";
    let rows: Vec<_> = notes
        .enumerate()
        .map(|(at, (who, work, note))| {
            let (what, line) = talk_text(who.first(), (work.weeks.len(), work.week_minutes), note);
            let user = work.user;
            let press = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
                this.open_work(Some(user), window, cx);
            };
            let label = format!("{what}. {line} Open their page");
            let hov = page.row_hov;
            let over = cover(format!("work-talk-{at}"), label, None, press, cx);
            div()
                .relative()
                .px(px(16.))
                .py(px(13.))
                .border_t_1()
                .border_color(page.line)
                .hover(move |row| row.bg(hov))
                .flex()
                .gap(px(12.))
                .child(initials(&who.name, who.slot, 30., 10.5, p))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_weight(FontWeight::MEDIUM)
                                .child(what),
                        )
                        .child(
                            div()
                                .text_size(px(12.5))
                                .line_height(px(18.5))
                                .text_color(page.mu)
                                .child(line),
                        ),
                )
                .child(over)
        })
        .collect();
    let text = "Nothing in these weeks stands out.";
    let none = rows.is_empty().then(|| {
        let none = card::none("work-talk-none", text, page);
        div().px(px(16.)).child(none)
    });
    let head = card::card_head((title, "From the numbers on this page"), div(), page);
    card::card("work-notes", title, page)
        .p_0()
        .pb(px(6.))
        .overflow_hidden()
        .gap_0()
        .child(div().px(px(16.)).pt(px(13.)).pb(px(12.)).child(head))
        .children(none)
        .children(rows)
}
