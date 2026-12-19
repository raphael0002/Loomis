//! Docs (G then D): the open project's own documents, such as its architecture or SRS. Everyone
//! who sees the project opens them; members who may edit its issues upload and remove them. Files
//! dropped from Explorer onto the page upload too.
use std::collections::HashMap;

use crate::scale::px;
use domain::{Action, AttachmentId, Day, ProjectId, Target, can};
use gpui_kit::{
    AnyElement, ExternalPaths, FocusHandle, FontWeight, Role, SharedString, Window, div, prelude::*,
};
use protocol::{AttachTo, Op};

use super::{
    OpenDocs, Workspace,
    planning::{date_text, size_text, today},
};
use crate::{icons::Icon, theme, ui};
use gpui_kit::component::{Sizable as _, button::ButtonVariants as _};

pub(super) struct Screen {
    /// The screen itself, focused while it has no rows, so its keys still work.
    focus: FocusHandle,
    rows: HashMap<AttachmentId, FocusHandle>,
}

pub(super) fn actions(
    root: gpui_kit::Stateful<gpui_kit::Div>,
    cx: &mut Context<Workspace>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    root.on_action(cx.listener(|this, _: &OpenDocs, window, cx| this.open_docs(window, cx)))
}

/// One document as the page lists it.
struct Doc {
    id: AttachmentId,
    name: SharedString,
    /// "PDF", "DOCX", or "FILE" when the name has no extension.
    kind: SharedString,
    /// "2.4 MB · Ada · Dec 19".
    detail: String,
}

impl Workspace {
    pub(super) fn open_docs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_none() {
            return self.show_toast("Create a project first: press Ctrl+Shift+N.", cx);
        }
        if self.docs.is_none() {
            self.close_screens(window, cx);
            self.close_picker(window, cx);
            let screen = Screen {
                focus: cx.focus_handle(),
                rows: HashMap::new(),
            };
            screen.focus.focus(window, cx);
            self.docs = Some(screen);
        }
        cx.notify();
    }

    /// True if the page was open; the issues come back.
    pub(super) fn close_docs(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.docs.take().is_none() {
            return false;
        }
        self.focus.focus(window, cx);
        true
    }

    /// Whether this user may add and remove `project`'s documents: whoever may edit its issues.
    fn may_edit_docs(&self, project: ProjectId) -> bool {
        let model = self.engine.model();
        let (Some(actor), Some(row)) = (model.actor(Some(project)), model.project(project)) else {
            return false;
        };
        let target = Target {
            visibility: row.visibility,
            assignee: None,
        };
        can(&actor, Action::EditIssue, &target)
    }

    fn upload_docs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.selected else {
            return;
        };
        if !self.can_write(cx) {
            return;
        }
        if !self.may_edit_docs(project) {
            return self.show_toast(
                "You can read this project's documents but not add them.",
                cx,
            );
        }
        Self::pick_and_upload(AttachTo::Project(project), "Upload", window, cx);
    }

    fn drop_docs(&mut self, paths: &ExternalPaths, cx: &mut Context<Self>) {
        let Some(project) = self.selected else {
            return;
        };
        if !self.can_write(cx) {
            return;
        }
        if !self.may_edit_docs(project) {
            return self.show_toast(
                "You can read this project's documents but not add them.",
                cx,
            );
        }
        let files: Vec<_> = paths
            .paths()
            .iter()
            .filter(|path| path.is_file())
            .cloned()
            .collect();
        Self::upload_paths(AttachTo::Project(project), files, cx);
    }

    fn remove_doc(&mut self, id: AttachmentId, name: &str, cx: &mut Context<Self>) {
        let op = Op::ArchiveAttachment { id, archived: true };
        if let Some(step) = self.edit(vec![op], cx) {
            self.show_undo(format!("Removed {name}."), step, cx);
        }
    }

    fn shown_docs(&self, project: ProjectId) -> Vec<Doc> {
        let model = self.engine.model();
        let day = today();
        model
            .documents(project)
            .into_iter()
            .map(|file| {
                let by = model
                    .member(file.uploader)
                    .map_or("Someone", |member| member.name.as_str());
                let kind = file
                    .name
                    .rsplit_once('.')
                    .map(|(_, ext)| ext)
                    .filter(|ext| !ext.is_empty() && ext.len() <= 4)
                    .unwrap_or("file")
                    .to_uppercase();
                Doc {
                    id: file.id,
                    name: file.name.clone().into(),
                    kind: kind.into(),
                    detail: format!(
                        "{} · {by} · {}",
                        size_text(file.size),
                        date_text(Day::from_ms(file.created_ms), day)
                    ),
                }
            })
            .collect()
    }
}

/// The Docs page in place of the issues, when open.
pub(super) fn render(
    this: &mut Workspace,
    _: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    this.docs.as_ref()?;
    let p = theme::palette(cx);
    let project = this.selected?;
    let key = this.engine.model().project(project)?.key.clone();
    let may = this.may_edit_docs(project);
    let docs = this.shown_docs(project);
    let screen = this.docs.as_mut()?;
    screen
        .rows
        .retain(|id, _| docs.iter().any(|doc| doc.id == *id));
    let screen_focus = screen.focus.clone();
    let count = docs.len();
    let rows: Vec<AnyElement> = docs
        .into_iter()
        .map(|doc| {
            let focus = screen
                .rows
                .entry(doc.id)
                .or_insert_with(|| cx.focus_handle().tab_stop(true))
                .clone();
            doc_row(doc, &focus, may, &p, cx)
        })
        .collect();
    let subtitle = match count {
        0 => format!("Shared with everyone on {key}"),
        1 => format!("1 document · shared with everyone on {key}"),
        n => format!("{n} documents · shared with everyone on {key}"),
    };
    let (accent, hover) = (p.accent_text, p.hover);
    Some(
        div()
            .id("docs")
            .key_context("Docs")
            .track_focus(&screen_focus)
            .role(Role::Region)
            .aria_label("Docs")
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .gap_4()
            .p_4()
            .rounded(px(8.))
            .bg(p.surface)
            .border_1()
            .border_color(p.border)
            .overflow_y_scroll()
            // Files dragged in from Explorer light the page up and upload where they land.
            .drag_over::<ExternalPaths>(move |style, _, _, _| {
                style.border_color(accent).bg(hover)
            })
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| this.drop_docs(paths, cx)))
            .child(header(subtitle, may, &p, cx))
            .child(
                div()
                    .id("doc-list")
                    .role(Role::List)
                    .aria_label(format!("Documents, {count}"))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(rows)
                    .when(count == 0, |list| list.child(empty(may, &p))),
            )
            .into_any_element(),
    )
}

/// The title, what the page holds, and Upload for those who may.
fn header(
    subtitle: String,
    may: bool,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap_3()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(
                    div()
                        .id("docs-title")
                        .role(Role::Heading)
                        .aria_label("Docs")
                        .text_size(px(16.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Docs"),
                )
                .child(div().text_color(p.text_muted).child(subtitle)),
        )
        .child(div().flex_1())
        .when(may, |header| {
            header.child(
                ui::Button::new("docs-upload")
                    .debug_selector(|| "docs-upload".to_owned())
                    .accessibility_label("Upload")
                    .gap(px(6.))
                    .child(ui::icon(Icon::Upload, 14., p.on_primary))
                    .child("Upload")
                    .primary()
                    .tooltip("Upload documents, or drop files on this page")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.upload_docs(window, cx);
                    })),
            )
        })
}

/// No documents: one sentence, and where to drop them.
fn empty(may: bool, p: &theme::Palette) -> AnyElement {
    let text = "No documents yet";
    let hint = if may {
        "Upload the architecture, SRS or any file the team needs, or drop files here."
    } else {
        "Members who edit this project's issues add them."
    };
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap_2()
        .py(px(48.))
        .rounded(px(10.))
        .border_1()
        .border_dashed()
        .border_color(p.border_strong)
        .child(ui::icon(Icon::Doc, 28., p.text_faint))
        .child(
            div()
                .id("docs-empty")
                .role(Role::Label)
                .aria_label(text)
                .font_weight(FontWeight::MEDIUM)
                .child(text),
        )
        .child(
            div()
                .text_size(px(12.5))
                .text_color(p.text_muted)
                .child(hint),
        )
        .into_any_element()
}

/// One document: its type badge, name and details; Open, and Remove for those who may.
fn doc_row(
    doc: Doc,
    focus: &FocusHandle,
    may: bool,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let Doc {
        id,
        name,
        kind,
        detail,
    } = doc;
    let label = format!("{name}, {detail}");
    let element = SharedString::from(format!("doc-{id}"));
    let open = {
        let name = name.clone();
        cx.listener(move |this: &mut Workspace, _, window, cx| {
            this.open_attachment(id, name.clone(), window, cx);
        })
    };
    let open_button = {
        let name = name.clone();
        ui::Button::new(SharedString::from(format!("doc-open-{id}")))
            .debug_selector(|| "doc-open".to_owned())
            .accessibility_label("Open")
            .gap(px(6.))
            .child(ui::icon(Icon::Open, 13., p.text_muted))
            .child("Open")
            .ghost()
            .small()
            .tab_stop(false)
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.open_attachment(id, name.clone(), window, cx);
            }))
    };
    super::sidebar::control(element, Role::ListItem, label, focus, p)
        .h(px(52.))
        .px_3()
        .flex()
        .items_center()
        .gap_3()
        .on_click(open)
        .child(
            div()
                .flex_none()
                .size(px(34.))
                .rounded(px(7.))
                .bg(p.info_bg)
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(9.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.accent_text)
                .child(kind),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(
                    div()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .child(name.clone()),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(12.))
                        .text_color(p.text_muted)
                        .child(detail),
                ),
        )
        .child(open_button)
        .when(may, |row| {
            row.child(
                ui::Button::new(SharedString::from(format!("doc-remove-{id}")))
                    .debug_selector(|| "doc-remove".to_owned())
                    .accessibility_label("Remove")
                    .child(ui::icon(Icon::Trash, 13., p.text_muted))
                    .ghost()
                    .small()
                    .tab_stop(false)
                    .tooltip("Remove")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.remove_doc(id, &name, cx);
                    })),
            )
        })
        .into_any_element()
}
