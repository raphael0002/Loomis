//! Back and forward through the places the window has shown, like a browser: the title bar's
//! arrows, Alt+← and Alt+→, and the mouse's side buttons.
use domain::{ProjectId, UserId};
use gpui_kit::{Div, MouseButton, NavigationDirection, Stateful, Window, prelude::*};

use super::{GoBack, GoForward, ToggleTheme, Workspace, ZoomIn, ZoomOut, ZoomReset, mine::Kind};
use crate::theme;

/// Back and Forward from the keys and the mouse's side buttons, and the theme switch.
pub(super) fn actions(root: Stateful<Div>, cx: &mut Context<Workspace>) -> Stateful<Div> {
    root.on_action(cx.listener(|this, _: &GoBack, window, cx| this.go_back(window, cx)))
        .on_action(cx.listener(|this, _: &GoForward, window, cx| this.go_forward(window, cx)))
        .on_action(|_: &ToggleTheme, window, cx| theme::wave::toggle(window, cx))
        .on_action(cx.listener(|this, _: &ZoomIn, window, cx| this.zoom(Some(1), window, cx)))
        .on_action(cx.listener(|this, _: &ZoomOut, window, cx| this.zoom(Some(-1), window, cx)))
        .on_action(cx.listener(|this, _: &ZoomReset, window, cx| this.zoom(None, window, cx)))
        .on_mouse_down(
            MouseButton::Navigate(NavigationDirection::Back),
            cx.listener(|this, _, window, cx| this.go_back(window, cx)),
        )
        .on_mouse_down(
            MouseButton::Navigate(NavigationDirection::Forward),
            cx.listener(|this, _, window, cx| this.go_forward(window, cx)),
        )
}

/// Places kept behind the current one; older ones drop off.
const DEPTH: usize = 50;

/// Where the window is: a project's issues or one of the screens shown instead of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    Issues(Option<ProjectId>),
    Home,
    MyIssues,
    Inbox,
    Chat,
    People,
    /// Everyone's work, or one person's.
    Work(Option<UserId>),
    /// One project's, or everything's.
    Insights(Option<ProjectId>),
    Budget(ProjectId),
    Subscriptions(ProjectId),
    Github(ProjectId),
}

#[derive(Default)]
pub(super) struct History {
    at: Option<Place>,
    back: Vec<Place>,
    forward: Vec<Place>,
}

impl History {
    /// Notes the place shown now; moving somewhere new drops the forward places.
    pub(super) fn visit(&mut self, place: Place) {
        if self.at == Some(place) {
            return;
        }
        if let Some(left) = self.at.replace(place) {
            self.back.push(left);
            if self.back.len() > DEPTH {
                self.back.remove(0);
            }
        }
        self.forward.clear();
    }

    pub(super) fn back(&mut self) -> Option<Place> {
        let to = self.back.pop()?;
        if let Some(left) = self.at.replace(to) {
            self.forward.push(left);
        }
        Some(to)
    }

    pub(super) fn forward(&mut self) -> Option<Place> {
        let to = self.forward.pop()?;
        if let Some(left) = self.at.replace(to) {
            self.back.push(left);
        }
        Some(to)
    }

    /// Where `back` or `forward` actually landed, which can differ from the place asked for
    /// (the issues of the project still selected); the places ahead stay.
    pub(super) fn settle(&mut self, place: Place) {
        self.at = Some(place);
    }

    pub(super) fn can_go_back(&self) -> bool {
        !self.back.is_empty()
    }

    pub(super) fn can_go_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    /// Forgets a place that no longer exists (an archived project), wherever it is kept.
    pub(super) fn forget(&mut self, gone: impl Fn(Place) -> bool) {
        self.back.retain(|&place| !gone(place));
        self.forward.retain(|&place| !gone(place));
    }
}

impl Workspace {
    /// The place shown now.
    pub(super) fn place(&self) -> Place {
        let project = self.selected;
        let on = |make: fn(ProjectId) -> Place| project.map_or(Place::Issues(None), make);
        if self.on_chat() {
            Place::Chat
        } else if self.inbox.is_some() {
            Place::Inbox
        } else if self.people.is_some() {
            Place::People
        } else if let Some(work) = &self.work {
            Place::Work(work.person())
        } else if let Some(screen) = &self.mine {
            match screen.kind() {
                Kind::Home => Place::Home,
                Kind::MyIssues => Place::MyIssues,
            }
        } else if let Some(scope) = self.insights_of() {
            Place::Insights(scope.project())
        } else if self.budget.is_some() {
            on(Place::Budget)
        } else if self.subscriptions.is_some() {
            on(Place::Subscriptions)
        } else if self.github.is_some() {
            on(Place::Github)
        } else {
            Place::Issues(project)
        }
    }

    pub(super) fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.drop_gone_places();
        if let Some(place) = self.history.back() {
            self.show_place(place, window, cx);
            self.history.settle(self.place());
        }
    }

    pub(super) fn go_forward(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.drop_gone_places();
        if let Some(place) = self.history.forward() {
            self.show_place(place, window, cx);
            self.history.settle(self.place());
        }
    }

    fn drop_gone_places(&mut self) {
        let model = self.engine.model();
        let live = |id: ProjectId| model.project(id).is_some_and(|p| !p.archived);
        self.history.forget(|place| match place {
            Place::Issues(Some(id))
            | Place::Insights(Some(id))
            | Place::Budget(id)
            | Place::Subscriptions(id)
            | Place::Github(id) => !live(id),
            Place::Issues(None)
            | Place::Insights(None)
            | Place::Home
            | Place::MyIssues
            | Place::Inbox
            | Place::Chat
            | Place::People
            | Place::Work(_) => false,
        });
    }

    fn show_place(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        self.close_palette(window, cx);
        match place {
            Place::Issues(project) => {
                if let Some(project) = project {
                    self.select_project(project, window, cx);
                } else {
                    self.close_screens(window, cx);
                }
            }
            Place::Home => self.open_mine(Kind::Home, window, cx),
            Place::MyIssues => self.open_mine(Kind::MyIssues, window, cx),
            Place::Inbox => self.open_inbox(window, cx),
            Place::Chat => self.open_chat(window, cx),
            Place::People => self.open_people(window, cx),
            Place::Work(person) => self.open_work(person, window, cx),
            Place::Insights(project) => {
                self.open_insights(window, cx);
                self.pick_insights_project(project, window, cx);
            }
            Place::Budget(project) => {
                self.select_project(project, window, cx);
                self.open_budget(window, cx);
            }
            Place::Subscriptions(project) => {
                self.select_project(project, window, cx);
                self.open_subscriptions(window, cx);
            }
            Place::Github(project) => {
                self.select_project(project, window, cx);
                self.open_github(window, cx);
            }
        }
        cx.notify();
    }

    /// Closes whichever screen shows, so the issues come back.
    pub(super) fn close_screens(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_menus(window, cx);
        self.close_people(window, cx);
        self.close_work(window, cx);
        self.close_inbox(window, cx);
        self.close_budget(window, cx);
        self.close_subscriptions(window, cx);
        self.close_insights(window, cx);
        self.close_github(window, cx);
        self.close_docs(window, cx);
        self.close_sprints(window, cx);
        self.close_milestones(window, cx);
        self.close_mine(window, cx);
        self.close_timesheet(window, cx);
        self.close_reports(window, cx);
        self.close_triage(window, cx);
        self.close_timeline(window, cx);
    }
}

#[cfg(test)]
mod tests;

impl Workspace {
    /// Ctrl+= and Ctrl+- step the interface zoom; Ctrl+0 (`None`) puts it back to 1. Kept on this
    /// device.
    fn zoom(&mut self, step: Option<isize>, window: &mut Window, cx: &mut Context<Self>) {
        let now = cx
            .try_global::<crate::scale::Zoom>()
            .map_or(1., |zoom| zoom.0);
        let zoom = step.map_or(1., |step| crate::scale::zoomed(now, step));
        self.set_zoom(zoom, window, cx);
    }

    pub(super) fn set_zoom(&mut self, zoom: f32, window: &mut Window, cx: &mut Context<Self>) {
        cx.set_global(crate::scale::Zoom(zoom));
        if let Err(error) = self.prefs.set_zoom(f64::from(zoom)) {
            self.show_toast(format!("Loomis could not keep the zoom: {error}"), cx);
        }
        let percent = (zoom * 100.).round();
        self.show_toast(format!("Zoom {percent}%"), cx);
        window.refresh();
    }
}
