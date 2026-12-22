//! Settings' other sections: General, Roles and access, Rates, Integrations and Shortcuts, and the
//! table they share with Members (`design/v3/source/Settings.dc.html:96-197`).
use domain::{Day, MembershipStatus, Money, ProjectId, Rate, default_rate, rate_margin};
use gpui_kit::{
    Action, AnyElement, Div, FontWeight, Role, SharedString, Stateful, div, prelude::*, relative,
    transparent_black,
};

use super::{
    super::{
        ChangeCurrency, ChangeTimeZone, ToggleTheme, Workspace, commands,
        planning::{date_text, today},
    },
    members::switch,
};
use crate::{icons::Icon, scale::px, spots, theme, ui, ui::tokens};

/// What each role may do, as `domain::permission` decides it. The design's "Billing and workspace
/// deletion" is not here: Loomis has neither.
const ALLOWED: [(&str, [&str; 4]); 6] = [
    ("View projects they belong to", ["Yes", "Yes", "Yes", "Yes"]),
    (
        "Create and edit tasks",
        ["Yes", "Yes", "In their projects", "Edit assigned"],
    ),
    ("Create projects", ["Yes", "Yes", "If allowed", "No"]),
    ("Manage members", ["Yes", "Yes", "No", "No"]),
    (
        "Manage integrations",
        ["Yes", "Yes", "In projects they lead", "No"],
    ),
    (
        "See rates, costs and money budgets",
        [
            "With finance access",
            "With finance access",
            "With finance access",
            "No",
        ],
    ),
];

/// What a branch or pull request does to its task (`domain::automation`); always on.
const AUTOMATIONS: [(&str, &str); 4] = [
    ("Branch created with the task ID", "In progress"),
    ("Pull request opened", "In review"),
    (
        "Pull request that says \u{201c}fixes\u{201d} and the task ID merged to the default branch",
        "Done",
    ),
    ("Pull request closed without merge", "Previous status"),
];

/// A section's title and its line; an action may follow at the end.
pub(super) fn head(title: &'static str, line: impl IntoElement, page: &tokens::PageColors) -> Div {
    div().flex().flex_wrap().items_end().gap(px(12.)).child(
        div()
            .flex_1()
            .min_w(px(260.))
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .id("settings-section")
                    .role(Role::Heading)
                    .aria_label(title)
                    .text_size(px(22.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(div().text_size(px(14.)).text_color(page.tx3).child(line)),
    )
}

/// A table's frame, scrolling sideways when narrower than its columns.
pub(super) fn table(id: &'static str, page: &tokens::PageColors) -> Stateful<Div> {
    div()
        .id(id)
        .w_full()
        .overflow_x_scroll()
        .rounded(px(14.))
        .border_1()
        .border_color(page.b1)
}

pub(super) fn table_head(page: &tokens::PageColors) -> Div {
    div()
        .h(px(40.))
        .flex()
        .items_center()
        .rounded_t(px(13.))
        .border_b_1()
        .border_color(page.b1)
        .bg(page.thead)
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(page.mu)
}

pub(super) fn heading_cell(name: &'static str, width: f32) -> Div {
    div()
        .w(relative(width))
        .flex_none()
        .px(px(16.))
        .truncate()
        .child(name)
}

/// A read-only row, `height` px, read as one line.
fn line_row(
    id: SharedString,
    label: String,
    (height, last): (f32, bool),
    page: &tokens::PageColors,
) -> Stateful<Div> {
    let hov = page.thead;
    div()
        .id(id)
        .role(Role::ListItem)
        .aria_label(label)
        .h(px(height))
        .flex()
        .items_center()
        .text_size(px(14.))
        .when(!last, |row| row.border_b_1().border_color(page.b1))
        .when(last, |row| row.rounded_b(px(13.)))
        .hover(move |row| row.bg(hov))
}

/// Who may do what, in the four roles (`Settings.dc.html:96-121`).
pub(super) fn roles(page: &tokens::PageColors) -> Div {
    let names = ["Owner", "Admin", "Member", "Guest"];
    let line = "Four fixed roles keep permissions simple. Project leads can manage their own \
                project's settings.";
    let rows = ALLOWED.iter().enumerate().map(|(at, (what, who))| {
        let each: Vec<String> = names
            .iter()
            .zip(who)
            .map(|(role, may)| format!("{role} {may}"))
            .collect();
        line_row(
            format!("role-row-{at}").into(),
            format!("{what}: {}", each.join(", ")),
            (44., at + 1 == ALLOWED.len()),
            page,
        )
        .child(div().w(relative(0.36)).flex_none().px(px(16.)).child(*what))
        .children(who.iter().map(|may| {
            div()
                .w(relative(0.16))
                .flex_none()
                .text_center()
                .text_color(match *may {
                    "Yes" => page.ok_fg,
                    "No" => page.mu2,
                    _ => page.warn_fg,
                })
                .child(*may)
        }))
    });
    div()
        .flex()
        .flex_col()
        .gap(px(18.))
        .child(head("Roles and access", line, page))
        .child(
            table("roles-table", page).child(
                div()
                    .min_w(px(640.))
                    .child(
                        table_head(page)
                            .child(heading_cell("Permission", 0.36))
                            .children(
                                names.map(|name| heading_cell(name, 0.16).px_0().text_center()),
                            ),
                    )
                    .child(
                        div()
                            .id("roles-rows")
                            .role(Role::List)
                            .aria_label("Roles and access")
                            .children(rows),
                    ),
            ),
        )
}

/// One member's default rate, as text: cost, bill, margin and the day it holds from.
struct RateLine {
    name: String,
    cost: String,
    bill: String,
    margin: Option<i32>,
    from: String,
}

/// Every active member's default rate; dashes for one without.
fn rate_lines(this: &Workspace) -> Vec<RateLine> {
    let model = this.engine.model();
    let currency = model.currency();
    let rates: Vec<Rate> = model
        .rates()
        .into_iter()
        .map(|rate| Rate {
            user: rate.user,
            project: rate.project,
            per_hour: rate.cost_minor,
            bill: rate.bill_minor,
            from: rate.from,
        })
        .collect();
    let amount = |minor: Option<i64>| {
        minor.zip(currency).map_or_else(
            || "–".to_owned(),
            |(minor, currency)| Money::new(minor, currency).exact(),
        )
    };
    let mut lines: Vec<RateLine> = model
        .members()
        .filter(|member| member.status == MembershipStatus::Active)
        .map(|member| {
            let rate = default_rate(member.user, today(), &rates);
            RateLine {
                name: member.name.clone(),
                cost: amount(rate.map(|rate| rate.per_hour)),
                bill: amount(rate.and_then(|rate| rate.bill)),
                margin: rate.and_then(|rate| rate_margin(rate.per_hour, rate.bill?)),
                // Read from 1970, a date always says its year.
                from: rate.map_or_else(
                    || "–".to_owned(),
                    |rate| date_text(rate.from, Day::from_ms(0)),
                ),
            }
        })
        .collect();
    lines.sort_by_cached_key(|line| line.name.to_lowercase());
    lines
}

/// Default rates, for people with finance access (`Settings.dc.html:123-147`).
pub(super) fn rates(this: &Workspace, page: &tokens::PageColors) -> Div {
    let line = "Only people with finance access can see this page. Changes apply from the date \
                you set.";
    let lines = rate_lines(this);
    let count = lines.len();
    let money = |text: String| {
        div()
            .w(relative(0.16))
            .flex_none()
            .px(px(16.))
            .text_right()
            .truncate()
            .font_family(theme::MONO)
            .child(text)
    };
    let rows = lines.into_iter().enumerate().map(|(at, line)| {
        let margin = line
            .margin
            .map_or_else(|| "–".to_owned(), |margin| format!("{margin}%"));
        let label = format!(
            "{}, cost {}, bill {}, margin {margin}, from {}",
            line.name, line.cost, line.bill, line.from
        );
        let ink = match line.margin {
            Some(margin) if margin < 0 => page.bad_fg,
            Some(_) => page.ok_fg,
            None => page.mu,
        };
        line_row(
            format!("rate-row-{at}").into(),
            label,
            (48., at + 1 == count),
            page,
        )
        .child(
            div()
                .w(relative(0.34))
                .flex_none()
                .px(px(16.))
                .truncate()
                .font_weight(FontWeight::MEDIUM)
                .child(line.name),
        )
        .child(money(line.cost))
        .child(money(line.bill))
        .child(money(margin).text_color(ink))
        .child(
            div()
                .w(relative(0.18))
                .flex_none()
                .px(px(16.))
                .truncate()
                .text_color(page.tx3)
                .child(line.from),
        )
    });
    let note = "Margin = (bill rate − cost rate) ÷ bill rate. Project-specific rates override \
                these defaults.";
    div()
        .flex()
        .flex_col()
        .gap(px(18.))
        .child(head(
            "Rates",
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(ui::icon(Icon::RatesLock, 14., page.tx3))
                .child(line),
            page,
        ))
        .child(
            table("rates-table", page).child(
                div()
                    .min_w(px(640.))
                    .child(
                        table_head(page)
                            .child(heading_cell("Member", 0.34))
                            .children(
                                ["Cost rate", "Bill rate", "Margin"]
                                    .map(|name| heading_cell(name, 0.16).text_right()),
                            )
                            .child(heading_cell("Effective from", 0.18)),
                    )
                    .child(
                        div()
                            .id("rates-rows")
                            .role(Role::List)
                            .aria_label("Rates")
                            .children(rows),
                    ),
            ),
        )
        .child(div().text_size(px(12.5)).text_color(page.mu).child(note))
}

/// "Connected to the acme organization · 4 repositories", from the repositories' own names.
fn connected_to(repos: &[String]) -> String {
    let mut owners: Vec<&str> = repos
        .iter()
        .filter_map(|repo| repo.split_once('/').map(|(owner, _)| owner))
        .collect();
    owners.sort_unstable();
    owners.dedup();
    let place = match owners.as_slice() {
        [owner] => format!("the {owner} organization"),
        several => several.join(", "),
    };
    let count = if repos.len() == 1 {
        "1 repository".to_owned()
    } else {
        format!("{} repositories", repos.len())
    };
    format!("Connected to {place} · {count}")
}

/// The green "Connected" (`Settings.dc.html:155`).
fn connected_pill(page: &tokens::PageColors) -> Div {
    div()
        .h(px(24.))
        .px(px(8.))
        .rounded_full()
        .border_1()
        .border_color(tokens::CONNECTED_EDGE)
        .bg(tokens::CONNECTED)
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(px(12.))
        .text_color(page.ok_fg)
        .child(div().size(px(6.)).rounded_full().bg(tokens::MARK_DONE))
        .child("Connected")
}

/// A repository and its project; a click opens that project's GitHub page.
fn repo_tile(
    at: usize,
    (repo, id, project): (String, ProjectId, String),
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let hov = page.hov;
    div()
        .id(("repo-tile", at))
        .debug_selector(move || format!("repo-tile-{at}"))
        .role(Role::Link)
        .aria_label(format!("{repo}, {project}. Open its GitHub page"))
        .tab_index(0)
        .flex_1()
        .min_w(px(240.))
        .px(px(11.))
        .py(px(9.))
        .rounded(px(10.))
        .border_1()
        .border_color(page.b1)
        .focus_visible(|tile| tile.border_color(tokens::FOCUS_RING))
        .hover(move |tile| tile.bg(hov))
        .cursor_pointer()
        .flex()
        .items_center()
        .gap(px(10.))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.select_project(id, window, cx);
            this.open_github(window, cx);
        }))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_family(theme::MONO)
                .text_size(px(12.5))
                .child(repo),
        )
        .child(div().text_size(px(12.)).text_color(page.tx3).child(project))
}

/// GitHub: its repositories, each opening its project's GitHub page, and what it does to tasks
/// (`Settings.dc.html:149-184`).
pub(super) fn integrations(
    this: &Workspace,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let repos: Vec<_> = {
        let model = this.engine.model();
        let mut repos: Vec<_> = model
            .projects()
            .filter(|project| !project.archived)
            .flat_map(|project| {
                let repos = model.repos(project.id).into_iter();
                repos.map(|repo| (repo.full_name.clone(), project.id, project.name.clone()))
            })
            .collect();
        repos.sort();
        repos
    };
    let mut names: Vec<String> = repos.iter().map(|(repo, ..)| repo.clone()).collect();
    names.dedup();
    let text = if names.is_empty() {
        "Not connected. Connect a repository on a project's GitHub page.".to_owned()
    } else {
        connected_to(&names)
    };
    let pill = (!names.is_empty()).then(|| connected_pill(page));
    let tiles = repos
        .into_iter()
        .enumerate()
        .map(|(at, repo)| repo_tile(at, repo, page, cx));
    let card = div()
        .p(px(19.))
        .rounded(px(14.))
        .border_1()
        .border_color(page.b1)
        .bg(page.card)
        .flex()
        .flex_col()
        .gap(px(16.))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(12.))
                .child(ui::icon(Icon::GithubCard, 22., page.mu))
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .text_size(px(15.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("GitHub"),
                        )
                        .child(
                            div()
                                .id("github-connected")
                                .role(Role::Label)
                                .aria_label(text.clone())
                                .text_size(px(12.5))
                                .text_color(page.mu)
                                .child(text),
                        ),
                )
                .children(pill),
        )
        .when(!names.is_empty(), |card| {
            card.child(div().flex().flex_wrap().gap(px(8.)).children(tiles))
        })
        .child(automations(page));
    div()
        .flex()
        .flex_col()
        .gap(px(18.))
        .child(head(
            "Integrations",
            "Connect the tools your team already uses.",
            page,
        ))
        .child(card)
}

/// What GitHub does to tasks. Loomis has these always on, so the switches are drawn dim.
fn automations(page: &tokens::PageColors) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(
            div()
                .pb(px(6.))
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(page.mu)
                .child("Automations"),
        )
        .children(AUTOMATIONS.iter().enumerate().map(|(at, (when, then))| {
            div()
                .id(("automation", at))
                .role(Role::Label)
                .aria_label(format!("{when}: {then}, always on"))
                .min_h(px(40.))
                .border_t_1()
                .border_color(page.b1)
                .flex()
                .items_center()
                .gap(px(12.))
                .text_size(px(14.))
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .gap(px(4.))
                        .child(*when)
                        .child(div().text_color(page.mu).child("→"))
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(page.tx2)
                                .child(*then),
                        ),
                )
                .child(switch(true, page).opacity(0.6))
        }))
}

/// A named value in a field's box; with `change`, a button that opens its picker.
fn field(
    id: &'static str,
    name: &'static str,
    value: String,
    change: Option<fn() -> Box<dyn Action>>,
    page: &tokens::PageColors,
) -> Div {
    let hov = page.hov;
    let value_box = div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .h(px(36.))
        .px(px(11.))
        .rounded(px(8.))
        .border_1()
        .border_color(page.b2)
        .bg(page.bg)
        .flex()
        .items_center()
        .text_size(px(14.));
    let value_box = match change {
        Some(action) => value_box
            .role(Role::Button)
            .aria_label(format!("{name}, {value}. Change"))
            .tab_index(0)
            .cursor_pointer()
            .hover(move |field| field.bg(hov))
            .focus_visible(|field| field.border_color(tokens::FOCUS_RING))
            .on_click(move |event, window, cx| {
                spots::click(event);
                window.dispatch_action(action(), cx);
            })
            .child(spots::spot(None)),
        None => value_box
            .role(Role::Label)
            .aria_label(format!("{name}, {value}")),
    };
    div()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(div().text_size(px(12.5)).text_color(page.mu).child(name))
        .child(value_box.child(div().min_w_0().truncate().child(value)))
}

/// The workspace's name, time zone and currency (finance members), and the theme
/// (`Settings.dc.html:186-197`). Each change is saved at once, so there is no Save.
pub(super) fn general(this: &Workspace, mode: theme::Mode) -> Div {
    let page = tokens::page(mode);
    let (zone, currency) = {
        let model = this.engine.model();
        let currency = model.finance().then(|| {
            model
                .currency()
                .map_or_else(|| "Not set".to_owned(), |code| code.to_string())
        });
        (model.time_zone().to_owned(), currency)
    };
    let theme_name = match mode {
        theme::Mode::Dark => "Dark",
        theme::Mode::Light => "Light",
    };
    let may_rates = this.may_rates();
    div()
        .max_w(px(640.))
        .flex()
        .flex_col()
        .gap(px(18.))
        .child(head(
            "General",
            "Workspace name and defaults for new projects.",
            &page,
        ))
        .child(
            div()
                .grid()
                .grid_cols(2)
                .gap(px(16.))
                .child(field(
                    "settings-name",
                    "Workspace name",
                    this.title.to_string(),
                    None,
                    &page,
                ))
                .child(field(
                    "settings-zone",
                    "Time zone",
                    zone,
                    Some(|| Box::new(ChangeTimeZone)),
                    &page,
                ))
                .children(currency.map(|code| {
                    let change: Option<fn() -> Box<dyn Action>> = if may_rates {
                        Some(|| Box::new(ChangeCurrency))
                    } else {
                        None
                    };
                    field("settings-currency", "Default currency", code, change, &page)
                }))
                .child(field(
                    "settings-theme",
                    "Theme",
                    theme_name.to_owned(),
                    Some(|| Box::new(ToggleTheme)),
                    &page,
                )),
        )
}

/// Every command Ctrl+K lists, with the keys that run it.
pub(super) fn shortcuts(p: &theme::Palette) -> Div {
    let page = tokens::page(p.mode);
    let listed: Vec<_> = commands::COMMANDS
        .iter()
        .filter(|command| command.listed)
        .collect();
    let count = listed.len();
    let rows = listed.into_iter().enumerate().map(|(at, command)| {
        let keys = command.keys.first().map(|keys| commands::key_label(keys));
        let label = match &keys {
            Some(keys) => format!("{}, {keys}", command.name),
            None => command.name.to_owned(),
        };
        div()
            .id(("shortcut", at))
            .role(Role::ListItem)
            .aria_label(label)
            .h(px(44.))
            .px(px(16.))
            .flex()
            .items_center()
            .gap(px(12.))
            .text_size(px(14.))
            .when(at + 1 < count, |row| row.border_b_1().border_color(page.b1))
            .child(div().flex_1().min_w_0().truncate().child(command.name))
            .children(keys.map(|keys| ui::kbd(keys, p)))
    });
    div()
        .flex()
        .flex_col()
        .gap(px(18.))
        .child(head(
            "Shortcuts",
            "The main keys. Ctrl+K runs any of these by name.",
            &page,
        ))
        .child(
            table("shortcuts-table", &page)
                .role(Role::List)
                .aria_label("Shortcuts")
                .children(rows),
        )
}

/// A row of the section list (`Settings.dc.html:38-42`).
pub(super) fn section_item(
    id: &'static str,
    (name, glyph): (&'static str, Icon),
    current: bool,
    page: &tokens::PageColors,
) -> Stateful<Div> {
    let (hov, ink) = (page.hov, if current { page.tx } else { page.tx3 });
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .role(Role::Tab)
        .aria_label(name)
        .aria_selected(current)
        .h(px(34.))
        .px(px(9.))
        .rounded(px(8.))
        .border_1()
        .border_color(transparent_black())
        .focus_visible(|item| item.border_color(tokens::FOCUS_RING))
        .flex()
        .items_center()
        .gap(px(10.))
        .cursor_pointer()
        .text_size(px(13.5))
        .text_color(ink)
        .map(|item| {
            if current {
                item.bg(page.track).font_weight(FontWeight::MEDIUM)
            } else {
                item.hover(move |item| item.bg(hov))
            }
        })
        .child(ui::icon(glyph, 15., ink))
        .child(div().flex_1().min_w_0().truncate().child(name))
}

/// The count at the end of a section's row.
pub(super) fn section_count(count: usize, page: &tokens::PageColors) -> AnyElement {
    div()
        .font_family(theme::MONO)
        .text_size(px(11.))
        .text_color(page.mu2)
        .child(count.to_string())
        .into_any_element()
}

#[cfg(test)]
mod tests;
