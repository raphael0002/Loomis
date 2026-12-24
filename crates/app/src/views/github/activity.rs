//! The GitHub page's lists (`GitHub.dc.html:102-117`): the pull requests still open, the branches
//! that stand, and all that happened, for every link that names one of the project's tasks.
use client::now_ms;

use domain::{Day, GitLinkId, HookHealth, IssueId, ProjectId, RepoId};
use gpui_kit::{
    AnyElement, App, ClickEvent, ClipboardItem, Div, FontWeight, Role, SharedString, Stateful,
    Window, div, prelude::*, relative, transparent_black,
};
use protocol::{GitKind, GitState, RepoRow};

use super::{
    super::{
        Workspace,
        planning::{date_text, today},
        sprints::{
            kit,
            lines::{Line, Rows, lines},
            menu::{self, Look, Row},
            mono,
            picks::glyph,
        },
    },
    Screen,
    charts::Seen,
};
use crate::theme::wave::zone;
use crate::{
    components::charts::trend::trend,
    components::segmented::{self, Size},
    icons::Icon,
    scale::px,
    shell,
    theme::{self, Palette},
    ui::{self, tokens},
};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Tab {
    #[default]
    Pulls,
    Branches,
    Activity,
    Settings,
}

impl Tab {
    pub(super) const ALL: [Self; 4] = [Self::Pulls, Self::Branches, Self::Activity, Self::Settings];

    const fn look(self) -> (&'static str, &'static str) {
        match self {
            Self::Pulls => ("git-tab-pulls", "Pull requests"),
            Self::Branches => ("git-tab-branches", "Branches"),
            Self::Activity => ("git-tab-activity", "Activity"),
            Self::Settings => ("git-tab-settings", "Settings"),
        }
    }
}

/// The groups of the pull request list, in order.
const GROUPS: [&str; 2] = ["Open", "Drafts"];

/// One link as a row shows it.
#[derive(Clone)]
pub(super) struct Link {
    pub(super) id: GitLinkId,
    pub(super) kind: GitKind,
    pub(super) repo: RepoId,
    /// The pull request's number, the branch or the commit's hash.
    pub(super) external: String,
    title: String,
    pub(super) state: GitState,
    url: String,
    issue: IssueId,
    issue_key: String,
    pub(super) updated_ms: i64,
}

impl Link {
    fn open_pull(&self) -> bool {
        self.kind == GitKind::Pull
            && matches!(
                self.state,
                GitState::Open | GitState::Draft | GitState::Unknown
            )
    }

    fn standing_branch(&self) -> bool {
        self.kind == GitKind::Branch && !matches!(self.state, GitState::Closed | GitState::Merged)
    }

    /// "#7", "a1b2c3d", or nothing for a branch, whose title says it all.
    fn short(&self) -> String {
        match self.kind {
            GitKind::Pull => format!("#{}", self.external),
            GitKind::Commit | GitKind::Unknown => self.external.chars().take(7).collect(),
            GitKind::Branch => String::new(),
        }
    }

    /// What became of it, for Activity.
    const fn event(&self) -> &'static str {
        match (self.kind, self.state) {
            (GitKind::Commit | GitKind::Unknown, _) => "pushed",
            (_, GitState::Merged) => "merged",
            (GitKind::Branch, GitState::Closed) => "deleted",
            (GitKind::Branch, _) => "created",
            (_, GitState::Closed) => "closed",
            (_, GitState::Draft) => "opened as a draft",
            (_, GitState::Open | GitState::Unknown) => "opened",
        }
    }
}

/// "Just now", "20 min ago", "5 h ago", "Yesterday", else the date.
fn ago(ms: i64, now_ms: i64) -> String {
    let minutes = (now_ms - ms).max(0) / 60_000;
    match minutes {
        0 => "Just now".to_owned(),
        1..60 => format!("{minutes} min ago"),
        60..1440 => format!("{} h ago", minutes / 60),
        1440..2880 => "Yesterday".to_owned(),
        _ => date_text(Day::from_ms(ms), today()),
    }
}

/// `ago` inside a sentence.
fn since(ms: i64, now_ms: i64) -> String {
    match ago(ms, now_ms).as_str() {
        "Just now" => "just now".to_owned(),
        "Yesterday" => "yesterday".to_owned(),
        other => other.to_owned(),
    }
}

/// What a connected repo's webhook last did, a line each and whether it is wrong now: its last
/// delivery, then its last error. A repo that has links but no times was heard from before Loomis
/// kept them, so it says nothing.
pub(super) fn health(repo: &RepoRow, links: usize) -> Vec<(String, bool)> {
    let now = now_ms();
    let failing = HookHealth {
        delivered_ms: repo.last_delivery_ms,
        failed_ms: repo.last_error_ms,
    }
    .failing();
    let delivered = repo
        .last_delivery_ms
        .map(|ms| (format!("Last delivery {}", since(ms, now)), false));
    let failed = repo
        .last_error
        .as_ref()
        .zip(repo.last_error_ms)
        .map(|(error, ms)| {
            let line = format!("Last error: {error}, {}", since(ms, now));
            (line, failing)
        });
    let silent = delivered.is_none() && failed.is_none() && links == 0;
    delivered
        .into_iter()
        .chain(failed)
        .chain(silent.then(|| ("Nothing received yet".to_owned(), false)))
        .collect()
}

/// The project's links, newest first.
fn links(this: &Workspace, project: ProjectId) -> Vec<Link> {
    let model = this.engine.model();
    let key = model
        .project(project)
        .map_or_else(String::new, |row| row.key.clone());
    model
        .git_activity(project)
        .into_iter()
        .map(|link| Link {
            id: link.id,
            kind: link.kind,
            repo: link.repo,
            external: link.external.clone(),
            title: link.title.clone(),
            state: link.state,
            url: link.url.clone(),
            issue: link.issue,
            issue_key: model
                .issue(link.issue)
                .map_or_else(String::new, |issue| format!("{key}-{}", issue.number)),
            updated_ms: link.updated_ms,
        })
        .collect()
}

/// The open pull requests the search and the repository let through, then the drafts.
fn pulls(all: &[Link], screen: &Screen) -> [Vec<Link>; 2] {
    [false, true].map(|draft| {
        all.iter()
            .filter(|link| link.open_pull() && (link.state == GitState::Draft) == draft)
            .filter(|link| screen.repo.is_none_or(|repo| repo == link.repo))
            .filter(|link| {
                screen.query.is_empty()
                    || format!("{} #{} {}", link.title, link.external, link.issue_key)
                        .to_lowercase()
                        .contains(&screen.query)
            })
            .cloned()
            .collect()
    })
}

/// The rows of the open tab in the order drawn, for J and K.
pub(super) fn order(this: &Workspace, project: ProjectId) -> Vec<GitLinkId> {
    let Some(screen) = &this.github else {
        return Vec::new();
    };
    let all = links(this, project);
    match screen.tab {
        Tab::Pulls => pulls(&all, screen)
            .into_iter()
            .zip(screen.folded)
            .filter(|(_, folded)| !folded)
            .flat_map(|(group, _)| group)
            .map(|link| link.id)
            .collect(),
        Tab::Branches => all
            .iter()
            .filter(|link| link.standing_branch())
            .map(|link| link.id)
            .collect(),
        Tab::Activity => all.iter().map(|link| link.id).collect(),
        Tab::Settings => Vec::new(),
    }
}

/// The strip, the tabs with their tools, and the open tab's list; `None` for Settings.
pub(super) struct Lists {
    pub(super) strip: Stateful<Div>,
    pub(super) toolbar: Div,
    pub(super) list: Option<Stateful<Div>>,
    /// What the charts under the pull requests draw.
    pub(super) seen: Seen,
}

pub(super) fn render(
    this: &mut Workspace,
    project: ProjectId,
    may: bool,
    window: &Window,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<Lists> {
    let all = links(this, project);
    let seen = Seen::of(&all);
    let strip = zone("git-summary", p, |p| strip(&all, &seen, p));
    let counts = [
        all.iter().filter(|link| link.open_pull()).count(),
        all.iter().filter(|link| link.standing_branch()).count(),
    ];
    let toolbar = zone("git-toolbar", p, |p| {
        toolbar(this, project, counts, window, p, cx)
    });
    let screen = this.github.as_ref()?;
    let list = match screen.tab {
        Tab::Pulls => {
            let connected = !this.engine.model().repos(project).is_empty();
            let groups = pulls(&all, screen);
            Some(zone("git-pulls", p, |p| {
                pull_list(this, groups, (connected, may), p, cx)
            }))
        }
        Tab::Branches => {
            let rows = all.into_iter().filter(Link::standing_branch).collect();
            Some(zone("git-branches", p, |p| {
                branch_table(rows, &tokens::page(p.mode), cx)
            }))
        }
        Tab::Activity => Some(zone("git-activity", p, |p| {
            activity_list(all, &tokens::page(p.mode), cx)
        })),
        Tab::Settings => None,
    };
    Some(Lists {
        strip,
        toolbar,
        list,
        seen,
    })
}

/// Open pull requests, and those merged in the last seven days against the seven before
/// (`GitHub.dc.html:323`).
fn strip(all: &[Link], seen: &Seen, p: &Palette) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let open = all.iter().filter(|link| link.open_pull()).count();
    let drafts = all
        .iter()
        .filter(|link| link.open_pull() && link.state == GitState::Draft)
        .count();
    let weeks = seen.merged_weekly();
    let (before, now) = match weeks[..] {
        [.., before, now] => (before, now),
        _ => (0, 0),
    };
    let (meta, meta_ink) = match now.cmp(&before) {
        std::cmp::Ordering::Greater => (format!("+{} on last week", now - before), page.ok_fg),
        std::cmp::Ordering::Less => (format!("\u{2212}{} on last week", before - now), page.mu),
        std::cmp::Ordering::Equal => ("Same as last week".to_owned(), page.mu),
    };
    let open_share = i64::try_from(open).unwrap_or(i64::MAX);
    let drafts = if drafts == 1 {
        "1 draft".to_owned()
    } else {
        format!("{drafts} drafts")
    };
    let pulls = if open == 1 {
        "1 pull request".to_owned()
    } else {
        format!("{open} pull requests")
    };
    // The bar fills at the design's 6 open.
    let track = ui::meter_marked(&[(ui::share(open_share, 6), page.b4)], &[], p);
    let weekly: Vec<i64> = weeks.iter().map(|n| i64::from(*n)).collect();
    let trend = trend(
        "git-merged-trend".to_owned(),
        &weekly,
        34.,
        tokens::MARK_DONE,
    );
    ui::strip("git-summary", p)
        .role(Role::Group)
        .aria_label("Code review at a glance")
        .child(ui::stat("Open", pulls, (drafts, page.mu), track, p))
        .child(ui::stat_trend(
            "Merged this week",
            now.to_string(),
            (meta, meta_ink),
            trend,
            p,
        ))
}

/// The tabs, and on Pull requests the search and the repository.
fn toolbar(
    this: &mut Workspace,
    project: ProjectId,
    counts: [usize; 2],
    window: &Window,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let Some(screen) = &this.github else {
        return div();
    };
    let tab = screen.tab;
    let tabs: Vec<_> = Tab::ALL
        .into_iter()
        .zip(&screen.tabs)
        .map(|(each, handle)| {
            let (id, name) = each.look();
            let count = match each {
                Tab::Pulls => Some(counts[0]),
                Tab::Branches => Some(counts[1]),
                Tab::Activity | Tab::Settings => None,
            };
            segmented::tab(
                id.into(),
                count.map_or_else(|| name.to_owned(), |n| format!("{name}, {n}")),
                each == tab,
                handle,
                Size::Large,
                p.mode,
            )
            .px(px(13.))
            .gap(px(7.))
            .on_click(cx.listener(move |this, _, _, cx| this.show_git_tab(each, cx)))
            .child(name)
            .children(count.map(|n| {
                div()
                    .font_features(theme::tabular())
                    .text_size(px(12.))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(page.mu)
                    .child(n.to_string())
            }))
        })
        .collect();
    let bar = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(10.))
        .child(
            segmented::track("git-tabs", "GitHub", Size::Large, p.mode)
                .max_w_full()
                .flex_wrap()
                .children(tabs),
        )
        .child(div().flex_1());
    if tab != Tab::Pulls {
        return bar;
    }
    let search = kit::search_field(
        ("git-search", "Search pull requests"),
        (&screen.search, 220.),
        window,
        &page,
        cx,
    );
    let repos = repo_button(this, project, p, cx);
    bar.child(search).child(repos)
}

/// "All repositories", or the one chosen without its owner, and its menu.
fn repo_button(
    this: &mut Workspace,
    project: ProjectId,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let repos: Vec<(RepoId, String)> = this
        .engine
        .model()
        .repos(project)
        .iter()
        .map(|repo| {
            let name = repo.full_name.rsplit('/').next();
            (repo.id, name.unwrap_or(&repo.full_name).to_owned())
        })
        .collect();
    let Some(screen) = &mut this.github else {
        return div();
    };
    let (chosen, focus) = (screen.repo, screen.filter.clone());
    let name = repos
        .iter()
        .find(|(id, _)| Some(*id) == chosen)
        .map_or_else(|| "All repositories".to_owned(), |(_, name)| name.clone());
    let look = Look {
        title: "Repository".into(),
        width: 210.,
        right: true,
        under: 36.,
    };
    let menu = menu::under(
        this,
        "git-repo",
        &look,
        |_| {
            let all = (None, "All repositories".to_owned());
            let each = repos.into_iter().map(|(id, name)| (Some(id), name));
            std::iter::once(all)
                .chain(each)
                .map(|(repo, name)| {
                    Row::new(name, move |this, _, cx| {
                        if let Some(screen) = &mut this.github {
                            screen.repo = repo;
                            cx.notify();
                        }
                    })
                    .on(repo == chosen)
                })
                .collect()
        },
        p,
        cx,
    );
    div()
        .relative()
        .child(
            ui::outlined("git-repo", "Repository", &focus, p)
                .px(px(12.))
                .rounded(px(10.))
                .border_color(page.b2)
                .gap(px(7.))
                .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
                    this.press_menu(&"git-repo".into(), event, window, cx);
                }))
                .child(ui::icon(Icon::Lines, 15., page.tx))
                .child(ui::words(name))
                .child(ui::icon(Icon::ChevronDown, 12., page.tx)),
        )
        .children(menu)
}

fn browse(url: &str, cx: &App) {
    if shell::browsable(url) {
        cx.open_url(url);
    }
}

/// The task a link names, opening it.
fn issue_key(
    link: &Link,
    size: f32,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let issue = link.issue;
    let selector = format!("git-issue-{}", link.external);
    mono(link.issue_key.clone(), size)
        .id(SharedString::from(selector.clone()))
        .debug_selector(move || selector.clone())
        .role(Role::Link)
        .aria_label(format!("Open {}", link.issue_key))
        .flex_none()
        .text_color(page.tx3)
        .cursor_pointer()
        .hover(Styled::underline)
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            this.open_panel(issue, window, cx);
        }))
}

/// The rows of one list, drawn while in view.
fn rows(
    items: Vec<Link>,
    height: f32,
    draw: fn(&Link, &Line, i64, &mut Context<Workspace>) -> AnyElement,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let now = now_ms();
    lines(
        Rows {
            items,
            height,
            id: |link: &Link| link.id,
            walk: |this| this.github.as_mut().map(|screen| &mut screen.walk),
        },
        move |_, link, line, cx| draw(link, line, now, cx),
        cx,
    )
}

/// Open pull requests over the drafts, each group folding under its head.
fn pull_list(
    this: &Workspace,
    groups: [Vec<Link>; 2],
    (connected, may): (bool, bool),
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let screen = this.github.as_ref();
    let folded = screen.map_or([false; 2], |screen| screen.folded);
    let narrowed = screen.is_some_and(|s| s.repo.is_some() || !s.query.is_empty());
    let none = groups.iter().all(Vec::is_empty);
    let list = kit::card(&page)
        .id("git-pulls")
        .role(Role::List)
        .aria_label("Pull requests")
        .overflow_hidden();
    if none && connected {
        let text = if narrowed {
            "Nothing matches this search."
        } else {
            "No open pull request names a task."
        };
        return list.child(kit::nothing("No pull requests", text, &page));
    }
    if none {
        return list.child(no_repo(screen.filter(|_| may), p));
    }
    let mut list = list;
    let mut first = true;
    for (at, group) in groups.into_iter().enumerate() {
        if group.is_empty() {
            continue;
        }
        list = list.child(group_head(at, group.len(), (folded[at], first), &page, cx));
        first = false;
        if !folded[at] {
            list = list.child(rows(group, 62., pull_row, cx));
        }
    }
    list.children(ui::corners(14., page.b1, page.bg))
}

/// Nothing is connected: what connecting does, and the button for those who may.
fn no_repo(screen: Option<&Screen>, p: &Palette) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let text = if screen.is_some() {
        "Connect one and Loomis links its branches, commits and pull requests to tasks."
    } else {
        "Project leads and admins connect repos."
    };
    kit::nothing("No repo connected yet", text, &page).children(screen.map(|screen| {
        div().pt(px(10.)).child(super::connect_button(
            "Connect repository",
            36.,
            &screen.connect,
            p,
        ))
    }))
}

/// A group's 40 px head: it folds the group.
fn group_head(
    at: usize,
    count: usize,
    (folded, first): (bool, bool),
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let name = GROUPS[at];
    let edge = if first {
        transparent_black()
    } else {
        page.line.into()
    };
    div()
        .id(("git-group", at))
        .debug_selector(move || format!("git-group-{at}"))
        .role(Role::Button)
        .aria_label(format!("{name}, {count}"))
        .aria_expanded(!folded)
        .tab_index(0)
        .h(px(40.))
        .px(px(12.))
        .flex()
        .items_center()
        .gap(px(8.))
        .bg(page.thead)
        // The focus ring takes the frame's corners too.
        .when(first, |head| head.rounded_t(px(13.)))
        .border_t_1()
        .border_color(edge)
        .focus_visible(|head| head.border_color(tokens::FOCUS_RING))
        .cursor_pointer()
        .on_click(cx.listener(move |this, _, _, cx| {
            if let Some(screen) = &mut this.github {
                screen.folded[at] = !folded;
                cx.notify();
            }
        }))
        .child(ui::icon(
            if folded { Icon::Chevron } else { Icon::Fold },
            13.,
            page.mu,
        ))
        .text_size(px(13.))
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(page.tx)
                .child(name),
        )
        .child(
            div()
                .font_features(theme::tabular())
                .text_color(page.mu)
                .child(count.to_string()),
        )
}

/// A row whose Enter does `act`; the pointer has the row's own controls.
fn by_key(row: Stateful<Div>, act: impl Fn(&mut App) + 'static) -> Stateful<Div> {
    row.cursor_default().on_click(move |event, _, cx| {
        if !matches!(event, ClickEvent::Mouse(_)) {
            act(cx);
        }
    })
}

/// A pull request: its tile, title and number, task and age, and Open. Enter opens it on GitHub.
fn pull_row(link: &Link, place: &Line, now: i64, cx: &mut Context<Workspace>) -> AnyElement {
    let page = tokens::page(place.p.mode);
    let (state, fill, tint) = if link.state == GitState::Draft {
        ("draft", page.seg, page.mu)
    } else {
        ("open", page.ok_bg, page.ok_fg)
    };
    let short = link.short();
    let label = format!("{}, {short}, {state}, {}", link.title, link.issue_key);
    let title = div()
        .min_w_0()
        .flex()
        .items_baseline()
        .gap(px(7.))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(13.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(page.tx)
                .child(link.title.clone()),
        )
        .child(
            div()
                .flex_none()
                .font_features(theme::tabular())
                .text_size(px(12.5))
                .text_color(page.mu)
                .child(short.clone()),
        );
    let under = div()
        .flex()
        .items_center()
        .gap(px(4.))
        .text_size(px(12.5))
        .text_color(page.mu)
        .child(issue_key(link, 12., &page, cx))
        .child(format!("\u{b7} {}", ago(link.updated_ms, now)));
    let row = kit::row(
        format!("git-pull-{}", link.id).into(),
        (Role::ListItem, label),
        place,
        (12., false),
    );
    let (url, button_url) = (link.url.clone(), link.url.clone());
    let selector = format!("git-row-{}", link.external);
    by_key(row, move |cx| browse(&url, cx))
        .h(px(62.))
        .gap(px(12.))
        .child(
            div()
                .size(px(30.))
                .flex_none()
                .rounded(px(9.))
                .bg(fill)
                .flex()
                .items_center()
                .justify_center()
                .child(ui::icon(Icon::PullOpen, 15., tint)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(title)
                .child(under),
        )
        .child(
            ui::Button::new("git-open")
                .debug_selector(move || selector.clone())
                .outline()
                .accessibility_label(format!("Open {short} on GitHub"))
                .tab_stop(false)
                .flex_none()
                .w(px(78.))
                .h(px(30.))
                .px_0()
                .rounded(px(9.))
                .border_color(page.b2)
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(page.tx)
                .child(ui::words("Open"))
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    browse(&button_url, cx);
                }),
        )
        .into_any_element()
}

/// Branch, Task and Updated: 38, 14 and 22 of the design's hundred, whose fourth column has no
/// data.
fn columns(row: Stateful<Div>, [branch, task, updated]: [Div; 3]) -> Stateful<Div> {
    let cell = |cell: Div, share: f32| cell.w(relative(share / 74.)).flex_none().px(px(10.));
    row.child(cell(branch, 38.).pl(px(16.)))
        .child(cell(task, 14.))
        .child(cell(updated, 22.).pr(px(16.)).text_right())
}

/// The branches as a table: name, the task it names, and when it last changed.
fn branch_table(
    branches: Vec<Link>,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let none = branches.is_empty();
    let head = div()
        .id("git-branch-head")
        .h(px(38.))
        .flex()
        .items_center()
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(page.mu);
    let names = ["Branch", "Task", "Updated"].map(|name| div().child(name));
    kit::card(page)
        .id("git-branches")
        .role(Role::List)
        .aria_label("Branches")
        .overflow_hidden()
        .child(columns(head, names))
        .child(rows(branches, 46., branch_row, cx))
        .when(none, |list| {
            list.child(
                kit::nothing("No branches", "No branch names a task yet.", page)
                    .border_t_1()
                    .border_color(page.line),
            )
        })
        .children(ui::corners(14., page.b1, page.bg))
}

/// A branch; Enter or its button copies the name.
fn branch_row(link: &Link, place: &Line, now: i64, cx: &mut Context<Workspace>) -> AnyElement {
    let page = tokens::page(place.p.mode);
    let workspace = cx.entity();
    let copy = {
        let name = link.title.clone();
        move |cx: &mut App| {
            cx.write_to_clipboard(ClipboardItem::new_string(name.clone()));
            workspace.update(cx, |this, cx| this.show_toast(format!("Copied {name}"), cx));
        }
    };
    let row = kit::row(
        format!("git-branch-{}", link.id).into(),
        (
            Role::ListItem,
            format!("{}, {}", link.title, link.issue_key),
        ),
        place,
        (0., false),
    );
    let button = glyph(
        format!("git-copy-{}", link.external).into(),
        "Copy branch name".to_owned(),
        Icon::Copy,
        &page,
    )
    .size(px(26.))
    .tab_stop(false)
    .on_click({
        let copy = copy.clone();
        move |_, _, cx| {
            cx.stop_propagation();
            copy(cx);
        }
    });
    let name = div()
        .flex()
        .items_center()
        .gap(px(9.))
        .child(ui::icon(Icon::Github, 14., page.mu))
        .child(
            mono(link.title.clone(), 12.5)
                .min_w_0()
                .truncate()
                .text_color(page.tx),
        )
        .child(kit::on_hover(
            div().flex_none().child(button),
            place.focused,
        ));
    let updated = div()
        .text_size(px(13.))
        .text_color(page.tx3)
        .child(ago(link.updated_ms, now));
    let task = div().flex().child(issue_key(link, 12., &page, cx));
    columns(by_key(row, copy).h(px(46.)).gap_0(), [name, task, updated]).into_any_element()
}

/// Everything GitHub sent, newest first.
fn activity_list(
    all: Vec<Link>,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let list = kit::card(page)
        .id("git-activity")
        .role(Role::List)
        .aria_label("Activity")
        .overflow_hidden();
    if all.is_empty() {
        return list.child(kit::nothing(
            "Nothing yet",
            "Branches, commits and pull requests that name a task show here.",
            page,
        ));
    }
    list.child(div().py(px(6.)).child(rows(all, 52., activity_row, cx)))
}

/// "#7 Fix the login form opened WEB-1 … 2 h ago"; its title opens it on GitHub.
fn activity_row(link: &Link, place: &Line, now: i64, cx: &mut Context<Workspace>) -> AnyElement {
    let page = tokens::page(place.p.mode);
    let icon = match link.kind {
        GitKind::Pull => Icon::PullOpen,
        GitKind::Branch => Icon::Github,
        GitKind::Commit | GitKind::Unknown => Icon::Commit,
    };
    let name = format!("{} {}", link.short(), link.title).trim().to_owned();
    let row = kit::row(
        format!("git-activity-{}", link.id).into(),
        (
            Role::ListItem,
            format!("{name}, {}, {}", link.event(), link.issue_key),
        ),
        place,
        (16., false),
    );
    let (url, title_url) = (link.url.clone(), link.url.clone());
    let selector = format!("git-event-{}", link.external);
    let title = div()
        .id("git-event")
        .debug_selector(move || selector.clone())
        .role(Role::Link)
        .aria_label(format!("Open {name} on GitHub"))
        .min_w_0()
        .truncate()
        .font_weight(FontWeight::MEDIUM)
        .text_color(page.tx)
        .cursor_pointer()
        .hover(Styled::underline)
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            browse(&title_url, cx);
        })
        .child(name);
    by_key(row, move |cx| browse(&url, cx))
        .h(px(52.))
        .gap(px(12.))
        .child(
            div()
                .size(px(28.))
                .flex_none()
                .rounded_full()
                .bg(page.seg)
                .flex()
                .items_center()
                .justify_center()
                .child(ui::icon(icon, 14., page.tx3)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(5.))
                .text_size(px(13.5))
                .text_color(page.tx2)
                .child(title)
                .child(div().flex_none().child(link.event()))
                .child(issue_key(link, 12.5, &page, cx)),
        )
        .child(
            div()
                .flex_none()
                .text_size(px(12.5))
                .text_color(page.mu)
                .child(ago(link.updated_ms, now)),
        )
        .into_any_element()
}
