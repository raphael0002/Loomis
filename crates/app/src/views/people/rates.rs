//! Settings › Rates and budgets: what an hour of each person costs and is billed at, and what each
//! project may use. A row opens its form.
use domain::{
    Action, Currency, Day, MembershipStatus, Money, ProjectId, UserId, default_rate, rate_margin,
};
use gpui_kit::{
    AnyElement, Div, Entity, Focusable as _, FontWeight, Role, SharedString, Window,
    component::input::{Input, InputState},
    div,
    prelude::*,
    relative,
};
use protocol::{Billing, BudgetKind};

use super::{
    super::{
        Workspace,
        budget::Gauge,
        conversation::initials,
        planning::{date_text, today},
        project_header::avatar_slots,
        reports,
    },
    forms::{Start, rates_of},
    kit,
};
use crate::{
    icons::Icon,
    scale::px,
    theme::{self, Palette},
    ui::{
        self,
        tokens::{self, PageColors},
    },
};

/// The widths of the tables' columns after the first.
const MONEY: f32 = 116.;
const MARGIN: f32 = 150.;
const FROM: f32 = 116.;
const USED: f32 = 204.;
const BILLS: f32 = 148.;
const EDIT: f32 = 92.;
/// Under this much room a row tells it all under its name instead.
const WIDE: f32 = 820.;
/// A search field helps from here on.
const MANY: usize = 8;

/// One member's default rate, as text; `None` for one without.
struct RateLine {
    user: UserId,
    name: String,
    rate: Option<Amounts>,
}

struct Amounts {
    cost: String,
    bill: Option<String>,
    margin: Option<i32>,
    from: String,
}

/// Every active member by name, with the rate that counts today.
fn rate_lines(this: &Workspace, currency: Currency) -> Vec<RateLine> {
    let model = this.engine.model();
    let rates = rates_of(&model);
    let amount = |minor| Money::new(minor, currency).exact();
    let mut lines: Vec<RateLine> = model
        .members()
        .filter(|member| member.status == MembershipStatus::Active)
        .map(|member| RateLine {
            user: member.user,
            name: member.name.clone(),
            rate: default_rate(member.user, today(), &rates).map(|rate| Amounts {
                cost: amount(rate.per_hour),
                bill: rate.bill.map(amount),
                margin: rate.bill.and_then(|bill| rate_margin(rate.per_hour, bill)),
                // Read from 1970, a date always says its year.
                from: date_text(rate.from, Day::from_ms(0)),
            }),
        })
        .collect();
    lines.sort_by_cached_key(|line| line.name.to_lowercase());
    lines
}

/// The margin as a bar and a number; a loss has no bar.
fn margin_cell(margin: Option<i32>, page: &PageColors) -> Div {
    let Some(margin) = margin else {
        return kit::column(MARGIN).text_color(page.mu).child("–");
    };
    let full = f32::from(i16::try_from(margin.clamp(0, 100)).unwrap_or(0)) / 100.;
    let ink = if margin < 0 { page.bad_fg } else { page.tx2 };
    let bar = div()
        .h_full()
        .w(relative(full))
        .rounded_full()
        .bg(tokens::MARK_DONE);
    kit::column(MARGIN)
        .gap(px(10.))
        .child(
            div()
                .w(px(70.))
                .h(px(5.))
                .rounded_full()
                .bg(page.track)
                .child(bar),
        )
        .child(div().text_color(ink).child(format!("{margin}%")))
}

/// The section: rates for finance members, then the projects' budgets.
pub(super) fn render(
    this: &Workspace,
    p: &Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Div {
    let currency = {
        let model = this.engine.model();
        model.currency().filter(|_| model.finance())
    };
    let line = if currency.is_some() {
        "What people cost, what clients pay, and what each project may use."
    } else {
        "What each project may use."
    };
    let width = this.page_width(window);
    // The list of sections stands beside the page, or over it on a narrow one.
    let room = if width <= 760. {
        width - 32.
    } else {
        width - 290.
    };
    let wide = room >= WIDE;
    kit::section("Rates and budgets", line, None, p)
        .children(currency.map(|currency| {
            kit::zone("settings-money", p, |_, page| {
                currency_card(this, currency, page, cx)
            })
        }))
        .children(currency.map(|currency| {
            kit::zone("settings-rates", p, |p, page| {
                rates_part(this, (currency, wide), (p, page), window, cx)
            })
        }))
        .child(kit::zone("settings-budgets", p, |p, page| {
            budgets_part(this, (currency, wide), (p, page), cx)
        }))
}

fn currency_card(
    this: &Workspace,
    currency: Currency,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let code = currency.to_string();
    let fixed = this.engine.model().currency_in_use();
    let line = if fixed {
        "Every amount is in it. It can change only while no rate or money budget uses it."
    } else {
        "Every amount is in it."
    };
    let row = kit::setting("Currency", line, true, page);
    kit::card(page).child(if this.may_rates() {
        row.child(kit::select(
            "rates-currency",
            "Currency",
            code,
            page,
            Workspace::open_currency,
            cx,
        ))
    } else {
        row.child(kit::plain(code, page))
    })
}

/// A part's name and what it is about, and what stands at its end.
fn part_head(name: &'static str, line: &'static str, end: Option<Div>, page: &PageColors) -> Div {
    div()
        .mb(px(10.))
        .flex()
        .flex_wrap()
        .items_end()
        .gap_x(px(16.))
        .gap_y(px(10.))
        .child(
            div()
                .flex_1()
                .min_w(px(240.))
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .id(name)
                        .role(Role::Heading)
                        .aria_label(name)
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(name),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .line_height(px(18.))
                        .text_color(page.mu)
                        .child(line),
                ),
        )
        .children(end)
}

/// A table's row; `open` is what its press and its button do, with the button's name.
fn row<F>(
    id: &str,
    label: &str,
    open: Option<(&'static str, F)>,
    page: &PageColors,
    cells: impl IntoIterator<Item = Div>,
    cx: &mut Context<Workspace>,
) -> AnyElement
where
    F: Fn(&mut Workspace, &mut Window, &mut Context<Workspace>) + Clone + 'static,
{
    let hov = page.row_hov;
    let line = div()
        .id(SharedString::from(id.to_owned()))
        .debug_selector(|| id.to_owned())
        .role(Role::ListItem)
        .aria_label(label.to_owned())
        .min_h(px(58.))
        .px(px(16.))
        .py(px(8.))
        .border_t_1()
        .border_color(page.b1)
        .flex()
        .items_center()
        .text_size(px(13.5))
        .children(cells);
    let Some((name, open)) = open else {
        return line.into_any_element();
    };
    let press = open.clone();
    let button = kit::button(
        format!("{id}-edit"),
        format!("{name}: {label}"),
        page,
        open,
        cx,
    )
    .h(px(30.))
    .px(px(10.))
    .rounded(px(8.))
    .child(name);
    line.cursor_pointer()
        .hover(move |row| row.bg(hov))
        .on_click(cx.listener(move |this, _, window, cx| press(this, window, cx)))
        .child(kit::column(EDIT).justify_end().child(button))
        .into_any_element()
}

/// A row's first cell: a mark, a name and, when `more` is there, a line under it.
fn first_cell(
    mark: impl IntoElement,
    name: impl IntoElement,
    more: Option<String>,
    page: &PageColors,
) -> Div {
    kit::wide().gap(px(11.)).pr(px(12.)).child(mark).child(
        div()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(1.))
            .child(div().truncate().font_weight(FontWeight::MEDIUM).child(name))
            .children(more.map(|more| {
                div()
                    .text_size(px(12.5))
                    .line_height(px(18.))
                    .text_color(page.mu)
                    .child(more)
            })),
    )
}

fn find_field(
    find: &Entity<InputState>,
    page: &PageColors,
    window: &Window,
    cx: &Context<Workspace>,
) -> Div {
    let ring = find.focus_handle(cx).is_focused(window);
    kit::field_box(page)
        .debug_selector(|| "rates-find".to_owned())
        .w(px(220.))
        .when(ring, |field| field.border_color(tokens::FOCUS_RING))
        .child(ui::icon(Icon::Search, 14., page.mu))
        .child(
            Input::new(find)
                .aria_label("Find a person")
                .appearance(false)
                .px_0()
                .py_0()
                .text_size(px(13.)),
        )
}

/// Everyone's default rate, each opening its form for those who may set it.
fn rates_part(
    this: &Workspace,
    (currency, wide): (Currency, bool),
    (p, page): (&Palette, &PageColors),
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Div {
    let may = this.may_rates();
    let slots = avatar_slots(&this.engine.model());
    let lines = rate_lines(this, currency);
    let find = this.people.as_ref().map(|people| people.find.clone());
    let find = find.filter(|_| lines.len() > MANY);
    let query = find.as_ref().map_or_else(String::new, |find| {
        find.read(cx).value().trim().to_lowercase()
    });
    let field = find.map(|find| find_field(&find, page, window, cx));
    let mut rows = Vec::with_capacity(lines.len());
    for line in lines
        .into_iter()
        .filter(|line| line.name.to_lowercase().contains(&query))
    {
        let user = line.user;
        let said = line.rate.as_ref().map_or_else(
            || "no rate yet".to_owned(),
            |rate| {
                let billed = rate
                    .bill
                    .as_ref()
                    .map_or_else(|| "not billed".to_owned(), |bill| format!("billed {bill}"));
                let margin = rate.margin.map(|margin| format!(", {margin}% margin"));
                format!(
                    "{} an hour, {billed}{}",
                    rate.cost,
                    margin.unwrap_or_default()
                )
            },
        );
        let label = match &line.rate {
            Some(rate) => format!("{}, {said}, from {}", line.name, rate.from),
            None => format!("{}, {said}", line.name),
        };
        let mark = initials(&line.name, slots.get(&user).copied(), 30., 11., p);
        // On a wide table only someone without a rate has a line under the name.
        let more = (!wide || line.rate.is_none()).then_some(said);
        let mut cells = vec![first_cell(mark, line.name, more, page)];
        if wide {
            let dash = || "–".to_owned();
            let quiet = |cell: Div, on: bool| cell.when(on, |cell| cell.text_color(page.mu));
            let (cost, bill, margin, from) = line.rate.map_or_else(
                || (dash(), None, None, dash()),
                |rate| (rate.cost, rate.bill, rate.margin, rate.from),
            );
            cells.push(quiet(kit::column(MONEY), cost == "–").child(cost));
            cells.push(quiet(kit::column(MONEY), bill.is_none()).child(bill.unwrap_or_else(dash)));
            cells.push(margin_cell(margin, page));
            cells.push(kit::column(FROM).text_color(page.tx3).child(from));
        }
        let name = if label.ends_with("no rate yet") {
            "Set a rate"
        } else {
            "Edit"
        };
        let open = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
            this.open_rate_form(Some(user), None, window, cx);
        };
        let open = may.then_some((name, open));
        rows.push(row(
            &format!("rate-row-{user}"),
            &label,
            open,
            page,
            cells,
            cx,
        ));
    }
    let table = if rows.is_empty() {
        kit::card(page).child(kit::nothing(
            "Nobody by that name",
            "Try another name.",
            page,
        ))
    } else {
        let head = wide.then(|| {
            kit::table_head(page)
                .child(kit::wide().child("Person"))
                .child(kit::column(MONEY).child("Cost an hour"))
                .child(kit::column(MONEY).child("Billed an hour"))
                .child(kit::column(MARGIN).child("Margin"))
                .child(kit::column(FROM).child("Starts on"))
                .when(may, |head| head.child(kit::column(EDIT)))
        });
        list("rates", "Rates", head, rows, page)
    };
    let line = if may {
        "Margin is what is left of a billed hour after its cost. A project can have rates of its own."
    } else {
        "Only admins with finance access can change these."
    };
    div()
        .child(part_head("Rates", line, field, page))
        .child(table.font_features(theme::tabular()))
}

/// Rows in a card, under the names of their columns when those show.
fn list(
    id: &'static str,
    label: &'static str,
    head: Option<Div>,
    rows: Vec<AnyElement>,
    page: &PageColors,
) -> Div {
    // The first row's own hairline is under the head, or hidden by the card's edge.
    let bare = head.is_none();
    kit::card(page).overflow_hidden().children(head).child(
        div()
            .id(id)
            .role(Role::List)
            .aria_label(label)
            .when(bare, |list| list.mt(px(-1.)))
            .children(rows),
    )
}

/// A project's budgets as a row shows them.
struct BudgetLine {
    project: ProjectId,
    name: String,
    colour: String,
    hours: Gauge,
    money: Option<Gauge>,
    bills: Option<String>,
}

fn budget_lines(this: &Workspace, currency: Option<Currency>) -> Vec<BudgetLine> {
    let model = this.engine.model();
    let mut lines: Vec<BudgetLine> = model
        .projects()
        .filter(|project| !project.archived)
        .map(|project| {
            let id = project.id;
            let minutes = i64::try_from(model.logged_minutes(id)).unwrap_or(i64::MAX);
            let cost = model.project_cost(id).map_or(0, |cost| cost.cost_minor);
            let bills = |currency| match model.billing(id) {
                Some(row) if row.billing == Billing::TimeMaterials => {
                    "Time and materials".to_owned()
                }
                Some(row) if row.billing == Billing::FixedFee => {
                    let fee = Money::new(row.fee_minor.unwrap_or(0), currency);
                    format!("Fixed fee, {}", fee.short())
                }
                Some(row) if row.billing == Billing::Unknown => "Another way".to_owned(),
                _ => "Not billed".to_owned(),
            };
            BudgetLine {
                project: id,
                name: project.name.clone(),
                colour: project.color.clone(),
                hours: Gauge::new(minutes, model.budget(id, BudgetKind::Hours)),
                money: currency.map(|_| Gauge::new(cost, model.budget(id, BudgetKind::Money))),
                bills: currency.map(bills),
            }
        })
        .collect();
    lines.sort_by_cached_key(|line| line.name.to_lowercase());
    lines
}

/// "307 h of 400 h", or what is used and that nothing limits it.
fn used_text(gauge: &Gauge, text: &dyn Fn(i64) -> String) -> String {
    gauge.budget.map_or_else(
        || format!("{}, no budget", text(gauge.used)),
        |budget| format!("{} of {}", text(gauge.used), text(budget)),
    )
}

/// What is used of a budget, over its meter; near or past the limit it says so.
fn used_cell(gauge: &Gauge, text: &dyn Fn(i64) -> String, p: &Palette, page: &PageColors) -> Div {
    let limit = gauge.warning(page);
    kit::column(USED).pr(px(22.)).child(
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .gap(px(8.))
                    .text_size(px(12.5))
                    .text_color(if gauge.budget.is_some() {
                        page.tx
                    } else {
                        page.mu
                    })
                    .child(used_text(gauge, text))
                    .children(limit.map(|(_, word, ink)| {
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(ink)
                            .child(word)
                    })),
            )
            .children(gauge.budget.map(|_| gauge.meter(p))),
    )
}

/// Every open project's budgets, each opening its form for those who may set it.
fn budgets_part(
    this: &Workspace,
    (currency, wide): (Option<Currency>, bool),
    (p, page): (&Palette, &PageColors),
    cx: &mut Context<Workspace>,
) -> Div {
    let money = move |minor| {
        currency.map_or_else(String::new, |currency| Money::new(minor, currency).short())
    };
    let lines = budget_lines(this, currency);
    let mut rows: Vec<AnyElement> = Vec::with_capacity(lines.len());
    let mut any = false;
    for line in lines {
        let project = line.project;
        let may = this.may_on(project, Action::ManageBudget);
        any |= may;
        let mut said = vec![used_text(&line.hours, &reports::hours)];
        said.extend(line.money.as_ref().map(|gauge| used_text(gauge, &money)));
        said.extend(line.bills.clone());
        let warned = [Some(&line.hours), line.money.as_ref()];
        let warned = warned.into_iter().flatten().find_map(|g| g.warning(page));
        let label = format!("{}, {}", line.name, said.join(", "));
        let label = match warned {
            Some((word, ..)) => format!("{label}, {word}"),
            None => label,
        };
        let mark = div()
            .size(px(9.))
            .flex_none()
            .rounded_full()
            .bg(theme::hex(&line.colour, page.b4));
        let more = (!wide).then(|| said.join(" \u{b7} "));
        // A narrow row says its warning beside the name, as it has no meters.
        let warned = warned.filter(|_| !wide).map(|(_, word, ink)| {
            div()
                .flex_none()
                .text_size(px(12.5))
                .text_color(ink)
                .child(word)
        });
        let name = div()
            .flex()
            .items_baseline()
            .gap(px(8.))
            .child(div().truncate().child(line.name))
            .children(warned);
        let mut cells = vec![first_cell(mark, name, more, page)];
        if wide {
            cells.push(used_cell(&line.hours, &reports::hours, p, page));
            cells.extend(line.money.map(|gauge| used_cell(&gauge, &money, p, page)));
            cells.extend(line.bills.map(|bills| {
                kit::column(BILLS)
                    .text_size(px(13.))
                    .text_color(page.tx3)
                    .child(bills)
            }));
        }
        let open = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
            this.open_budget_form(project, Start::Hours, window, cx);
        };
        let open = may.then_some(("Edit", open));
        rows.push(row(
            &format!("budget-row-{project}"),
            &label,
            open,
            page,
            cells,
            cx,
        ));
    }
    let line = if any {
        "What each project may use, and how the client pays for it."
    } else {
        "Only admins and project leads who see budgets can change these."
    };
    let table = if rows.is_empty() {
        kit::card(page).child(kit::nothing(
            "No projects yet",
            "Create one with Ctrl+Shift+N.",
            page,
        ))
    } else {
        let head = wide.then(|| {
            kit::table_head(page)
                .child(kit::wide().child("Project"))
                .child(kit::column(USED).child("Hours"))
                .when(currency.is_some(), |head| {
                    head.child(kit::column(USED).child("Money"))
                        .child(kit::column(BILLS).child("How it bills"))
                })
                .when(any, |head| head.child(kit::column(EDIT)))
        });
        list("budgets", "Budgets", head, rows, page)
    };
    div()
        .child(part_head("Budgets", line, None, page))
        .child(table.font_features(theme::tabular()))
}
