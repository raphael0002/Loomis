//! Pins and Recent in the sidebar: Shift+P pins the selected issue (or, with none selected, the
//! open saved view) to its project; Ctrl+Shift+P files a pin in a folder. Opening an issue puts
//! it in Recent for a day. Both live in this device's `Prefs`, never on the server.
use client::PinTarget;
use domain::{IssueId, ProjectId};
use gpui_kit::{
    Entity, Role, SharedString, Subscription, Window,
    component::input::{Input, InputEvent, InputState},
    div,
    prelude::*,
    px,
};

use super::{Workspace, sidebar::row, thread::now_ms};
use crate::{icons::Icon, theme, ui};

/// The folder-name field while a pin is being filed.
pub(super) struct Filing {
    target: PinTarget,
    input: Entity<InputState>,
    _events: Subscription,
}

/// One row in Pinned or Recent.
struct Entry {
    target: PinTarget,
    label: SharedString,
    selector: String,
}

/// Seconds since 1970, the clock Recent counts in.
fn now() -> i64 {
    now_ms() / 1000
}

impl Workspace {
    /// What Shift+P and Ctrl+Shift+P act on, with its project and its name in toasts.
    fn pin_target(&self) -> Option<(ProjectId, PinTarget, String)> {
        if self.screen_open() {
            return None;
        }
        let model = self.engine.model();
        if let Some(issue) = self.target().and_then(|id| model.issue(id)) {
            let key = model.project(issue.project).map_or("", |p| p.key.as_str());
            return Some((
                issue.project,
                PinTarget::Issue(issue.id),
                format!("{key}-{}", issue.number),
            ));
        }
        let (id, name) = self.open_view()?;
        let project = model.view(id)?.project;
        Some((project, PinTarget::View(id), format!("view “{name}”")))
    }

    /// Alt+Up/Down: reorders the focused pin within its folder.
    pub(super) fn move_pin(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let focused = self
            .sidebar
            .entries
            .iter()
            .find(|(_, focus)| focus.is_focused(window))
            .map(|((label, target), _)| (label.clone(), *target));
        let Some((label, target)) = focused else {
            return self.show_toast("Focus a pinned item first: Tab to it.", cx);
        };
        if label == "Recent" {
            return self.show_toast("Recent items cannot be reordered.", cx);
        }
        if let Err(error) = self.prefs.move_pin(target, step) {
            return self.show_toast(format!("Loomis could not save the pin order: {error}"), cx);
        }
        cx.notify();
    }

    pub(super) fn toggle_pin(&mut self, cx: &mut Context<Self>) {
        let Some((project, target, name)) = self.pin_target() else {
            return self.show_toast("Select an issue or open a saved view to pin it.", cx);
        };
        let text = match self.prefs.toggle_pin(project, target, now()) {
            Ok(true) => format!("Pinned {name} to the sidebar."),
            Ok(false) => format!("Unpinned {name}."),
            Err(error) => format!("Loomis could not save the pin: {error}"),
        };
        self.show_toast(text, cx);
    }

    /// Ctrl+Shift+P: asks for a folder name for the pinned target.
    pub(super) fn start_filing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, target, _)) = self.pin_target() else {
            return self.show_toast("Select an issue or open a saved view to pin it.", cx);
        };
        if !self.prefs.pinned(target) {
            return self.show_toast("Pin it first: Shift+P.", cx);
        }
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Folder name, or empty for no folder")
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        let events = cx.subscribe_in(&input, window, |this, input, event, window, cx| {
            if let InputEvent::PressEnter { .. } = event {
                let folder = input.read(cx).value().to_string();
                this.file_pin(&folder, window, cx);
            }
        });
        self.filing = Some(Filing {
            target,
            input,
            _events: events,
        });
        cx.notify();
    }

    fn file_pin(&mut self, folder: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(filing) = self.filing.take() else {
            return;
        };
        if let Err(error) = self.prefs.file_pin(filing.target, folder) {
            self.show_toast(format!("Loomis could not save the pin: {error}"), cx);
        }
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// True if the folder-name field was open.
    pub(super) fn close_filing(&mut self) -> bool {
        self.filing.take().is_some()
    }

    /// Opening an issue puts it at the top of Recent.
    pub(super) fn touch_recent(&mut self, issue: IssueId, cx: &mut Context<Self>) {
        if let Err(error) = self.prefs.touch(issue, now()) {
            self.show_toast(format!("Loomis could not update Recent: {error}"), cx);
        }
    }

    fn go_to(&mut self, target: PinTarget, window: &mut Window, cx: &mut Context<Self>) {
        match target {
            PinTarget::Issue(id) => {
                let Some(project) = self.engine.model().issue(id).map(|i| i.project) else {
                    return;
                };
                self.select_project(project, window, cx);
                self.open_panel(id, window, cx);
            }
            PinTarget::View(id) => self.open_saved_view(id, window, cx),
        }
    }

    /// "WEB-12 Title" for a live issue, the name for a live view; `None` once archived or gone.
    fn entry(&self, target: PinTarget, prefix: &str) -> Option<Entry> {
        let model = self.engine.model();
        let (label, tag) = match target {
            PinTarget::Issue(id) => {
                let issue = model.issue(id).filter(|i| !i.archived)?;
                let project = model.project(issue.project).filter(|p| !p.archived)?;
                let key = format!("{}-{}", project.key, issue.number);
                (format!("{key} {}", issue.title), key)
            }
            PinTarget::View(id) => {
                let view = model.view(id).filter(|v| !v.archived)?;
                (view.name.clone(), view.name.clone())
            }
        };
        Some(Entry {
            target,
            label: label.into(),
            selector: format!("{prefix}-{tag}"),
        })
    }
}

/// Pinned, folder by folder, then Recent.
pub(super) fn render(this: &mut Workspace, cx: &mut Context<Workspace>) -> impl IntoElement {
    let p = theme::palette(cx);
    let mut sections = div().flex().flex_col().gap(px(10.));
    if let Some(project) = this.selected {
        let pins: Vec<(String, Entry)> = this
            .prefs
            .pins(project)
            .filter_map(|pin| Some((pin.folder.clone(), this.entry(pin.target, "pin")?)))
            .collect();
        let mut folders: Vec<(String, Vec<Entry>)> = Vec::new();
        for (folder, entry) in pins {
            match folders.last_mut() {
                Some((name, entries)) if *name == folder => entries.push(entry),
                _ => folders.push((folder, vec![entry])),
            }
        }
        for (folder, entries) in folders {
            let label = if folder.is_empty() {
                "Pinned".to_owned()
            } else {
                folder
            };
            sections = sections.child(section(this, &label, entries, Icon::Pin, cx));
        }
        if let Some(filing) = &this.filing {
            sections = sections.child(
                div()
                    .px(px(8.))
                    .child(Input::new(&filing.input).aria_label("Folder name")),
            );
        }
    }
    let recent: Vec<Entry> = this
        .prefs
        .recent(now())
        .into_iter()
        .filter_map(|id| this.entry(PinTarget::Issue(id), "recent"))
        .collect();
    if !recent.is_empty() {
        sections = sections.child(section(this, "Recent", recent, Icon::Clock, cx));
    }
    sections.text_color(p.text)
}

/// A heading and a list of entries; each opens its issue or view.
fn section(
    this: &mut Workspace,
    label: &str,
    entries: Vec<Entry>,
    icon: Icon,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    let p = theme::palette(cx);
    let total = entries.len();
    let rows: Vec<_> = entries
        .into_iter()
        .enumerate()
        .map(|(position, entry)| {
            let focus = this
                .sidebar
                .entries
                .entry((label.to_owned(), entry.target))
                .or_insert_with(|| cx.focus_handle().tab_stop(true))
                .clone();
            let target = entry.target;
            let selector = entry.selector;
            row(
                SharedString::from(selector.clone()),
                Role::ListItem,
                entry.label.clone(),
                &focus,
                false,
                &p,
            )
            .debug_selector(move || selector.clone())
            .aria_position_in_set(position + 1)
            .aria_size_of_set(total)
            .gap(px(10.))
            .px(px(10.))
            .text_color(p.text_2)
            .on_click(cx.listener(move |this, _, window, cx| this.go_to(target, window, cx)))
            .child(ui::icon(icon, 15., p.text_muted))
            .child(div().min_w_0().truncate().child(entry.label))
        })
        .collect();
    div()
        .flex()
        .flex_col()
        .gap_0p5()
        .child(
            div()
                .h(px(26.))
                .pl(px(10.))
                .flex()
                .items_center()
                .text_size(px(12.))
                .text_color(p.text_muted)
                .child(label.to_owned()),
        )
        .child(
            div()
                .id(SharedString::from(format!("section-{label}")))
                .role(Role::List)
                .aria_label(label.to_owned())
                .flex()
                .flex_col()
                .gap_0p5()
                .children(rows),
        )
}
