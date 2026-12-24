//! Settings' plainer sections: Rates, Integrations and Shortcuts.
use domain::{Day, MembershipStatus, Money, ProjectId, Rate, UserId, default_rate, rate_margin};
use gpui_kit::{
    AnyElement, Div, FontWeight, Role, SharedString, Stateful, div, prelude::*, relative,
};

use super::{
    super::{
        Workspace, commands,
        conversation::initials,
        planning::{date_text, today},
        project_header::avatar_slots,
    },
    connections, kit,
};
use crate::{icons::Icon, scale::px, theme, ui, ui::tokens};

/// The widths of the Rates table's columns after the person.
const MONEY: f32 = 120.;
const MARGIN: f32 = 180.;
const FROM: f32 = 130.;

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

/// One member's default rate, as text: cost, bill, margin and the day it holds from.
struct RateLine {
    user: UserId,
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
                user: member.user,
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

/// The margin as a bar and a number; a loss has no bar.
fn margin_cell(margin: Option<i32>, page: &tokens::PageColors) -> Div {
    let Some(margin) = margin else {
        return kit::column(MARGIN).text_color(page.mu).child("–");
    };
    let full = f32::from(i16::try_from(margin.clamp(0, 100)).unwrap_or(0)) / 100.;
    let ink = if margin < 0 { page.bad_fg } else { page.tx2 };
    kit::column(MARGIN)
        .gap(px(10.))
        .child(
            div()
                .w(px(84.))
                .h(px(5.))
                .rounded_full()
                .bg(page.track)
                .child(
                    div()
                        .h_full()
                        .w(relative(full))
                        .rounded_full()
                        .bg(tokens::MARK_DONE),
                ),
        )
        .child(div().text_color(ink).child(format!("{margin}%")))
}

/// Default rates, for people with finance access (`Settings.dc.html:123-147`).
pub(super) fn rates(this: &Workspace, p: &theme::Palette) -> Div {
    let line = "Only owners, admins and people with finance access see this page.";
    let note = "Margin is the billed rate minus the cost rate, divided by the billed rate. A \
                project can set its own rates.";
    kit::section("Rates", line, None, p)
        .child(kit::zone("settings-rates", p, |p, page| {
            rates_table(this, p, page)
        }))
        .child(kit::zone("settings-rates-note", p, |_, page| {
            div().text_size(px(12.5)).text_color(page.mu).child(note)
        }))
}

fn rates_table(this: &Workspace, p: &theme::Palette, page: &tokens::PageColors) -> Div {
    let slots = avatar_slots(&this.engine.model());
    let rows = rate_lines(this).into_iter().enumerate().map(|(at, line)| {
        let margin = line
            .margin
            .map_or_else(|| "–".to_owned(), |margin| format!("{margin}%"));
        let label = format!(
            "{}, cost {}, bill {}, margin {margin}, from {}",
            line.name, line.cost, line.bill, line.from
        );
        let hov = page.row_hov;
        let slot = slots.get(&line.user).copied();
        div()
            .id(("rate-row", at))
            .role(Role::ListItem)
            .aria_label(label)
            .h(px(54.))
            .px(px(16.))
            .border_t_1()
            .border_color(page.b1)
            .flex()
            .items_center()
            .text_size(px(13.5))
            .hover(move |row| row.bg(hov))
            .child(
                kit::wide()
                    .gap(px(11.))
                    .pr(px(12.))
                    .child(initials(&line.name, slot, 30., 11., p))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .child(line.name),
                    ),
            )
            .child(kit::column(MONEY).child(line.cost))
            .child(kit::column(MONEY).child(line.bill))
            .child(margin_cell(line.margin, page))
            .child(kit::column(FROM).text_color(page.tx3).child(line.from))
            .into_any_element()
    });
    let rows: Vec<AnyElement> = rows.collect();
    let head = kit::table_head(page)
        .child(kit::wide().child("Person"))
        .child(kit::column(MONEY).child("Cost an hour"))
        .child(kit::column(MONEY).child("Billed an hour"))
        .child(kit::column(MARGIN).child("Margin"))
        .child(kit::column(FROM).child("Applies from"));
    kit::table("rates", "Rates", 720., head, rows, page)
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

pub(super) fn integrations(
    this: &Workspace,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let line = "Connect the tools your team already uses.";
    kit::section("Integrations", line, None, p)
        .child(kit::zone("settings-github", p, |_, page| {
            github(this, page, cx)
        }))
        .children(connections::cards(this, p, cx))
}

/// GitHub: its repositories, each opening its project's GitHub page, and what it does to tasks
/// (`Settings.dc.html:149-184`).
fn github(this: &Workspace, page: &tokens::PageColors, cx: &mut Context<Workspace>) -> Div {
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
    let connected = !names.is_empty();
    let text = if connected {
        connected_to(&names)
    } else {
        "Not connected. Connect a repository on a project's GitHub page.".to_owned()
    };
    let tiles = repos
        .into_iter()
        .enumerate()
        .map(|(at, repo)| repo_tile(at, repo, page, cx));
    let tiles: Vec<Stateful<Div>> = tiles.collect();
    let logo = div()
        .size(px(38.))
        .flex_none()
        .rounded(px(10.))
        .border_1()
        .border_color(page.b1)
        .flex()
        .items_center()
        .justify_center()
        .child(ui::icon(Icon::GithubCard, 20., page.tx));
    let words = div()
        .flex_1()
        .min_w(px(200.))
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(
            div()
                .text_size(px(14.))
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
        );
    let head = div()
        .p(px(16.))
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(12.))
        .child(logo)
        .child(words)
        .when(connected, |head| head.child(connected_pill(page)));
    let tiles = connected.then(|| {
        div()
            .px(px(16.))
            .pb(px(16.))
            .flex()
            .flex_wrap()
            .gap(px(8.))
            .children(tiles)
    });
    kit::card(page)
        .child(head)
        .children(tiles)
        .children(automations(page))
}

/// What GitHub does to tasks. Loomis has these always on, so there is nothing to switch.
fn automations(page: &tokens::PageColors) -> impl Iterator<Item = Stateful<Div>> {
    AUTOMATIONS.iter().enumerate().map(|(at, (when, then))| {
        div()
            .id(("automation", at))
            .role(Role::Label)
            .aria_label(format!("{when}: {then}, always on"))
            .min_h(px(48.))
            .px(px(16.))
            .py(px(8.))
            .border_t_1()
            .border_color(page.b1)
            .flex()
            .items_center()
            .gap(px(12.))
            .text_size(px(13.5))
            .child(div().flex_1().min_w_0().child(*when))
            .child(
                div()
                    .flex_none()
                    .font_weight(FontWeight::MEDIUM)
                    .child(*then),
            )
            .child(
                div()
                    .w(px(70.))
                    .flex_none()
                    .text_size(px(12.))
                    .text_color(page.mu)
                    .text_right()
                    .child("Always on"),
            )
    })
}

/// One command, the page its keys need, and the keys.
fn shortcut(
    at: usize,
    command: &commands::Command,
    page: &tokens::PageColors,
    p: &theme::Palette,
) -> Stateful<Div> {
    let keys = command.keys.first().map(|keys| commands::key_label(keys));
    let label = match &keys {
        Some(keys) => format!("{}, {keys}", command.name),
        None => command.name.to_owned(),
    };
    let place = div().flex_none().text_size(px(12.5)).text_color(page.mu);
    div()
        .id(command.name)
        .role(Role::ListItem)
        .aria_label(label)
        .h(px(44.))
        .px(px(16.))
        .flex()
        .items_center()
        .gap(px(12.))
        .text_size(px(13.5))
        .when(at > 0, |row| row.border_t_1().border_color(page.b1))
        .child(div().flex_1().min_w_0().truncate().child(command.name))
        .children(command.page().map(|name| place.child(name)))
        .children(keys.map(|keys| ui::kbd(keys, p)))
}

/// Every command Ctrl+K lists, with the keys that run it.
pub(super) fn shortcuts(p: &theme::Palette) -> Div {
    let parts = commands::by_heading().into_iter().map(|(heading, listed)| {
        kit::zone(heading, p, |p, page| {
            let rows = listed.into_iter().enumerate();
            let rows = rows.map(|(at, command)| shortcut(at, command, page, p));
            let list = div()
                .id(SharedString::from(format!("shortcuts-{heading}")))
                .role(Role::List)
                .aria_label(heading)
                .children(rows);
            kit::part(heading, kit::card(page).child(list))
        })
    });
    let line = "The main keys. Ctrl+K runs any of these by name.";
    kit::section("Shortcuts", line, None, p).children(parts)
}
