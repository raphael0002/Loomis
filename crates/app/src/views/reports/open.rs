//! A project's open row on Reports: who worked on it (`Reports.dc.html:132`), then its hours and
//! cost against the budget and the plan, its dates, and the way to its Time & budget.
use crate::keys::hint;
use client::{Connection, Insights as Loaded, InsightsOf};
use domain::{Currency, Day, Money, ProjectId, UserId, nearest_percent};
use gpui_kit::{
    Bounds, Context, Div, FocusHandle, Pixels, Rgba, Role, SharedString, Stateful, div, point,
    prelude::*,
};
use protocol::Report;

use super::{
    super::{
        SetProjectDates, Workspace, budget::hours_text, conversation::initials, planning::day_text,
        project_header::avatar_slots,
    },
    Columns, Sort,
    burn::{Chart, burn_chart, chart_card},
    cell, hours,
};
use crate::{
    motion,
    scale::px,
    spots, theme,
    ui::{self, tokens},
};

/// Someone who logged time on the project.
struct Person {
    name: String,
    slot: Option<usize>,
    minutes: i64,
    /// Of the project's hours.
    share: u32,
}

/// What the server's figures say.
struct Figures {
    /// Most hours first; `None` for people who do not manage the project.
    people: Option<Vec<Person>>,
    charts: Vec<Chart>,
}

pub(super) struct Open {
    pub(super) project: ProjectId,
    dates: String,
    may_dates: bool,
    figures: Result<Figures, &'static str>,
}

/// "Runs Nov 2 to Jan 29".
fn dates_text(dates: (Option<Day>, Option<Day>), today: Day) -> String {
    match dates {
        (Some(start), Some(target)) => format!(
            "Runs {} to {}",
            day_text(start, today),
            day_text(target, today)
        ),
        (None, Some(target)) => format!("Due {}", day_text(target, today)),
        (Some(start), None) => format!("Starts {}", day_text(start, today)),
        (None, None) => "No dates".to_owned(),
    }
}

fn people(report: &Report, model: &client::Model) -> Option<Vec<Person>> {
    let slots = avatar_slots(model);
    let members = report.by_member.as_ref()?;
    let whole = |minutes: u64| i64::try_from(minutes).unwrap_or(i64::MAX);
    let total = whole(members.iter().map(|(_, minutes)| *minutes).sum());
    let person = |(user, minutes): &(UserId, u64)| Person {
        name: model
            .member(*user)
            .map_or_else(|| "Someone".to_owned(), |member| member.name.clone()),
        slot: slots.get(user).copied(),
        minutes: whole(*minutes),
        share: nearest_percent(whole(*minutes), total),
    };
    Some(members.iter().map(person).collect())
}

/// The burn charts of someone who sees money or not, and budgets or not.
fn charts(
    report: &Report,
    dates: (Option<Day>, Option<Day>),
    (finance, budgets): (bool, bool),
) -> Vec<Chart> {
    let mut charts = vec![burn_chart(
        ("hours-burn", "Hours burn"),
        &report.hours,
        dates,
        report.today,
        (&hours_text, &hours_text),
        (
            hint("No time logged yet. Log some on a task with Shift+T."),
            if budgets {
                "Set an hours budget in Time & budget to plan against it."
            } else {
                "Hours people logged, added up day by day."
            },
        ),
    )];
    let money = report.money.as_ref().filter(|_| finance).and_then(|money| {
        let currency = money.currency.parse::<Currency>().ok()?;
        Some((money, currency))
    });
    if let Some((money, currency)) = money {
        let text = move |minor| Money::new(minor, currency).to_string();
        let brief = move |minor| Money::new(minor, currency).short();
        let mut chart = burn_chart(
            ("cost-burn", "Cost burn"),
            &money.cost,
            dates,
            report.today,
            (&text, &brief),
            (
                "No cost yet: it follows logged time at the rates in Settings.",
                "Set a money budget in Time & budget to plan against it.",
            ),
        );
        if !money.cost.daily.is_empty() {
            let lately = format!(" {} a week lately.", brief(money.burn_rate));
            chart.summary.push_str(&lately);
        }
        charts.push(chart);
    }
    charts
}

impl super::Screen {
    /// Where the open row's dates button is, with the page scrolled just enough to show it.
    pub(in super::super) fn dates_spot(&self) -> Option<Bounds<Pixels>> {
        let mut button = spots::held(&self.foot[0])?;
        let (seen, was, room) = (self.scroll.bounds(), self.scroll.offset(), px(16.));
        let by = if button.top() < seen.top() {
            seen.top() - button.top() + room
        } else {
            (seen.bottom() - button.bottom() - room).min(Pixels::ZERO)
        };
        self.scroll.set_offset(point(was.x, was.y + by));
        button.origin.y += by;
        Some(button)
    }
}

impl Workspace {
    /// What the open row shows, if one is open and its project is still there.
    pub(super) fn open_report(&self, today: Day) -> Option<Open> {
        let project = self.reports.as_ref()?.open?;
        let may_dates = self.may_set_dates(project);
        let model = self.engine.model();
        let row = model.project(project)?;
        let dates = (row.start, row.target);
        let figures = match model.insights(InsightsOf::Project(project)) {
            Loaded::Ready(report) => Ok(Figures {
                // The report in hand may be from before a change of role or of finance access.
                people: people(report, &model).filter(|_| may_dates),
                charts: charts(report, dates, (model.finance(), model.budgets())),
            }),
            Loaded::Loading if self.engine.watch().borrow().connection != Connection::Online => {
                Err("Its figures come back when you are online.")
            }
            Loaded::Loading => Err("Working out the figures\u{2026}"),
            Loaded::Hidden => Err("Its figures are for project members."),
        };
        Some(Open {
            project,
            dates: dates_text(dates, today),
            may_dates,
            figures,
        })
    }

    /// A row's press opens it in place, or closes it. One at a time.
    pub(in super::super) fn toggle_report(&mut self, project: ProjectId, cx: &mut Context<Self>) {
        let Some(screen) = &mut self.reports else {
            return;
        };
        screen.open = (screen.open != Some(project)).then_some(project);
        cx.notify();
    }
}

/// A person's row: avatar and name, hours, and their share of the project's hours. The server
/// gives no cost per person.
fn person_row(at: usize, person: &Person, columns: Columns, p: &theme::Palette) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let label = format!(
        "{}, {}, {}% of its hours",
        person.name,
        hours(person.minutes),
        person.share
    );
    div()
        .id(SharedString::from(format!("report-person-{at}")))
        .role(Role::ListItem)
        .aria_label(label)
        .h(px(46.))
        .border_t_1()
        .border_color(page.line)
        .hover(move |row| row.bg(page.row_hov_card))
        .flex()
        .items_center()
        .text_color(page.tx3)
        .child(
            cell(Sort::Name, columns)
                .pl(px(42.))
                .gap(px(10.))
                .text_color(page.tx2)
                .child(initials(&person.name, person.slot, 24., 9., p))
                .child(div().min_w_0().truncate().child(person.name.clone())),
        )
        .when(columns.lasts, |row| row.child(cell(Sort::Lasts, columns)))
        .child(cell(Sort::Hours, columns).child(hours(person.minutes)))
        .when(columns.cost, |row| row.child(cell(Sort::Cost, columns)))
        .child(
            cell(Sort::Used, columns)
                .text_color(page.mu)
                .child(format!("{}%", person.share)),
        )
}

/// The rows and the panel under the open project's own row.
pub(super) fn render(
    open: Open,
    (dates, budget): (&FocusHandle, &FocusHandle),
    (colour, columns): (Rgba, Columns),
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let project = open.project;
    let (people, body) = match open.figures {
        Ok(figures) => {
            let people = figures.people.unwrap_or_default();
            let charts = figures.charts.into_iter();
            let cards = charts.map(|chart| chart_card(chart, colour, &page));
            let body = div().flex().flex_wrap().gap(px(12.)).children(cards);
            (people, body.into_any_element())
        }
        Err(text) => {
            let state = div()
                .id("report-state")
                .role(Role::Label)
                .aria_label(text)
                .text_color(page.mu)
                .child(text);
            (Vec::new(), state.into_any_element())
        }
    };
    let foot = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.))
        .child(
            div()
                .flex_1()
                .text_size(px(12.5))
                .text_color(page.mu)
                .child(open.dates),
        )
        .when(open.may_dates, |foot| {
            let button = ui::outlined("report-dates", "Project dates", dates, p)
                .child(ui::words("Project dates"))
                .on_click(|_, window, cx| window.dispatch_action(Box::new(SetProjectDates), cx));
            foot.child(
                div()
                    .relative()
                    .child(button)
                    .child(spots::spot(Some(dates))),
            )
        })
        .child(
            ui::outlined("report-budget", "Time and budget", budget, p)
                .child(ui::words("Time & budget"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_report_line(project, window, cx);
                })),
        );
    let panel = div()
        .p(px(16.))
        .border_t_1()
        .border_color(page.line)
        .bg(page.thead)
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(body)
        .child(foot);
    let people = people.iter().enumerate();
    div()
        .children(people.map(|(at, person)| person_row(at, person, columns, p)))
        .child(motion::fade_rise("report-panel-in", panel, 4.))
}

#[cfg(test)]
mod tests;
