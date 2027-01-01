//! A new version on the screen: the card at the sidebar's foot, its button in the rail, Settings'
//! About, and the way back to the same page after the restart.
use crate::ui::Clickable as _;
use domain::{ChannelId, IssueId, ProjectId, Version};
use gpui_kit::{
    Context, Div, Entity, FontWeight, Role, SharedString, Stateful, Window, div, prelude::*,
    transparent_black,
};

use super::{
    CheckForUpdates, Workspace, call,
    confirm::{self, Question},
    history::Place,
    mine::Kind,
    people::{
        Section,
        kit::{self, Press},
    },
    sidebar::tip,
};
use crate::{
    icons::Icon,
    scale::px,
    theme::Palette,
    ui::{
        self,
        tokens::{self, FOCUS_RING, PageColors},
    },
    updates::{LOOK_EVERY, News, Updater, Updating},
};

/// The app's updater, and the server this workspace is on.
pub(super) struct Following {
    updater: Entity<Updater>,
    server: String,
    /// Someone asked for a look: what it finds is offered whatever was put off.
    asked: bool,
}

type Shows = fn(&Workspace) -> bool;
type Opens = fn(&mut Workspace, &mut Window, &mut Context<Workspace>);

/// The pages besides a project's tasks: a name, whether it shows, and how it opens.
const PAGES: [(&str, Shows, Opens); 16] = [
    (
        "home",
        |this| this.place() == Place::Home,
        |this, window, cx| {
            this.open_mine(Kind::Home, window, cx);
        },
    ),
    (
        "mine",
        |this| this.place() == Place::MyIssues,
        |this, window, cx| {
            this.open_mine(Kind::MyIssues, window, cx);
        },
    ),
    ("inbox", |this| this.inbox.is_some(), Workspace::open_inbox),
    (
        "settings",
        |this| this.people.is_some(),
        Workspace::open_people,
    ),
    (
        "work",
        |this| this.work.is_some(),
        |this, window, cx| {
            this.open_work(None, window, cx);
        },
    ),
    (
        "insights",
        |this| this.insights.is_some(),
        Workspace::open_insights,
    ),
    (
        "budget",
        |this| this.budget.is_some(),
        Workspace::open_budget,
    ),
    (
        "github",
        |this| this.github.is_some(),
        Workspace::open_github,
    ),
    (
        "subscriptions",
        |this| this.subscriptions.is_some(),
        Workspace::open_subscriptions,
    ),
    (
        "timesheet",
        |this| this.timesheet.is_some(),
        Workspace::open_timesheet,
    ),
    (
        "reports",
        |this| this.reports.is_some(),
        Workspace::open_reports,
    ),
    ("docs", |this| this.docs.is_some(), Workspace::open_docs),
    (
        "sprints",
        |this| this.sprints.is_some(),
        Workspace::open_sprints,
    ),
    (
        "milestones",
        |this| this.milestones.is_some(),
        Workspace::open_milestones,
    ),
    // Before the timeline, which stays open under it.
    (
        "triage",
        |this| this.triage.is_some(),
        Workspace::open_triage,
    ),
    (
        "timeline",
        |this| this.timeline.is_some(),
        Workspace::open_timeline,
    ),
];

impl Workspace {
    /// Follows the app's updater from now on, and goes back to the page an update left.
    pub(crate) fn follow_updates(
        &mut self,
        server: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Updating(updater)) = cx.try_global::<Updating>() else {
            return;
        };
        let updater = updater.clone();
        cx.observe_in(&updater, window, |this, _, window, cx| {
            this.offer_update_between(window, cx);
            cx.notify();
        })
        .detach();
        let left = updater.read(cx).take_page();
        self.updates = Some(Following {
            updater,
            server,
            asked: false,
        });
        if let Some(page) = left {
            self.return_to(&page, window, cx);
        }
        cx.spawn_in(window, async move |this, cx| {
            while this.update_in(cx, Self::look_when_due).is_ok() {
                cx.background_executor().timer(LOOK_EVERY).await;
            }
        })
        .detach();
    }

    fn look_when_due(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let due = |following: &Following| {
            let updater = following.updater.read(cx);
            updater.automatic() && updater.due()
        };
        if self.updates.as_ref().is_some_and(due) {
            self.look_for_update(cx);
        }
        self.offer_update_between(window, cx);
    }

    /// As [`Self::offer_update`], but never into what someone writes; the next hour asks again.
    pub(super) fn offer_update_between(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !call::sends(window, cx) {
            self.offer_update(window, cx);
        }
    }

    fn look_for_update(&mut self, cx: &mut Context<Self>) {
        if let Some(Following {
            updater, server, ..
        }) = &self.updates
        {
            let server = server.clone();
            updater.update(cx, |updater, cx| updater.look(server, cx));
        }
    }

    /// Settings' About, which says how the look goes.
    pub(super) fn check_for_updates(
        &mut self,
        _: &CheckForUpdates,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_people(window, cx);
        self.show_section(Section::About, window, cx);
        self.ask_for_update(cx);
        self.offer_update(window, cx);
    }

    fn ask_for_update(&mut self, cx: &mut Context<Self>) {
        if let Some(following) = &mut self.updates {
            following.asked = true;
        }
        self.look_for_update(cx);
    }

    /// Asks whether to update now or later, once there is something to do and nothing else is
    /// open or going on.
    fn offer_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(following) = &self.updates else {
            return;
        };
        let updater = following.updater.read(cx);
        let news = updater.news();
        let (News::Ready { version, page } | News::Out { version, page }) = news.clone() else {
            return;
        };
        let model = self.engine.model();
        let busy = self.confirming.is_some()
            || self.dialog.is_some()
            || self.issue_dialog.is_some()
            || self.form.is_some()
            || self.palette.is_some()
            || self.picker.is_some()
            || self.files.viewer.is_some()
            || model.in_call(model.me()).is_some()
            || !window.is_window_active();
        let quiet = model.is_not_disturbed() || !updater.asks_about(version);
        drop(model);
        if busy || (quiet && !following.asked) {
            return;
        }
        let running = updater.running();
        let ready = matches!(news, News::Ready { .. });
        let (state, does, verb) = if ready {
            let does = "Loomis closes, puts it in place and opens again where you are now.";
            ("ready", does, "Update now")
        } else {
            (
                "out",
                "Its page has the download for this computer.",
                "Get it",
            )
        };
        let question = Question {
            title: format!("Loomis {version} is {state}"),
            text: format!(
                "You have {running}. {does} With Later it stays in the sidebar, and Loomis asks \
                 again tomorrow."
            ),
            verb,
            icon: Icon::Download,
        };
        if let Some(following) = &mut self.updates {
            following.asked = false;
        }
        let address = page.clone();
        let now = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            if ready {
                this.restart_for_update(cx);
            } else {
                // They have the page now: the next day is soon enough to ask again.
                this.put_update_off(version, cx);
                this.see_release(&address, cx);
            }
        };
        let later = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            this.put_update_off(version, cx);
        };
        confirm::offer(question, page, now, later, window, cx);
    }

    fn put_update_off(&self, version: Version, cx: &mut Context<Self>) {
        if let Some(Following { updater, .. }) = &self.updates {
            updater.update(cx, |updater, _| updater.put_off(version));
        }
    }

    fn toggle_updates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Following { updater, .. }) = &self.updates else {
            return;
        };
        let updater = updater.read(cx);
        if let Err(error) = updater.set_automatic(!updater.automatic()) {
            return self.show_toast(format!("Loomis could not save that: {error}"), cx);
        }
        self.look_when_due(window, cx);
        cx.notify();
    }

    fn news(&self, cx: &Context<Self>) -> Option<News> {
        let following = self.updates.as_ref()?;
        Some(following.updater.read(cx).news())
    }

    /// The news the sidebar tells by itself: what one press brings.
    fn told(&self, cx: &Context<Self>) -> Option<News> {
        if self.engine.model().is_not_disturbed() {
            return None;
        }
        self.news(cx).filter(|news| {
            matches!(
                news,
                News::Out { .. } | News::Ready { .. } | News::Fetching { .. }
            )
        })
    }

    pub(super) fn see_release(&mut self, page: &str, cx: &mut Context<Self>) {
        if let Err(error) = crate::shell::open_browser(page) {
            self.show_toast(format!("Loomis could not open the page: {error}"), cx);
        }
    }

    fn restart_for_update(&mut self, cx: &mut Context<Self>) {
        let Some(News::Ready { version, .. }) = self.news(cx) else {
            return;
        };
        let page = format!("update {version}\n{}", self.page_now());
        let Some(Following { updater, .. }) = &self.updates else {
            return;
        };
        let updater = updater.clone();
        let failed = updater.update(cx, |updater, cx| updater.restart(&page, cx));
        cx.spawn(async move |this, cx| {
            if let Some(why) = failed.await {
                this.update(cx, |this, cx| this.show_toast(why, cx)).ok();
            }
        })
        .detach();
    }

    /// The page shown now, one thing in a line.
    fn page_now(&self) -> String {
        let mut lines = Vec::new();
        if let Some(project) = self.selected {
            lines.push(format!("project {project}"));
        }
        if let Some((name, ..)) = PAGES.iter().find(|(_, shows, _)| shows(self)) {
            lines.push(format!("page {name}"));
        }
        if let Some(people) = &self.people {
            lines.push(format!("section {}", people.section.look().0));
        }
        if let Some(channel) = self.channel_shown() {
            lines.push(format!("channel {channel}"));
        }
        if let Some(panel) = &self.panel {
            lines.push(format!("task {}", panel.issue));
        }
        lines.join("\n")
    }

    /// Opens what `page_now` said. What is gone, or not theirs any more, is left out.
    fn return_to(&mut self, page: &str, window: &mut Window, cx: &mut Context<Self>) {
        for (what, which) in page.lines().filter_map(|line| line.split_once(' ')) {
            match what {
                "update" => {
                    let updater = self.updates.as_ref().map(|following| &following.updater);
                    let running = updater.map(|updater| updater.read(cx).running());
                    if which.parse::<Version>().is_ok_and(|to| Some(to) > running) {
                        let text =
                            format!("Loomis could not update to {which}. Nothing was changed.");
                        self.show_toast(text, cx);
                    }
                }
                "project" => {
                    let live = |id: &ProjectId| {
                        let model = self.engine.model();
                        model.project(*id).is_some_and(|project| !project.archived)
                    };
                    if let Some(project) = which.parse().ok().filter(live) {
                        self.select_project(project, window, cx);
                    }
                }
                "page" => {
                    if let Some((.., open)) = PAGES.iter().find(|(name, ..)| *name == which) {
                        open(self, window, cx);
                    }
                }
                "section" => {
                    let section = Section::named(which);
                    if let Some(section) = section.filter(|section| self.may_open(*section)) {
                        self.show_section(section, window, cx);
                    }
                }
                "channel" => {
                    let here = |id: &ChannelId| self.engine.model().channel(*id).is_some();
                    if let Some(channel) = which.parse().ok().filter(here) {
                        self.open_channel(channel, window, cx);
                    }
                }
                "task" => {
                    let here = |id: &IssueId| self.engine.model().issue(*id).is_some();
                    if let Some(issue) = which.parse().ok().filter(here) {
                        self.open_panel(issue, window, cx);
                    }
                }
                _ => {}
            }
        }
    }
}

/// The new version, over the timer.
pub(super) fn card(
    this: &mut Workspace,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<Stateful<Div>> {
    let t = tokens::sidebar(p.mode);
    let news = this.told(cx)?;
    if let News::Fetching { version, percent } = news {
        return Some(coming(version, percent, p));
    }
    let (ready, version, page) = match news {
        News::Ready { version, page } => (true, version, page),
        News::Out { version, page } => (false, version, page),
        _ => return None,
    };
    let title: SharedString = if ready {
        format!("Loomis {version} is ready").into()
    } else {
        format!("Loomis {version} is out").into()
    };
    let button = |id: &'static str, label: &'static str| {
        div()
            .id(id)
            .debug_selector(move || id.to_owned())
            .role(Role::Button)
            .aria_label(label)
            .flex_1()
            .h(px(30.))
            .rounded(px(8.))
            .border_1()
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(12.5))
            .font_weight(FontWeight::MEDIUM)
            .clickable()
            .focus_visible(|button| button.border_color(FOCUS_RING))
            .child(label)
    };
    let main = |button: Stateful<Div>| {
        button
            .border_color(transparent_black())
            .bg(t.pri)
            .text_color(t.on_pri)
    };
    let focus = this.sidebar.keyed(&"update-page".into(), cx);
    let label = if ready { "What\u{2019}s new" } else { "Get it" };
    let see = button("update-page", label)
        .track_focus(&focus)
        .on_click(cx.listener(move |this, _, _, cx| this.see_release(&page, cx)));
    let buttons = div().flex().gap(px(6.));
    let buttons = if ready {
        let focus = this.sidebar.keyed(&"update-restart".into(), cx);
        let restart = button("update-restart", "Restart")
            .track_focus(&focus)
            .on_click(cx.listener(|this, _, _, cx| this.restart_for_update(cx)));
        let see = see.border_color(t.ctl_bd).bg(t.ctl).text_color(t.tx);
        buttons.child(see).child(main(restart))
    } else {
        buttons.child(main(see))
    };
    Some(
        super::call::card(&t)
            .id("update-card")
            .debug_selector(|| "update-card".to_owned())
            .role(Role::Group)
            .aria_label(title.clone())
            .p(px(12.))
            .gap(px(10.))
            .child(
                div()
                    .id("update-title")
                    .role(Role::Status)
                    .aria_label(title.clone())
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .child(title),
            )
            .child(buttons),
    )
}

/// A new version on its way here. There is nothing to press: it says so when it is here.
fn coming(version: Version, percent: u8, p: &Palette) -> Stateful<Div> {
    let t = tokens::sidebar(p.mode);
    let share = [(f32::from(percent) / 100., t.pri)];
    super::call::card(&t)
        .id("update-coming")
        .debug_selector(|| "update-coming".to_owned())
        .role(Role::ProgressIndicator)
        .aria_label(downloading(version, percent))
        .p(px(12.))
        .gap(px(10.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(12.5))
                .child(ui::icon(Icon::Download, 14., t.tx))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .child(format!("Downloading {version}")),
                )
                .child(div().text_color(p.text_muted).child(format!("{percent}%"))),
        )
        .child(ui::meter(&share, p))
}

fn downloading(version: Version, percent: u8) -> String {
    format!("Downloading Loomis {version}, {percent}%")
}

/// The new version in the collapsed sidebar.
pub(super) fn rail(
    this: &mut Workspace,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<Stateful<Div>> {
    let t = tokens::sidebar(p.mode);
    let (label, icon, page) = match this.told(cx)? {
        News::Ready { version, .. } => (
            format!("Restart to update to Loomis {version}"),
            Icon::Reset,
            None,
        ),
        News::Out { version, page } => {
            (format!("Loomis {version} is out"), Icon::Export, Some(page))
        }
        _ => return None,
    };
    let focus = this.sidebar.keyed(&"rail-update".into(), cx);
    let button = div()
        .id("rail-update")
        .debug_selector(|| "rail-update".to_owned())
        .role(Role::Button)
        .aria_label(label.clone())
        .track_focus(&focus)
        .flex_none()
        .size(px(40.))
        .mb(px(4.))
        .rounded(px(10.))
        .border_1()
        .border_color(t.ctl_bd)
        .bg(t.card)
        .hover(move |button| button.bg(t.ctl_hov))
        .flex()
        .items_center()
        .justify_center()
        .clickable()
        .focus_visible(|button| button.border_color(FOCUS_RING))
        .on_click(cx.listener(move |this, _, _, cx| match &page {
            Some(page) => this.see_release(page, cx),
            None => this.restart_for_update(cx),
        }))
        .child(ui::icon(icon, 16., t.tx));
    Some(tip(button, label))
}

/// Settings' About: the version, and how it is kept new.
pub(super) fn about(this: &Workspace, p: &Palette, cx: &mut Context<Workspace>) -> Div {
    let line = "The version of Loomis on this computer, and how it stays new.";
    let body = kit::paged(p, |page| kit::part("Updates", updates(this, page, p, cx)));
    kit::section("About", line, None, p).child(kit::columns([body], []))
}

fn updates(this: &Workspace, page: &PageColors, p: &Palette, cx: &mut Context<Workspace>) -> Div {
    let Some(following) = &this.updates else {
        let version = kit::setting("Version", "Made on this computer", true, page);
        return kit::card(page).child(version.child(kit::plain(client::VERSION, page)));
    };
    let updater = following.updater.read(cx);
    let (running, notes) = (updater.running(), updater.page());
    let (news, on) = (updater.news(), updater.automatic());
    let said: SharedString = match &news {
        News::Unknown => "Loomis has not looked for a newer one yet".into(),
        News::Busy => "Looking for a newer one\u{2026}".into(),
        News::Fetching { version, percent } => downloading(*version, *percent).into(),
        News::Newest => "This is the newest one".into(),
        News::Trouble(trouble) => trouble.clone(),
        News::ServerFirst { version, needs } => format!(
            "Loomis {version} waits: your server needs version {needs} first. Tell whoever looks \
             after it"
        )
        .into(),
        News::Out { version, .. } => format!("Loomis {version} is out").into(),
        News::Ready { version, .. } => {
            format!("Loomis {version} is ready. A restart puts it in place").into()
        }
    };
    // What an earlier look found stands, and yet the last one failed.
    let trouble = updater.trouble().filter(|trouble| **trouble != said);
    let said = trouble.map_or_else(
        || said.clone(),
        |trouble| format!("{said}. {trouble}").into(),
    );
    let open = |page: String| {
        move |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| this.see_release(&page, cx)
    };
    let version = kit::setting(format!("Loomis {running}"), said.clone(), true, page)
        .id("about-news")
        .role(Role::Status)
        .aria_label(said);
    let version = match news {
        News::Out { page: address, .. } => {
            version.child(main("about-get", "Get it", page, open(address), cx))
        }
        News::Ready { page: address, .. } => {
            let restart = |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| {
                this.restart_for_update(cx);
            };
            version
                .child(
                    kit::button("about-new", "What\u{2019}s new", page, open(address), cx)
                        .child("What\u{2019}s new"),
                )
                .child(main("about-restart", "Restart", page, restart, cx))
        }
        News::Fetching { percent, .. } => {
            let share = [(f32::from(percent) / 100., page.pri)];
            version.child(div().w(px(160.)).child(ui::meter(&share, p)))
        }
        _ => {
            let look = |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| {
                this.ask_for_update(cx);
            };
            version.child(kit::button("about-look", "Check now", page, look, cx).child("Check now"))
        }
    };
    let (name, line) = (
        "Update by itself",
        "At start and once a day, at GitHub. A new one is downloaded, and put in place when Loomis \
         next starts. Nothing about you is sent",
    );
    let press = |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
        this.toggle_updates(window, cx);
    };
    let auto = kit::setting(name, line, false, page);
    let auto = auto.child(kit::switch("about-auto", name, on, page, press, cx));
    let name = "What is in this version";
    let notes = kit::setting(name, "Its page at GitHub", false, page)
        .child(kit::button("about-notes", name, page, open(notes), cx).child("Open"));
    kit::card(page).child(version).child(auto).child(notes)
}

fn main(
    id: &'static str,
    label: &'static str,
    page: &PageColors,
    press: impl Press,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    kit::primary(id, label, page, press, cx).child(label)
}

#[cfg(test)]
mod tests;
