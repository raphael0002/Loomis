//! Pins: Shift+P pins the selected issue (or, with none selected, the open saved view) to its
//! project; Ctrl+K lists the selected project's pins while its field is empty. Pins live in this
//! device's `Prefs`, never on the server.
use client::{PinTarget, now_ms};
use domain::ProjectId;
use gpui_kit::{SharedString, prelude::*};

use super::{Workspace, mine::Kind};

/// Seconds since 1970, the clock pins are ordered by.
fn now() -> i64 {
    now_ms() / 1000
}

impl Workspace {
    /// What Shift+P acts on, with its project and its name in toasts.
    fn pin_target(&self) -> Option<(ProjectId, PinTarget, String)> {
        if self.screen_open() && !self.showing(Kind::MyIssues) {
            return None;
        }
        // Read before taking the model: a second read lock on this thread can deadlock behind a
        // waiting sync writer.
        // My tasks has no saved views; the one open behind it stays out of this.
        let open = self.open_view().filter(|_| !self.screen_open());
        let target = self.target();
        let model = self.engine.model();
        if let Some(issue) = target.and_then(|id| model.issue(id)) {
            let key = model.project(issue.project).map_or("", |p| p.key.as_str());
            return Some((
                issue.project,
                PinTarget::Issue(issue.id),
                format!("{key}-{}", issue.number),
            ));
        }
        let (id, name) = open?;
        let project = model.view(id)?.project;
        Some((project, PinTarget::View(id), format!("view “{name}”")))
    }

    pub(super) fn toggle_pin(&mut self, cx: &mut Context<Self>) {
        let Some((project, target, name)) = self.pin_target() else {
            return self.show_toast("Select an issue or open a saved view to pin it.", cx);
        };
        let text = match self.prefs.toggle_pin(project, target, now()) {
            Ok(true) => format!("Pinned {name}. {} lists it.", crate::keys::label("ctrl-k")),
            Ok(false) => format!("Unpinned {name}."),
            Err(error) => format!("Loomis could not save the pin: {error}"),
        };
        self.show_toast(text, cx);
    }

    /// The selected project's live pins with their labels: "WEB-12 Title" for an issue, the
    /// name for a view. Archived ones wait, hidden, until they come back.
    pub(super) fn pinned(&self) -> Vec<(PinTarget, SharedString)> {
        let Some(project) = self.selected else {
            return Vec::new();
        };
        let model = self.engine.model();
        self.prefs
            .pins(project)
            .filter_map(|pin| {
                let label = match pin.target {
                    PinTarget::Issue(id) => {
                        let issue = model.issue(id).filter(|i| !i.archived)?;
                        let project = model.project(issue.project).filter(|p| !p.archived)?;
                        format!("{}-{} {}", project.key, issue.number, issue.title)
                    }
                    PinTarget::View(id) => model.view(id).filter(|v| !v.archived)?.name.clone(),
                };
                Some((pin.target, label.into()))
            })
            .collect()
    }
}
