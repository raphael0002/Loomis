//! What Time & budget shows: the figures, the weeks against the plan, who the time is from, how
//! the project bills, its expenses and the rates that count in it.
use crate::ui::Clickable as _;
use client::{Connection, Insights, InsightsOf};
use domain::{
    Action, Billing as DomainBilling, Currency, Day, ExpenseId, Forecast, Lasts, Money, Profit,
    ProjectId, RateId, UserId, burn, burn_rate, duration_text, lasts_until, plan_at, project_rate,
    rate_margin, weekly_totals,
};
use gpui_kit::{
    AnyElement, Div, FocusHandle, FontWeight, Rgba, Role, SharedString, Stateful, Window, div,
    prelude::*, transparent_black,
};
use protocol::{BudgetKind, ExpenseRow, Report};

use super::{
    super::{
        Workspace,
        insights::split::{self, Split},
        people::{
            Section,
            forms::{Start, rates_of},
        },
        planning::{date_text, today},
        project_header::avatar_slots,
        reports::{self, weeks::amount_axis},
        sprints::kit::title,
        title_bar,
    },
    Budget, Measure, Row, Stops,
};
use crate::{
    components::{
        charts::{
            THIN,
            area::{Area, Line, Look, Step},
            card::{card, card_head, row as card_row},
            donut,
        },
        segmented::{self, Size},
    },
    icons::Icon,
    motion,
    scale::px,
    theme::{self, Palette},
    ui::{
        self,
        tokens::{self, PageColors},
    },
};

/// How many expenses show before "Show all".
const LATEST: usize = 6;
/// The most weeks the chart goes back, and on to the target date.
const PAST: i32 = 26;
const AHEAD: i32 = 16;
/// The chart starts this many weeks back at least, so a young project still reads as a line.
const YOUNG: i32 = 4;
/// The most dates written under the chart.
const DATES: usize = 7;

/// A budget and what is used of it, both in minutes or in minor units.
pub(in crate::views) struct Gauge {
    pub(in crate::views) used: i64,
    pub(in crate::views) budget: Option<i64>,
    percent: u32,
    /// It passed one of the budget's warning levels.
    near: bool,
}

impl Gauge {
    pub(in crate::views) fn new(used: i64, budget: Option<&protocol::BudgetRow>) -> Self {
        let state = budget.map(|budget| burn(used, budget.amount, &budget.thresholds));
        Self {
            used,
            budget: budget.map(|budget| budget.amount),
            percent: state.map_or(0, |state| state.percent),
            near: state.is_some_and(|state| state.crossed.is_some()),
        }
    }

    fn over(&self) -> bool {
        self.budget.is_some_and(|budget| self.used > budget)
    }

    /// Where it stands in words, and the colour that goes with them.
    fn said(&self, text: &dyn Fn(i64) -> String, page: &PageColors) -> (String, Rgba) {
        let Some(budget) = self.budget else {
            return ("no budget".to_owned(), page.mu);
        };
        let of = format!("{}% of {}", self.percent, text(budget));
        match self.warning(page) {
            Some((word, _, ink)) => (format!("{word}, {of}"), ink),
            None => (of, page.mu),
        }
    }

    /// Words for a budget that is nearly or wholly used, long and short, and their colour.
    pub(in crate::views) fn warning(
        &self,
        page: &PageColors,
    ) -> Option<(&'static str, &'static str, Rgba)> {
        if self.over() {
            Some(("Over budget", "Over", page.bad_fg))
        } else if self.near {
            Some(("Near the limit", "Near limit", page.warn_fg))
        } else {
            None
        }
    }

    pub(in crate::views) fn meter(&self, p: &Palette) -> Div {
        let ink = if self.over() {
            tokens::MARK_LATE
        } else if self.near {
            tokens::MARK_DOING
        } else {
            tokens::page(p.mode).acc
        };
        let share = self.budget.map(|budget| ui::share(self.used, budget));
        ui::meter(share.map(|share| (share, ink)).as_slice(), p)
    }
}

/// What only finance members see.
struct Finance {
    currency: Currency,
    spent: Gauge,
    /// Logged minutes no rate covers, so left out of the cost.
    unrated: u32,
    /// Billable minutes nobody has a billed rate for.
    unbilled: u32,
    earned: Option<(Profit, Forecast)>,
    billing: Option<DomainBilling>,
    fee: Option<i64>,
    expenses: Vec<ExpenseRow>,
    rates: Vec<Rated>,
}

/// Someone whose time counts here, and the rate it counts at.
struct Rated {
    user: UserId,
    name: String,
    slot: Option<ui::Face>,
    rate: Option<(RateId, domain::Rate)>,
}

/// What this person may change here.
#[derive(Clone, Copy)]
struct May {
    budget: bool,
    spend: bool,
    rates: bool,
}

struct Shown {
    project: ProjectId,
    name: String,
    hours: Gauge,
    /// Whether this person sees budgets.
    budgets: bool,
    finance: Option<Finance>,
    dates: (Option<Day>, Option<Day>),
    report: Option<Report>,
    split: Option<Split>,
    /// Why the weeks are not there.
    missing: &'static str,
    may: May,
}

impl Workspace {
    fn budget_shown(&self) -> Option<Shown> {
        let project = self.selected?;
        let manages = self.may_set_dates(project);
        let model = self.engine.model();
        let row = model.project(project)?;
        let minutes = i64::try_from(model.logged_minutes(project)).unwrap_or(i64::MAX);
        let report = match model.insights(InsightsOf::Project(project)) {
            Insights::Ready(report) => Ok(report.clone()),
            Insights::Loading => Err(true),
            Insights::Hidden => Err(false),
        };
        let online = self.engine.watch().borrow().connection == Connection::Online;
        let missing = match (&report, online) {
            (Err(true), true) => "Working out the weeks\u{2026}",
            (Err(true), false) => "The weeks come back when you are online.",
            _ => "The weeks are for project members.",
        };
        let report = report.ok();
        let split = report
            .as_ref()
            .map(|report| split::split(Some(project), manages, report, &model));
        let currency = model.currency().filter(|_| model.finance());
        let finance = currency.map(|currency| finance_shown(&model, project, currency));
        Some(Shown {
            project,
            name: row.name.clone(),
            hours: Gauge::new(minutes, model.budget(project, BudgetKind::Hours)),
            budgets: model.budgets(),
            finance,
            dates: (row.start, row.target),
            report,
            split,
            missing,
            may: May {
                budget: self.may_on(project, Action::ManageBudget),
                spend: self.may_on(project, Action::ManageCosts),
                rates: self.may_rates(),
            },
        })
    }
}

/// What the page shows of the money, for those who may see it.
fn finance_shown(model: &client::Model, project: ProjectId, currency: Currency) -> Finance {
    let cost = model.project_cost(project);
    let billing = model.billing(project);
    let profit = model.project_profit(project);
    Finance {
        currency,
        spent: Gauge::new(
            cost.map_or(0, |cost| cost.cost_minor),
            model.budget(project, BudgetKind::Money),
        ),
        unrated: cost.map_or(0, |cost| cost.unrated_minutes),
        unbilled: profit.map_or(0, |row| row.unrated_minutes),
        earned: client::report::project_profit(model, project, currency),
        billing: billing.map_or(Some(DomainBilling::NonBillable), |row| match row.billing {
            protocol::Billing::NonBillable => Some(DomainBilling::NonBillable),
            protocol::Billing::TimeMaterials => Some(DomainBilling::TimeMaterials),
            protocol::Billing::FixedFee => Some(DomainBilling::FixedFee),
            protocol::Billing::Unknown => None,
        }),
        fee: billing.and_then(|row| row.fee_minor),
        expenses: model.expenses(project).into_iter().cloned().collect(),
        rates: rated(model, project),
    }
}

/// Everyone with a rate that counts in `project` today or with time in it, by name.
fn rated(model: &client::Model, project: ProjectId) -> Vec<Rated> {
    let rates = rates_of(model);
    let slots = avatar_slots(model);
    let logged = match model.insights(InsightsOf::Project(project)) {
        Insights::Ready(report) => report.by_member.clone().unwrap_or_default(),
        Insights::Loading | Insights::Hidden => Vec::new(),
    };
    let mut people: Vec<Rated> = model
        .members()
        .filter_map(|member| {
            let rate = project_rate(project, member.user, today(), &rates);
            let worked = logged.iter().any(|(user, _)| *user == member.user);
            // Those who left count only while their time does.
            let here = member.status == domain::MembershipStatus::Active && rate.is_some();
            if !here && !worked {
                return None;
            }
            let id = rate.and_then(|rate| {
                let key = (rate.user, rate.project, rate.from);
                let mut rows = model.rates().into_iter();
                rows.find(|row| (row.user, row.project, row.from) == key)
                    .map(|row| row.id)
            });
            Some(Rated {
                user: member.user,
                name: member.name.clone(),
                slot: slots.get(&member.user).copied(),
                rate: id.zip(rate.copied()),
            })
        })
        .collect();
    people.sort_by_cached_key(|person| person.name.to_lowercase());
    people
}

pub(in crate::views) fn render(
    this: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    this.budget.as_ref()?;
    let p = theme::palette(cx);
    let shown = this.budget_shown()?;
    let width = this.page_width(window);
    let workspace = this.title.clone();
    let budget = this.budget.as_mut()?;
    let (focus, scroll, stops) = (
        budget.focus.clone(),
        budget.scroll.clone(),
        budget.stops.clone(),
    );
    let every = budget.every;
    // The cost needs finance access, which may have gone while the page was open.
    let measure = if shown.finance.is_some() {
        budget.measure
    } else {
        Measure::Hours
    };
    let (expenses, rates) = row_stops(budget, shown.finance.as_ref(), cx);
    let header = header(workspace, &shown, &stops, &p, cx);
    let figures = figures(&shown, &p);
    let start = needs_budget(&shown).then(|| start_card(&stops, &p, cx));
    let chart = weeks_card(&shown, (measure, &stops), width <= THIN, &p, window, cx);
    let people = shown.split.as_ref().map(|split| {
        let look = donut::Look::Over;
        split::split_card(split, (Some(shown.project), look), &p, window, cx)
    });
    let first = match people {
        Some(people) => card_row(
            [1.9, 1.],
            width,
            [
                chart.into_any_element(),
                motion::rise_over("budget-people-in", people, 50, motion::RISE).into_any_element(),
            ],
        ),
        None => div().child(chart),
    };
    let money = shown.finance.as_ref().map(|finance| {
        let billing = billing_card(&shown, finance, &stops, &p, cx);
        let expenses = expenses_card(&shown, finance, (expenses, every, &stops), &p, cx);
        let rates = rates_card(&shown, finance, (rates, &stops), &p, cx);
        let cards = card_row(
            [1., 1.],
            width,
            [expenses.into_any_element(), rates.into_any_element()],
        );
        (
            billing,
            motion::rise_over("budget-cards-in", cards, 80, motion::RISE),
        )
    });
    let (billing, cards) = money.unzip();
    let figures = motion::rise_over("budget-figures-in", figures, 0, motion::RISE);
    let page = div()
        .pt(px(22.))
        .px(px(28.))
        .pb(px(40.))
        .flex()
        .flex_col()
        .gap(px(18.))
        .child(header)
        .child(figures)
        .children(start)
        .child(motion::rise_over("budget-weeks-in", first, 0, motion::RISE))
        .children(billing)
        .children(cards);
    Some(
        div()
            .id("budget")
            .key_context("Budget")
            .track_focus(&focus)
            .role(Role::Region)
            .aria_label("Time and budget")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .child(page)
            .into_any_element(),
    )
}

/// The focus of each row, and their order for J and K: the expenses that show, then the rates.
fn row_stops(
    budget: &mut Budget,
    finance: Option<&Finance>,
    cx: &mut Context<Workspace>,
) -> (Vec<FocusHandle>, Vec<Option<FocusHandle>>) {
    let Some(finance) = finance else {
        budget.order.clear();
        return (Vec::new(), Vec::new());
    };
    let shown = if budget.every {
        finance.expenses.len()
    } else {
        LATEST
    };
    let expenses: Vec<Row> = finance
        .expenses
        .iter()
        .take(shown)
        .map(|row| Row::Expense(row.id))
        .collect();
    let rates: Vec<Option<Row>> = finance
        .rates
        .iter()
        .map(|person| person.rate.map(|(id, _)| Row::Rate(id)))
        .collect();
    budget.order = expenses
        .iter()
        .copied()
        .chain(rates.iter().copied().flatten())
        .collect();
    let first = expenses
        .into_iter()
        .map(|row| budget.row(row, cx))
        .collect();
    let second = rates
        .into_iter()
        .map(|row| row.map(|row| budget.row(row, cx)))
        .collect();
    (first, second)
}

/// Workspace › project › Time & budget, the title, Export and Edit budget.
fn header(
    workspace: SharedString,
    shown: &Shown,
    stops: &Stops,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let what = if shown.finance.is_some() {
        "Hours, money and rates"
    } else {
        "Hours"
    };
    let subscriptions = shown.finance.is_some().then(|| {
        ui::outlined(
            "budget-subscriptions",
            "Subscriptions",
            &stops.subscriptions,
            p,
        )
        .on_click(cx.listener(|this, _, window, cx| this.open_subscriptions(window, cx)))
        .child(ui::icon(Icon::Reset, 14., page.tx))
        .child(ui::words("Subscriptions"))
    });
    let export = shown.finance.is_some().then(|| {
        ui::outlined("budget-export", "Export", &stops.export, p)
            .on_click(cx.listener(|this, _, _, cx| this.export_profit(cx)))
            .child(ui::icon(Icon::ExportMain, 14., page.tx))
            .child(ui::words("Export"))
    });
    let edit = shown.may.budget.then(|| {
        ui::primary("budget-edit", "Edit budget", &stops.edit, p)
            .on_click(cx.listener(|this, _, window, cx| this.edit_budget(Start::Hours, window, cx)))
            .child(ui::words("Edit budget"))
    });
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
                    "budget-crumbs",
                    [workspace, shown.name.clone().into()],
                    "Time & budget",
                    &page,
                ))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_baseline()
                        .gap_x(px(10.))
                        .gap_y(px(2.))
                        .child(title("budget-title", "Time & budget".to_owned(), &page))
                        .child(
                            div()
                                .text_size(px(13.))
                                .text_color(page.mu)
                                .child(format!("{what} of {}", shown.name)),
                        ),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .children(subscriptions)
                .children(export)
                .children(edit),
        )
}

fn short(currency: Currency) -> impl Fn(i64) -> String {
    move |minor| Money::new(minor, currency).short()
}

/// The figures: hours for everyone; money spent, the forecast and the profit with finance access,
/// else the pace and how long the hours last.
fn figures(shown: &Shown, p: &Palette) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let logged = if shown.budgets {
        shown.hours.said(&reports::hours, &page)
    } else {
        ("everyone\u{2019}s time".to_owned(), page.mu)
    };
    let hours = ui::stat(
        "Hours logged",
        reports::hours(shown.hours.used),
        logged,
        shown.hours.meter(p),
        p,
    );
    let mut cells = vec![hours];
    if let Some(finance) = &shown.finance {
        cells.extend(money_figures(finance, p));
    } else if let Some(report) = &shown.report {
        let weekly = burn_rate(&report.hours.daily, report.today);
        let detail = ("last 4 weeks".to_owned(), page.mu);
        cells.push(ui::stat(
            "Hours a week",
            reports::hours(weekly),
            detail,
            ui::meter(&[], p),
            p,
        ));
        if let Some(budget) = shown.hours.budget {
            let left = budget.saturating_sub(shown.hours.used).max(0);
            let lasts = lasts_until(budget, shown.hours.used, weekly, report.today);
            let until = match lasts {
                Lasts::UsedUp => ("used up".to_owned(), page.bad_fg),
                Lasts::Until(day) => {
                    let day = date_text(day, report.today);
                    (format!("lasts until {day}"), page.mu)
                }
                Lasts::Open => ("no time lately".to_owned(), page.mu),
            };
            let share = ui::share(left, budget);
            cells.push(ui::stat(
                "Hours left",
                reports::hours(left),
                until,
                ui::meter(&[(share, tokens::MARK_DONE)], p),
                p,
            ));
        }
    }
    let strip = ui::strip("budget-strip", p)
        .role(Role::Group)
        .aria_label("Figures");
    ui::two_by_two(strip, cells)
}

fn money_figures(finance: &Finance, p: &Palette) -> [Stateful<Div>; 3] {
    let page = tokens::page(p.mode);
    let text = short(finance.currency);
    let spent = ui::stat(
        "Money spent",
        text(finance.spent.used),
        finance.spent.said(&text, &page),
        finance.spent.meter(p),
        p,
    );
    let Some((profit, end)) = &finance.earned else {
        let none = |name| {
            let detail = ("no time yet".to_owned(), page.mu);
            ui::stat(name, "\u{2013}".to_owned(), detail, ui::meter(&[], p), p)
        };
        return [spent, none("Forecast at the end"), none("Profit")];
    };
    let (detail, share) = match finance.spent.budget {
        Some(budget) => {
            let left = budget.saturating_sub(end.cost.minor());
            let detail = if left < 0 {
                (format!("{} over budget", text(-left)), page.bad_fg)
            } else {
                (format!("{} to spare", text(left)), page.ok_fg)
            };
            (detail, ui::share(end.cost.minor(), budget))
        }
        None => (("no budget".to_owned(), page.mu), 0.),
    };
    let ink = if share > 1. {
        tokens::MARK_LATE
    } else {
        page.mu2
    };
    let forecast = ui::stat(
        "Forecast at the end",
        end.cost.short(),
        detail,
        ui::meter(&[(share, ink)], p),
        p,
    );
    let (detail, share) = match profit.margin_percent() {
        Some(margin) => {
            let ink = if margin < 0 { page.bad_fg } else { page.mu };
            let share = ui::share(margin.clamp(0, 100).into(), 100);
            ((format!("{margin}% margin"), ink), share)
        }
        None => (("no revenue yet".to_owned(), page.mu), 0.),
    };
    let profit = ui::stat(
        "Profit so far",
        profit.profit().short(),
        detail,
        ui::meter(&[(share, tokens::MARK_DONE)], p),
        p,
    );
    [spent, forecast, profit]
}

/// Whether someone who may set a budget has none to follow here.
fn needs_budget(shown: &Shown) -> bool {
    let money = shown.finance.as_ref();
    let set = shown
        .hours
        .budget
        .or(money.and_then(|money| money.spent.budget));
    shown.may.budget && set.is_none()
}

/// What to do first in a project without a budget.
fn start_card(stops: &Stops, p: &Palette, cx: &mut Context<Workspace>) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let button = small("budget-start-set", "Set a budget", &stops.start, p)
        .on_click(cx.listener(|this, _, window, cx| this.edit_budget(Start::Hours, window, cx)));
    let text = lines(
        "No budget yet",
        "Set the hours or the money this project may use. You then see here what is left and how \
         long it lasts."
            .to_owned(),
        &page,
    );
    card("budget-start-card", "No budget yet", &page).child(wrapped(text, button))
}

/// A name over a quiet line.
fn lines(name: impl Into<SharedString>, line: String, page: &PageColors) -> Div {
    div()
        .flex_1()
        .min_w(px(220.))
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(
            div()
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(page.tx)
                .child(name.into()),
        )
        .child(
            div()
                .text_size(px(13.))
                .line_height(px(19.))
                .text_color(page.mu)
                .child(line),
        )
}

/// Text with a button at its end, under it when there is no room.
fn wrapped(text: Div, button: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x(px(16.))
        .gap_y(px(10.))
        .child(text)
        .child(button)
}

/// A card's own button.
fn small(id: &'static str, name: &'static str, focus: &FocusHandle, p: &Palette) -> ui::Button {
    ui::outlined(id, name, focus, p)
        .h(px(32.))
        .px(px(11.))
        .rounded(px(9.))
        .child(ui::words(name))
}

/// The weeks of a project: the running total up to today, and the plan and the budget it is
/// measured against up to the target date.
struct Weeks {
    actual: Vec<i64>,
    /// The last day of each step, and what the plan says it should come to.
    days: Vec<Day>,
    plan: Option<Vec<i64>>,
    budget: Option<i64>,
}

fn weeks_of(
    daily: &[(Day, i64)],
    budget: Option<i64>,
    (start, target): (Option<Day>, Option<Day>),
    today: Day,
) -> Option<Weeks> {
    let first = daily.first()?.0;
    let from = start.map_or(first, |start| start.min(first));
    // Rounded up, as a week that has begun counts.
    let count = |days: i32| days.max(0).saturating_add(6) / 7;
    let past = count(today.days() - from.days()).clamp(YOUNG, PAST) + 1;
    let ahead = target.map_or(0, |target| count(target.days() - today.days()).min(AHEAD));
    let days: Vec<Day> = (1 - past..=ahead)
        .map(|week| today.plus(week * 7))
        .collect();
    let plan = budget.zip(target).map(|(budget, target)| {
        let start = from.min(target);
        days.iter()
            .map(|day| plan_at(budget, start, target, *day))
            .collect()
    });
    Some(Weeks {
        actual: weekly_totals(daily, today, u16::try_from(past).unwrap_or(1)),
        days,
        plan,
        budget,
    })
}

/// Hours or cost so far against the budget and the plan, week by week.
fn weeks_card(
    shown: &Shown,
    (measure, stops): (Measure, &Stops),
    thin: bool,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let currency = shown.finance.as_ref().map(|finance| finance.currency);
    let (name, title, budget, ink) = match measure {
        Measure::Hours => (
            "Hours",
            "Hours to date",
            shown.hours.budget.filter(|_| shown.budgets),
            page.acc,
        ),
        Measure::Cost => (
            "Cost",
            "Cost to date",
            shown.finance.as_ref().and_then(|money| money.spent.budget),
            tokens::money_series(p.mode),
        ),
    };
    let money = currency.filter(|_| measure == Measure::Cost);
    let text = |amount: i64| match money {
        Some(currency) => Money::new(amount, currency).short(),
        None => reports::hours(amount),
    };
    let tabs = currency.map(|_| measure_tabs(measure, stops, p, cx));
    let shell = card("budget-weeks-card", title, &page)
        .h_full()
        .font_features(theme::tabular())
        .child(card_head(
            (title, "Running total, week by week"),
            div().children(tabs),
            &page,
        ));
    let Some(report) = &shown.report else {
        return shell.child(note(shown.missing, &page));
    };
    let daily = match (measure, &report.money) {
        (Measure::Hours, _) => &report.hours.daily,
        (Measure::Cost, Some(money)) => &money.cost.daily,
        (Measure::Cost, None) => return shell.child(note(shown.missing, &page)),
    };
    let Some(weeks) = weeks_of(daily, budget, shown.dates, report.today) else {
        let text = "No time logged yet. Start a timer on a task, or fill in the timesheet.";
        return shell.child(note(text, &page));
    };
    let used = weeks.actual.last().copied().unwrap_or(0);
    let most = used.max(weeks.budget.unwrap_or(0));
    let (top, grid) = amount_axis(most, money);
    let point = |amount: i64| Some((ui::share(amount, top), text(amount)));
    let mut drawn = vec![Line {
        name: name.into(),
        ink,
        points: weeks.actual.iter().map(|amount| point(*amount)).collect(),
        quiet: false,
    }];
    if let Some(plan) = &weeks.plan {
        drawn.push(Line {
            name: "Plan".into(),
            ink: page.mu2,
            points: plan.iter().map(|amount| point(*amount)).collect(),
            quiet: true,
        });
    }
    if let Some(budget) = weeks.budget {
        drawn.push(Line {
            name: "Budget".into(),
            ink: tokens::MARK_LATE,
            points: vec![point(budget); weeks.days.len()],
            quiet: true,
        });
    }
    let now = weeks.actual.len().saturating_sub(1);
    let planned = weeks.plan.as_ref().and_then(|plan| plan.get(now)).copied();
    let legend_of = [
        Some((name, ink, used)),
        planned.map(|amount| ("Plan by today", page.mu2, amount)),
        weeks
            .budget
            .map(|amount| ("Budget", tokens::MARK_LATE, amount)),
    ];
    let legend = legend(legend_of.into_iter().flatten(), &text, &page);
    let area = Area {
        id: "budget-weeks-chart",
        label: format!("{title}, week by week"),
        play: format!("{}-{title}", shown.project),
        plot: 240.,
        look: Look::Filled(48.),
        grid,
        steps: dates(&weeks.days, now, thin, report.today),
        lines: drawn,
        over: None,
        thin: false,
    };
    let outlook = outlook(daily, (used, budget), shown.dates.1, report.today, &text);
    shell
        .child(legend)
        .child(area.render(&page, window, cx))
        .children(outlook.map(|(said, late)| outlook_line(said, late, &page)))
}

fn outlook_line(said: String, late: bool, page: &PageColors) -> Stateful<Div> {
    div()
        .id("budget-outlook")
        .role(Role::Status)
        .aria_label(said.clone())
        .text_size(px(13.))
        .line_height(px(19.))
        .text_color(if late { page.bad_fg } else { page.tx3 })
        .child(said)
}

/// Hours or Cost over the chart.
fn measure_tabs(
    measure: Measure,
    stops: &Stops,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let both = [
        (Measure::Hours, "Hours", "budget-tab-hours"),
        (Measure::Cost, "Cost", "budget-tab-cost"),
    ];
    let tabs = both.into_iter().zip(&stops.tabs);
    let tabs = tabs.map(|((to, name, id), focus)| {
        segmented::tab(id.into(), name, to == measure, focus, Size::Small, p.mode)
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(budget) = &mut this.budget {
                    budget.measure = to;
                }
                cx.notify();
            }))
            .child(name)
    });
    segmented::track("budget-measure", "Measure", Size::Small, p.mode)
        .children(tabs.collect::<Vec<_>>())
}

/// Each line of the chart by name, with what it says today.
fn legend(
    entries: impl Iterator<Item = (&'static str, Rgba, i64)>,
    text: &dyn Fn(i64) -> String,
    page: &PageColors,
) -> Div {
    let entries = entries.map(|(name, ink, amount)| {
        div()
            .flex()
            .items_center()
            .gap(px(7.))
            .whitespace_nowrap()
            .child(div().size(px(8.)).flex_none().rounded_full().bg(ink))
            .child(div().text_color(page.tx3).child(name))
            .child(
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(page.tx)
                    .child(text(amount)),
            )
    });
    div()
        .flex()
        .flex_wrap()
        .gap_x(px(18.))
        .gap_y(px(4.))
        .text_size(px(12.5))
        .children(entries.collect::<Vec<_>>())
}

/// The chart's steps; `now` is today's, and fewer dates are written on a `thin` page.
fn dates(days: &[Day], now: usize, thin: bool, today: Day) -> Vec<Step> {
    let count = days.len();
    let every = count.div_ceil(if thin { DATES / 2 } else { DATES }).max(1);
    days.iter()
        .enumerate()
        .map(|(at, day)| {
            // Under the chart a date needs no year: it runs over weeks, not years.
            let short = date_text(*day, *day);
            let day = date_text(*day, today);
            let long = match at.cmp(&now) {
                std::cmp::Ordering::Less => format!("Up to {day}"),
                std::cmp::Ordering::Equal => format!("Today, {day}"),
                std::cmp::Ordering::Greater => format!("Plan for {day}"),
            };
            let written = (count - 1 - at).is_multiple_of(every);
            Step {
                short: if written { short } else { String::new() },
                long,
            }
        })
        .collect()
}

/// How long the budget lasts at the pace of the last four weeks, and whether that is a problem.
fn outlook(
    daily: &[(Day, i64)],
    (used, budget): (i64, Option<i64>),
    target: Option<Day>,
    today: Day,
    text: &dyn Fn(i64) -> String,
) -> Option<(String, bool)> {
    let pace = burn_rate(daily, today);
    Some(match lasts_until(budget?, used, pace, today) {
        Lasts::UsedUp => ("The budget is used up.".to_owned(), true),
        Lasts::Open => {
            let said = "No time in the last four weeks, so the budget is not running down.";
            (said.to_owned(), false)
        }
        Lasts::Until(day) => {
            let said = format!(
                "At {} a week, as in the last four weeks, the budget lasts until {}",
                text(pace),
                date_text(day, today)
            );
            match target.filter(|target| day < *target) {
                Some(target) => {
                    let target = date_text(target, today);
                    (format!("{said}, before the target date of {target}."), true)
                }
                None => (format!("{said}."), false),
            }
        }
    })
}

/// A sentence in the chart's place.
fn note(text: &'static str, page: &PageColors) -> Stateful<Div> {
    div()
        .id("budget-weeks-note")
        .role(Role::Label)
        .aria_label(text)
        .flex_1()
        .min_h(px(200.))
        .flex()
        .items_center()
        .justify_center()
        .text_center()
        .text_size(px(13.))
        .text_color(page.mu)
        .child(text)
}

/// How the project bills and what that brought in, with its Edit.
fn billing_card(
    shown: &Shown,
    finance: &Finance,
    stops: &Stops,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let exact = |minor| Money::new(minor, finance.currency).short();
    let earned = finance.earned.as_ref();
    let earned = earned.map_or(0, |(profit, _)| profit.revenue.minor());
    let earned = format!("{} earned so far", exact(earned));
    let (name, line) = match finance.billing {
        Some(DomainBilling::NonBillable) => (
            "Not billed".to_owned(),
            "Nobody pays for these hours. Choose how it bills to follow revenue and profit."
                .to_owned(),
        ),
        Some(DomainBilling::TimeMaterials) => {
            let without = (finance.unbilled > 0).then(|| {
                let time = duration_text(finance.unbilled);
                format!(" {time} of billable time has no billed rate, so it earns nothing.")
            });
            (
                "Time and materials".to_owned(),
                format!(
                    "{earned}, at each person\u{2019}s billed rate.{}",
                    without.unwrap_or_default()
                ),
            )
        }
        Some(DomainBilling::FixedFee) => (
            format!("Fixed fee of {}", exact(finance.fee.unwrap_or(0))),
            format!("{earned}, as tasks get done."),
        ),
        None => (
            "Billed another way".to_owned(),
            "Update Loomis to see how.".to_owned(),
        ),
    };
    let label = format!("How it bills: {name}");
    let edit = shown.may.budget.then(|| {
        small("budget-billing-edit", "Edit billing", &stops.billing, p).on_click(
            cx.listener(|this, _, window, cx| this.edit_budget(Start::Billing, window, cx)),
        )
    });
    card("budget-billing-card", label.clone(), &page)
        .child(wrapped(lines(label, line, &page), div().children(edit)))
}

/// A row of a card's list: a press, or Enter, opens it when `focus` is there to take it.
fn list_row(
    id: SharedString,
    label: String,
    focus: Option<&FocusHandle>,
    page: &PageColors,
) -> Stateful<Div> {
    let hov = page.row_hov;
    let selector = id.to_string();
    div()
        .id(id)
        .debug_selector(move || selector)
        .role(if focus.is_some() {
            Role::Button
        } else {
            Role::ListItem
        })
        .aria_label(label)
        .mx(px(-9.))
        .px(px(8.))
        .min_h(px(50.))
        .rounded(px(9.))
        .border_1()
        .border_color(transparent_black())
        .flex()
        .items_center()
        .gap(px(12.))
        .text_size(px(13.5))
        .when_some(focus, |row, focus| {
            row.track_focus(focus)
                .clickable()
                .hover(move |row| row.bg(hov))
                .focus_visible(|row| row.border_color(tokens::FOCUS_RING))
        })
}

/// A row's two lines: what it is, and more about it.
fn two_lines(name: impl IntoElement, more: String, page: &PageColors) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(1.))
        .child(name)
        .child(
            div()
                .truncate()
                .text_size(px(12.5))
                .text_color(page.mu)
                .child(more),
        )
}

fn medium(text: impl Into<SharedString>) -> Div {
    div()
        .min_w_0()
        .truncate()
        .font_weight(FontWeight::MEDIUM)
        .child(text.into())
}

/// The rows of a card between hairlines.
fn list(
    id: &'static str,
    label: &'static str,
    rows: Vec<AnyElement>,
    page: &PageColors,
) -> AnyElement {
    let line = page.line;
    let rows = rows.into_iter().enumerate().map(|(at, row)| {
        div()
            .when(at > 0, |slot| slot.border_t_1().border_color(line))
            .child(row)
    });
    div()
        .id(id)
        .role(Role::List)
        .aria_label(label)
        .flex()
        .flex_col()
        .children(rows.collect::<Vec<_>>())
        .into_any_element()
}

/// What a card says when it has nothing to list.
fn nothing(name: &'static str, line: &str, page: &PageColors) -> AnyElement {
    div()
        .id(name)
        .role(Role::Label)
        .aria_label(name)
        .flex_1()
        .min_h(px(120.))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(3.))
        .text_center()
        .child(
            div()
                .text_size(px(13.5))
                .font_weight(FontWeight::MEDIUM)
                .child(name),
        )
        .child(
            div()
                .max_w(px(340.))
                .text_size(px(13.))
                .line_height(px(19.))
                .text_color(page.mu)
                .child(line.to_owned()),
        )
        .into_any_element()
}

/// What the project paid for besides time, the latest first.
fn expenses_card(
    shown: &Shown,
    finance: &Finance,
    (focus, every, stops): (Vec<FocusHandle>, bool, &Stops),
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let exact = |minor| Money::new(minor, finance.currency).exact();
    let count = finance.expenses.len();
    let amounts = finance.expenses.iter();
    let amounts = amounts.map(|row| Money::new(row.amount_minor, finance.currency));
    let total = domain::expense_total(amounts, finance.currency);
    let sub = if count == 0 {
        "What it paid for besides time".to_owned()
    } else {
        format!("{} in all, counted in the profit", total.exact())
    };
    let add = shown.may.spend.then(|| {
        small("budget-expense-add", "Add expense", &stops.expense, p)
            .on_click(cx.listener(|this, _, window, cx| this.add_expense(window, cx)))
    });
    let shell = card("budget-expenses-card", "Expenses", &page)
        .h_full()
        .font_features(theme::tabular())
        .child(card_head(("Expenses", sub), div().children(add), &page));
    if count == 0 {
        let line = if shown.may.spend {
            "Add software, travel or anything else it pays for."
        } else {
            "Admins and the project lead add what this project pays for."
        };
        return shell.child(nothing("No expenses yet", line, &page));
    }
    let mut rows = Vec::with_capacity(focus.len());
    for (expense, focus) in finance.expenses.iter().zip(&focus) {
        let day = date_text(expense.day, today());
        let amount = exact(expense.amount_minor);
        let billable = if expense.billable { ", billable" } else { "" };
        let label = format!("{}, {amount}, {day}{billable}", expense.category);
        let more = if expense.note.is_empty() {
            day
        } else {
            format!("{day} \u{b7} {}", expense.note)
        };
        let pill = expense.billable.then(|| {
            div()
                .flex_none()
                .px(px(7.))
                .rounded_full()
                .bg(page.ok_bg)
                .text_size(px(11.5))
                .line_height(px(18.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(page.ok_fg)
                .child("Billable")
        });
        let name = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(medium(expense.category.clone()))
            .children(pill);
        let id: ExpenseId = expense.id;
        let focus = shown.may.spend.then_some(focus);
        let row = list_row(format!("expense-{id}").into(), label, focus, &page)
            .child(two_lines(name, more, &page))
            .child(div().flex_none().child(amount));
        let row = if shown.may.spend {
            row.on_click(cx.listener(move |this, _, window, cx| {
                this.open_expense(id, window, cx);
            }))
        } else {
            row
        };
        rows.push(row.into_any_element());
    }
    let more = (count > LATEST).then(|| {
        let name = if every { "Show the latest" } else { "Show all" };
        let button = small("budget-expenses-more", name, &stops.more, p).on_click(cx.listener(
            |this, _, _, cx| {
                if let Some(budget) = &mut this.budget {
                    budget.every = !budget.every;
                }
                cx.notify();
            },
        ));
        div().flex().child(button)
    });
    shell
        .child(list("budget-expenses", "Expenses", rows, &page))
        .children(more)
}

/// Whose time counts here at what rate.
fn rates_card(
    shown: &Shown,
    finance: &Finance,
    (focus, stops): (Vec<Option<FocusHandle>>, &Stops),
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let exact = |minor| Money::new(minor, finance.currency).exact();
    let sub = if finance.unrated > 0 {
        let time = duration_text(finance.unrated);
        format!("{time} has no rate, so it is not in the cost")
    } else {
        "What an hour costs and is billed at".to_owned()
    };
    let manage = small("budget-rates-manage", "Manage rates", &stops.rates, p).on_click(
        cx.listener(|this, _, window, cx| {
            title_bar::settings(this, Section::Rates, window, cx);
        }),
    );
    let shell = card("budget-rates-card", "Rates that count here", &page)
        .h_full()
        .font_features(theme::tabular())
        .child(card_head(
            ("Rates that count here", sub),
            div().child(manage),
            &page,
        ));
    if finance.rates.is_empty() {
        let line = if shown.may.rates {
            "Set what an hour of each person costs, and Loomis works out the money."
        } else {
            "Admins with finance access set what an hour of each person costs."
        };
        return shell.child(nothing("No rates yet", line, &page));
    }
    let mut rows = Vec::with_capacity(finance.rates.len());
    for (person, focus) in finance.rates.iter().zip(focus) {
        let (more, figure, under) = match &person.rate {
            Some((_, rate)) => {
                let place = if rate.project.is_some() {
                    "This project"
                } else {
                    "Every project"
                };
                let margin = rate.bill.and_then(|bill| rate_margin(rate.per_hour, bill));
                let billed = rate.bill.map_or_else(
                    || "not billed".to_owned(),
                    |bill| format!("billed {}", exact(bill)),
                );
                let billed = match margin {
                    Some(margin) => format!("{billed}, {margin}% margin"),
                    None => billed,
                };
                (
                    format!("{place}, from {}", date_text(rate.from, today())),
                    format!("{} an hour", exact(rate.per_hour)),
                    billed,
                )
            }
            None => (
                "Time logged here isn\u{2019}t priced".to_owned(),
                "No rate".to_owned(),
                if shown.may.rates { "Set a rate" } else { "" }.to_owned(),
            ),
        };
        let label = format!("{}, {figure}, {under}, {more}", person.name);
        let (user, id) = (person.user, person.rate.map(|(id, _)| id));
        let selector = format!("budget-rate-{user}");
        let row = list_row(
            selector.into(),
            label,
            focus.as_ref().filter(|_| shown.may.rates),
            &page,
        )
        .child(ui::avatar(&person.name, person.slot, 28., p))
        .child(two_lines(medium(person.name.clone()), more, &page))
        .child(
            div()
                .flex_none()
                .flex()
                .flex_col()
                .items_end()
                .gap(px(1.))
                .child(figure)
                .child(div().text_size(px(12.5)).text_color(page.mu).child(under)),
        );
        let row = if shown.may.rates {
            row.when(focus.is_none(), |row| {
                row.role(Role::Button).tab_index(0).clickable()
            })
            .on_click(cx.listener(move |this, _, window, cx| match id {
                Some(id) => this.open_rate(id, window, cx),
                None => this.open_rate_form(Some(user), None, window, cx),
            }))
        } else {
            row
        };
        rows.push(row.into_any_element());
    }
    shell.child(list("budget-rates", "Rates", rows, &page))
}

#[cfg(test)]
mod tests;
