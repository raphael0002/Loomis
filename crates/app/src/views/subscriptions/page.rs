//! What Subscriptions shows: the figures, then the rows by when they renew.
use crate::ui::Clickable as _;
use std::cmp::Reverse;

use client::Model;
use domain::{
    Action, Currency, Money, ProjectId, RENEWAL_REMINDERS, Renewal, SubscriptionId,
    SubscriptionKind, SubscriptionState, renewal,
};
use gpui_kit::{
    AnyElement, ClickEvent, Div, FontWeight, MouseButton, MouseDownEvent, Rgba, Role, SharedString,
    Stateful, Toggled, Window, div, prelude::*, transparent_black,
};
use protocol::SubscriptionRow;

use super::{
    super::{
        Workspace,
        people::kit as form,
        planning::{date_text, today},
        sprints::{
            kit,
            lines::{Line, Rows, lines},
            menu::{self, Look, Mark, Row},
        },
    },
    Order, Stops,
};
use crate::{
    icons::Icon,
    motion,
    scale::px,
    shell::browsable,
    theme::{self, Palette},
    ui::{
        self,
        tokens::{self, PageColors},
    },
};

/// How tall a row is.
const ROW: f32 = 62.;
/// A list wider than this has room for what each comes to in a month.
const ROOMY: f32 = 620.;
/// The menu a right press opens.
const RIGHT_MENU: &str = "subscription-menu";

const ORDERS: [(Order, &str); 3] = [
    (Order::Renewal, "Next renewal"),
    (Order::Name, "Name"),
    (Order::Cost, "Highest cost"),
];

/// A heading and the rows under it.
struct Section {
    group: Group,
    rows: Vec<Paid>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Group {
    Standing(Renewal),
    Archived,
}

impl Group {
    const fn name(self) -> &'static str {
        match self {
            Self::Standing(Renewal::Late) => "Late",
            Self::Standing(Renewal::Soon) => "Due in 30 days",
            Self::Standing(Renewal::Later) => "Later",
            Self::Standing(Renewal::Stopped) => "Paused and cancelled",
            Self::Archived => "Archived",
        }
    }
}

/// One as the page draws it.
#[derive(Clone)]
struct Paid {
    row: SubscriptionRow,
    group: Group,
    /// Its price, when this app knows the currency.
    price: Option<Money>,
    /// Who looks after it.
    person: Option<String>,
}

/// What the page is made of, for those who may see it.
struct Shown {
    project: ProjectId,
    name: String,
    may: bool,
    sections: Vec<Section>,
    /// How many there are, whatever shows: live, active and archived.
    counts: (usize, usize, usize),
    figures: [(&'static str, String, (String, bool)); 4],
}

pub(super) const fn kind_icon(kind: SubscriptionKind) -> Icon {
    match kind {
        SubscriptionKind::Domain => Icon::Globe,
        SubscriptionKind::Hosting => Icon::Cloud,
        SubscriptionKind::Media => Icon::Camera,
        SubscriptionKind::Email => Icon::AtSign,
        SubscriptionKind::Software => Icon::Code,
        SubscriptionKind::Other => Icon::Tag,
    }
}

fn paid(model: &Model, row: &SubscriptionRow) -> Paid {
    let currency = row.currency.parse::<Currency>().ok();
    let person = row.person.and_then(|user| model.member(user));
    Paid {
        group: if row.archived {
            Group::Archived
        } else {
            Group::Standing(renewal(row.state, row.next, today()))
        },
        price: currency.map(|currency| Money::new(row.amount_minor, currency)),
        person: person.map(|member| member.name.clone()),
        row: row.clone(),
    }
}

fn sort(rows: &mut [Paid], order: Order) {
    match order {
        // As the model lists them.
        Order::Renewal => {}
        Order::Name => rows.sort_by_cached_key(|one| one.row.name.to_lowercase()),
        // Two currencies cannot be compared, so each stays together.
        Order::Cost => rows.sort_by_cached_key(|one| {
            let year = one.price.map(|price| one.row.cadence.cost(price).year);
            let year = year.map_or(0, Money::minor);
            (one.row.currency.clone(), Reverse(year))
        }),
    }
    rows.sort_by_key(|one| one.group);
}

impl Workspace {
    fn subscription_sections(&self) -> Vec<Section> {
        let (Some(screen), Some(project)) = (&self.subscriptions, self.selected) else {
            return Vec::new();
        };
        let model = self.engine.model();
        let mut all = model.subscriptions(project);
        if screen.archived {
            all.extend(model.archived_subscriptions(project));
        }
        let mut rows: Vec<Paid> = all
            .into_iter()
            .filter(|row| screen.kind.is_none_or(|kind| kind == row.kind))
            .map(|row| paid(&model, row))
            .collect();
        sort(&mut rows, screen.order);
        rows.chunk_by(|one, other| one.group == other.group)
            .filter_map(|rows| {
                Some(Section {
                    group: rows.first()?.group,
                    rows: rows.to_vec(),
                })
            })
            .collect()
    }

    /// The rows as the page lists them, for J and K.
    pub(super) fn subscriptions_in_order(&self) -> Vec<SubscriptionId> {
        let sections = self.subscription_sections().into_iter();
        sections
            .flat_map(|section| section.rows)
            .map(|one| one.row.id)
            .collect()
    }

    /// What the page shows, or the sentence in its place: the rows are on their way, or are not
    /// for this person.
    fn subscriptions_shown(
        &self,
        project: ProjectId,
    ) -> Result<Shown, (&'static str, &'static str)> {
        const WAIT: (&str, &str) = (
            "Loading subscriptions\u{2026}",
            "They come with the next answer of the server.",
        );
        let model = self.engine.model();
        if model.actor(Some(project)).is_none() {
            return Err(WAIT);
        }
        if !self.may_on(project, Action::ViewFinancials) {
            return Err((
                "Subscriptions are for people with finance access",
                "An admin gives it in Settings, under People.",
            ));
        }
        if model.currency().is_none() {
            return Err(WAIT);
        }
        let all = model.subscriptions(project);
        let active = all
            .iter()
            .filter(|row| row.state == SubscriptionState::Active);
        let active = active.count();
        let counts = (
            all.len(),
            active,
            model.archived_subscriptions(project).len(),
        );
        Ok(Shown {
            project,
            name: (model.project(project)).map_or_else(String::new, |row| row.name.clone()),
            may: self.may_on(project, Action::ManageCosts),
            sections: self.subscription_sections(),
            counts,
            figures: figures(&model, project, (active, all.len() - active)),
        })
    }
}

/// A month, a year, the next renewal and how many: each with a quiet word, and whether that is a
/// warning.
fn figures(
    model: &Model,
    project: ProjectId,
    (active, stopped): (usize, usize),
) -> [(&'static str, String, (String, bool)); 4] {
    let costs = model.subscription_costs(project);
    let sum = |amount: fn(&domain::SubscriptionCost) -> Money| {
        let parts: Vec<_> = costs.iter().map(|cost| amount(cost).short()).collect();
        if parts.is_empty() {
            "\u{2013}".to_owned()
        } else {
            parts.join(" + ")
        }
    };
    let (next, near) = model.next_renewal(project).map_or_else(
        || ("\u{2013}".to_owned(), ("none waits".to_owned(), false)),
        |day| {
            let left = day.days() - today().days();
            (date_text(day, today()), (away(left), left < 0))
        },
    );
    let quiet = |text: &str| (text.to_owned(), false);
    let rest = match stopped {
        0 => "all active".to_owned(),
        count => format!("{count} paused or cancelled"),
    };
    [
        ("A month", sum(|cost| cost.month), quiet("on average")),
        (
            "A year",
            sum(|cost| cost.year),
            quiet("at today\u{2019}s prices"),
        ),
        ("Next renewal", next, near),
        ("Active", active.to_string(), (rest, false)),
    ]
}

/// "today", "in 8 days", "3 days late".
fn away(left: i32) -> String {
    let days = |count: i32| match count {
        1 => "1 day".to_owned(),
        count => format!("{count} days"),
    };
    match left {
        0 => "today".to_owned(),
        left if left < 0 => format!("{} late", days(-left)),
        left => format!("in {}", days(left)),
    }
}

/// The page in place of the issues, when open.
pub(in crate::views) fn render(
    this: &mut Workspace,
    _: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let (focus, scroll, stops) = {
        let screen = this.subscriptions.as_ref()?;
        let scroll = screen.walk.scroll.clone();
        (screen.focus.clone(), scroll, screen.stops.clone())
    };
    let p = theme::palette(cx);
    let page = tokens::page(p.mode);
    let project = this.selected?;
    let body = div().pt(px(22.)).px(px(28.)).pb(px(40.));
    let body = body.flex().flex_col().gap(px(18.));
    let body = match this.subscriptions_shown(project) {
        Err((head, text)) => body.child(kit::card(&page).child(kit::nothing(head, text, &page))),
        Ok(shown) => {
            let head = header(this, &shown, &stops, &p, cx);
            let body = body.child(head);
            if shown.counts.0 + shown.counts.2 == 0 {
                body.child(motion::rise_over(
                    "subscriptions-none-in",
                    empty(shown.may, &page, cx),
                    0,
                    motion::RISE,
                ))
            } else {
                let strip = ui::strip("subscriptions-strip", &p)
                    .role(Role::Group)
                    .aria_label("Figures");
                let cells = shown.figures.iter().map(|(name, value, (detail, warns))| {
                    let ink = if *warns { page.bad_fg } else { page.mu };
                    ui::stat_trend(*name, value.clone(), (detail.clone(), ink), None, &p)
                });
                let strip = ui::two_by_two(strip, cells.collect());
                let strip = motion::rise_over("subscriptions-figures-in", strip, 0, motion::RISE);
                let bar = toolbar(this, &shown, &stops, &p, cx);
                let list = list(shown, &page, cx);
                body.child(strip).child(bar).child(motion::rise_over(
                    "subscriptions-list-in",
                    list,
                    50,
                    motion::RISE,
                ))
            }
        }
    };
    let menu = right_menu(this, &p, cx);
    Some(
        div()
            .id("subscriptions")
            .key_context("Subscriptions")
            .track_focus(&focus)
            .role(Role::Region)
            .aria_label("Subscriptions")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .child(body)
            .children(menu)
            .into_any_element(),
    )
}

/// Workspace › project › Subscriptions, the title, the way to the budget and Add.
fn header(
    this: &Workspace,
    shown: &Shown,
    stops: &Stops,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let budget = ui::outlined("subscriptions-budget", "Time & budget", &stops.budget, p)
        .on_click(cx.listener(|this, _, window, cx| this.open_budget(window, cx)))
        .child(ui::icon(Icon::NavRates, 14., page.tx))
        .child(ui::words("Time & budget"));
    let add = shown.may.then(|| {
        ui::primary("subscriptions-add", "Add subscription", &stops.add, p)
            .on_click(cx.listener(|this, _, window, cx| this.add_subscription(window, cx)))
            .child(ui::words("Add subscription"))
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
                    "subscriptions-crumbs",
                    [this.title.clone(), shown.name.clone().into()],
                    "Subscriptions",
                    &page,
                ))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_baseline()
                        .gap_x(px(10.))
                        .gap_y(px(2.))
                        .child(kit::title(
                            "subscriptions-title",
                            "Subscriptions".to_owned(),
                            &page,
                        ))
                        .child(
                            div()
                                .text_size(px(13.))
                                .text_color(page.mu)
                                .child(format!("What {} pays for again and again", shown.name)),
                        ),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(budget)
                .children(add),
        )
}

/// The page before the first one.
fn empty(may: bool, page: &PageColors, cx: &mut Context<Workspace>) -> Div {
    let line = if may {
        "Add the domain, hosting, email or software this project pays for. Loomis adds up the \
         costs and reminds you before each renewal."
    } else {
        "Admins and the project lead add what this project pays for, such as its domain."
    };
    let add = may.then(|| {
        let press = |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
            this.add_subscription(window, cx);
        };
        let name = "Add the first one";
        let button = form::primary("subscriptions-first", name, page, press, cx).child(name);
        div().pb(px(44.)).flex().justify_center().child(button)
    });
    kit::card(page)
        .child(kit::nothing("No subscriptions yet", line, page))
        .children(add)
}

/// Which kind shows, the order, and the archived ones.
fn toolbar(
    this: &mut Workspace,
    shown: &Shown,
    stops: &Stops,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let (now, order, every) = this
        .subscriptions
        .as_ref()
        .map_or((None, Order::Renewal, false), |screen| {
            (screen.kind, screen.order, screen.archived)
        });
    let kinds = move |_: &Workspace| {
        let all = Row::new("Every kind", |this, _, cx| {
            this.show_subscription_kind(None, cx);
        })
        .on(now.is_none());
        let each = SubscriptionKind::ALL.into_iter().map(|kind| {
            Row::new(kind.label(), move |this, _, cx| {
                this.show_subscription_kind(Some(kind), cx);
            })
            .mark(Mark::Icon(kind_icon(kind)))
            .on(now == Some(kind))
        });
        std::iter::once(all).chain(each).collect()
    };
    let orders = move |_: &Workspace| {
        let row = |(each, name): (Order, &'static str)| {
            Row::new(name, move |this, _, cx| {
                if let Some(screen) = &mut this.subscriptions {
                    screen.order = each;
                }
                cx.notify();
            })
            .on(each == order)
        };
        ORDERS.into_iter().map(row).collect()
    };
    let kind = now.map_or("Every kind", SubscriptionKind::label);
    let kind = Drop {
        id: "subscriptions-kind",
        title: "Kind",
        value: kind,
        icon: Icon::Lines,
    };
    let sorted = ORDERS.iter().find(|(each, _)| *each == order);
    let sorted = Drop {
        id: "subscriptions-sort",
        title: "Sort by",
        value: sorted.map_or("Next renewal", |(_, name)| name),
        icon: Icon::Sort,
    };
    let kind = dropdown(this, &kind, &stops.kind, kinds, p, cx);
    let sorted = dropdown(this, &sorted, &stops.sort, orders, p, cx);
    let archived = (shown.counts.2 > 0).then(|| {
        let name = if every {
            "Hide archived"
        } else {
            "Show archived"
        };
        ui::outlined("subscriptions-archived", name, &stops.archived, p)
            .ml_auto()
            .border_color(page.b2)
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(screen) = &mut this.subscriptions {
                    screen.archived = !screen.archived;
                }
                cx.notify();
            }))
            .child(ui::words(name))
            .child(ui::count(shown.counts.2, p))
    });
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(10.))
        .child(kind)
        .child(sorted)
        .children(archived)
}

/// A button of the toolbar that opens its choices.
struct Drop {
    id: &'static str,
    title: &'static str,
    value: &'static str,
    icon: Icon,
}

fn dropdown(
    this: &mut Workspace,
    drop: &Drop,
    focus: &gpui_kit::FocusHandle,
    rows: impl FnOnce(&Workspace) -> Vec<Row>,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let look = Look {
        title: drop.title.into(),
        width: 190.,
        right: false,
        under: 36.,
    };
    let id = drop.id;
    let menu = menu::under(this, id, &look, rows, p, cx);
    let label = format!("{}, {}. Change", drop.title, drop.value);
    let button = ui::outlined(id, drop.title, focus, p)
        .accessibility_label(label)
        .px(px(12.))
        .rounded(px(10.))
        .border_color(page.b2)
        .gap(px(7.))
        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
            this.press_menu(&id.into(), event, window, cx);
        }))
        .child(ui::icon(drop.icon, 15., page.mu))
        .child(ui::words(drop.value))
        .child(ui::icon(Icon::ChevronDown, 12., page.mu));
    div().relative().flex_none().child(button).children(menu)
}

/// Late, Due in 30 days, Later, Paused and cancelled, and the archived ones when asked for.
fn list(shown: Shown, page: &PageColors, cx: &mut Context<Workspace>) -> Div {
    let may = shown.may;
    let card = kit::card(page)
        .p(px(8.))
        .flex()
        .flex_col()
        .gap(px(12.))
        .font_features(theme::tabular());
    if shown.sections.is_empty() {
        let text = if shown.counts.0 == 0 {
            "Every subscription of this project is archived."
        } else {
            "No subscription is of this kind."
        };
        return card.child(kit::nothing("Nothing here", text, page));
    }
    let project = shown.project;
    let sections = shown.sections.into_iter().map(|section| {
        let (name, count) = (section.group.name(), section.rows.len());
        let late = section.group == Group::Standing(Renewal::Late);
        let ink = if late { page.bad_fg } else { page.tx3 };
        let head = div()
            .id(SharedString::from(format!(
                "subscriptions-{project}-{name}"
            )))
            .role(Role::Heading)
            .aria_label(format!("{name}, {count}"))
            .h(px(28.))
            .px(px(12.))
            .flex()
            .items_center()
            .gap(px(7.))
            .text_size(px(13.))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(ink)
                    .child(name),
            )
            .child(div().text_color(page.mu).child(count.to_string()));
        let rows = Rows {
            items: section.rows,
            height: ROW,
            id: |one: &Paid| one.row.id,
            walk: |this| this.subscriptions.as_mut().map(|screen| &mut screen.walk),
        };
        let draw = move |this: &mut Workspace, one: &Paid, line: &Line, cx: &mut Context<_>| {
            row(this, (one, may), line, cx)
        };
        div()
            .flex()
            .flex_col()
            .child(head)
            .child(lines(rows, draw, cx))
    });
    card.children(sections.collect::<Vec<_>>())
}

/// "Jan 5" over "in 8 days", or how it stands when nothing waits; the second with its ink.
fn when(one: &Paid, page: &PageColors) -> (String, String, Rgba) {
    let date = date_text(one.row.next, today());
    let left = one.row.next.days() - today().days();
    let ink = match one.group {
        Group::Standing(Renewal::Late) => page.bad_fg,
        Group::Standing(Renewal::Soon) => page.warn_fg,
        Group::Standing(Renewal::Later | Renewal::Stopped) | Group::Archived => page.mu,
    };
    match one.row.state {
        _ if one.row.archived => ("Archived".to_owned(), date, ink),
        SubscriptionState::Active => (date, away(left), ink),
        SubscriptionState::Paused => ("Paused".to_owned(), date, ink),
        SubscriptionState::Cancelled => ("Cancelled".to_owned(), date, ink),
    }
}

/// A figure at the right of a row, with a smaller one under it.
fn two_lines(over: String, ink: Rgba, under: String, faint: Rgba) -> Div {
    div()
        .flex_none()
        .flex()
        .flex_col()
        .items_end()
        .gap(px(2.))
        .child(div().text_size(px(13.5)).text_color(ink).child(over))
        .child(div().text_size(px(12.5)).text_color(faint).child(under))
}

/// A row: a press opens it to change, a right press its menu.
fn row(
    this: &mut Workspace,
    (one, may): (&Paid, bool),
    line: &Line,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(line.p.mode);
    let (id, name) = (one.row.id, one.row.name.clone());
    let cadence = one.row.cadence.to_string();
    let price = (one.price).map_or_else(|| one.row.currency.clone(), |price| price.exact());
    let month = one.price.map(|price| one.row.cadence.cost(price).month);
    let month = month.map_or_else(String::new, |month| format!("{} a month", month.exact()));
    let (date, left, ink) = when(one, &page);
    let auto = one.row.auto.then(|| "renews by itself".to_owned());
    let provider = Some(one.row.provider.clone()).filter(|provider| !provider.is_empty());
    let about: Vec<String> = (provider.into_iter())
        .chain([cadence])
        .chain(auto)
        .chain(one.person.clone())
        .collect();
    let about = about.join(" \u{b7} ");
    let kind = one.row.kind;
    let says = format!(
        "{name}, {}, {about}, {price}, {month}, {date}, {left}",
        kind.label()
    );
    let selector = format!("subscription-{name}");
    let hov = page.row_hov_card;
    // Offered from the first reminder on: a second press must not find the next renewal waiting.
    let near = one.row.next.days() - today().days() <= i32::from(RENEWAL_REMINDERS[0]);
    let active = !one.row.archived && one.row.state == SubscriptionState::Active;
    let paid = (may && active && near).then(|| paid_button(id, &name, &page, cx));
    let more = more(this, one, may, line.p, cx);
    let two = |over, under, ink| two_lines(over, page.tx, under, ink);
    div()
        .id(SharedString::from(format!("subscription-{id}")))
        .debug_selector(move || selector)
        .role(if may { Role::Button } else { Role::ListItem })
        .aria_label(says)
        .track_focus(line.focus)
        .w_full()
        .h(px(ROW))
        .px(px(12.))
        .flex()
        .items_center()
        .gap(px(14.))
        .rounded(px(10.))
        .border_1()
        .border_color(transparent_black())
        .focus_visible(|row| row.border_color(tokens::FOCUS_RING))
        .when(may, |row| {
            row.clickable()
                .hover(move |row| row.bg(hov))
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    // The second press on "Mark renewed" falls here, as that button is gone by then.
                    if event.click_count() < 2 {
                        this.open_subscription(id, window, cx);
                    }
                }))
        })
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                if let Some(screen) = &mut this.subscriptions {
                    screen.aim = Some((id, event.position));
                }
                this.open_page_menu(&RIGHT_MENU.into(), window, cx);
            }),
        )
        .child(ui::icon(kind_icon(kind), 17., page.mu))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .truncate()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(page.tx)
                        .child(name),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(12.5))
                        .text_color(page.mu)
                        .child(about),
                ),
        )
        .children(paid)
        .when(line.width > ROOMY, |row| {
            row.child(two(price, month, page.mu).min_w(px(120.)))
        })
        .child(two(date, left, ink).min_w(px(84.)))
        .child(more)
        .into_any_element()
}

/// Says that the waiting renewal was paid.
fn paid_button(
    id: SubscriptionId,
    name: &str,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let selector = format!("subscription-renewed-{name}");
    let hov = page.hov;
    div()
        .id(SharedString::from(format!("subscription-renewed-{id}")))
        .debug_selector(move || selector)
        .role(Role::Button)
        .aria_label(format!(
            "Mark renewed: {name}. Writes the expense and moves the date on"
        ))
        .tab_index(0)
        .flex_none()
        .h(px(28.))
        .px(px(10.))
        .flex()
        .items_center()
        .rounded(px(8.))
        .border_1()
        .border_color(page.b2)
        .text_size(px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(page.tx)
        .clickable()
        .hover(move |button| button.bg(hov))
        .focus_visible(|button| button.border_color(tokens::FOCUS_RING))
        .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
            cx.stop_propagation();
            // The second press of a double one is not another renewal.
            if event.click_count() < 2 {
                this.renew_subscription(id, cx);
            }
        }))
        .child("Mark renewed")
}

/// The "…" button and what it offers.
fn more(
    this: &mut Workspace,
    one: &Paid,
    may: bool,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let name = one.row.name.clone();
    let id = SharedString::from(format!("subscription-more-{}", one.row.id));
    let rows = choices(&one.row, may);
    // Its place stays, so that the columns stand in line.
    if rows.is_empty() {
        return div().flex_none().size(px(30.));
    }
    let look = Look {
        title: name.clone().into(),
        width: 220.,
        right: true,
        under: 30.,
    };
    let menu = menu::under(this, &id, &look, |_| rows, p, cx);
    let (open, hov) = (menu.is_some(), page.hov);
    let selector = format!("subscription-more-{name}");
    let button = div()
        .id(id.clone())
        .debug_selector(move || selector)
        .role(Role::Button)
        .aria_label(format!("More for {name}"))
        .aria_toggled(Toggled::from(open))
        .tab_index(0)
        .size(px(30.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(8.))
        .border_1()
        .border_color(transparent_black())
        .clickable()
        .hover(move |button| button.bg(hov))
        .focus_visible(|button| button.border_color(tokens::FOCUS_RING))
        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
            cx.stop_propagation();
            this.press_menu(&id, event, window, cx);
        }))
        .child(ui::icon(Icon::More, 16., page.mu));
    div().relative().flex_none().child(button).children(menu)
}

/// The menu of the one that was pressed with the right button.
fn right_menu(
    this: &mut Workspace,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let (id, at) = this.subscriptions.as_ref()?.aim?;
    let row = this.engine.model().subscription(id).cloned()?;
    let rows = choices(&row, this.may_on(row.project, Action::ManageCosts));
    if rows.is_empty() {
        return None;
    }
    let look = Look {
        title: row.name.into(),
        width: 220.,
        right: false,
        under: 0.,
    };
    menu::at(this, (RIGHT_MENU, at), &look, None, |_| rows, p, cx)
}

fn choices(row: &SubscriptionRow, may: bool) -> Vec<Row> {
    let id = row.id;
    let turn = |name: &'static str, icon: Icon, state: SubscriptionState| {
        Row::new(name, move |this, _, cx| {
            this.turn_subscription(id, state, cx);
        })
        .mark(Mark::Icon(icon))
    };
    let (active, paused) = (SubscriptionState::Active, SubscriptionState::Paused);
    let cancel = || turn("Cancelled", Icon::Ban, SubscriptionState::Cancelled);
    let mut rows = Vec::new();
    if may && !row.archived {
        let edit = Row::new("Edit\u{2026}", move |this, window, cx| {
            this.open_subscription(id, window, cx);
        });
        rows.push(edit.mark(Mark::Icon(Icon::Edit)));
        match row.state {
            SubscriptionState::Active => {
                let renewed = Row::new("Mark renewed", move |this, _, cx| {
                    this.renew_subscription(id, cx);
                });
                rows.push(renewed.mark(Mark::Icon(Icon::Check)));
                rows.extend([turn("Pause", Icon::Pause, paused), cancel()]);
            }
            SubscriptionState::Paused => {
                rows.extend([turn("Resume", Icon::Play, active), cancel()]);
            }
            SubscriptionState::Cancelled => rows.push(turn("Start again", Icon::Play, active)),
        }
    }
    if browsable(&row.url) {
        let url = row.url.clone();
        let open = Row::new("Open the website", move |_, _, cx| cx.open_url(&url));
        rows.push(open.mark(Mark::Icon(Icon::Outward)));
    }
    if may {
        let (name, icon, away) = if row.archived {
            ("Restore", Icon::Undo, false)
        } else {
            ("Archive", Icon::Bin, true)
        };
        let put = Row::new(name, move |this, _, cx| {
            this.archive_subscription(id, away, cx);
        });
        rows.push(put.mark(Mark::Icon(icon)).ruled());
    }
    rows
}

impl Workspace {
    fn show_subscription_kind(&mut self, kind: Option<SubscriptionKind>, cx: &mut Context<Self>) {
        if let Some(screen) = &mut self.subscriptions {
            screen.kind = kind;
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests;
