//! Settings' plainer sections: Integrations and Shortcuts.
use crate::keys::hint;
use crate::ui::Clickable as _;
use domain::ProjectId;
use gpui_kit::{Div, FontWeight, Role, SharedString, Stateful, div, prelude::*};

use super::{
    super::{Workspace, commands},
    connections, kit,
};
use crate::{icons::Icon, scale::px, theme, ui, ui::tokens};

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
        .clickable()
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
    let github = kit::paged(p, |page| kit::part("Code", github(this, page, cx)));
    let cards = connections::cards(this, p, cx);
    kit::section("Integrations", line, None, p).child(kit::columns([github], cards))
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
    let keys = command.keys.first().map(|keys| crate::keys::label(keys));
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
pub(super) fn shortcuts(may_create_project: bool, p: &theme::Palette) -> Div {
    let mut headings = commands::by_heading();
    for (_, listed) in &mut headings {
        listed.retain(|command| may_create_project || !command.creates_project());
    }
    let all: usize = headings.iter().map(|(_, listed)| listed.len()).sum();
    let (mut left, mut right, mut before) = (Vec::new(), Vec::new(), 0);
    for (heading, listed) in headings {
        // In reading order: the first half of the keys down the left, the others down the right.
        let side = if before + listed.len() / 2 < all / 2 {
            &mut left
        } else {
            &mut right
        };
        before += listed.len();
        side.push(kit::paged(p, |page| {
            let rows = listed.into_iter().enumerate();
            let rows = rows.map(|(at, command)| shortcut(at, command, page, p));
            let list = div()
                .id(SharedString::from(format!("shortcuts-{heading}")))
                .role(Role::List)
                .aria_label(heading)
                .children(rows);
            kit::part(heading, kit::card(page).child(list))
        }));
    }
    let line = hint("The main keys. Ctrl+K runs any of these by name.");
    kit::section("Shortcuts", line, None, p).child(kit::columns(left, right))
}
