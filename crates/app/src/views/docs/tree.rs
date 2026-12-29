//! The folders beside the list, and the way to the open folder over it.
use crate::ui::Clickable as _;
use domain::{Folder, FolderId, Folders, ProjectId};
use gpui_kit::{
    AnyElement, Div, FontWeight, KeyDownEvent, Role, SharedString, Stateful, div, prelude::*,
    transparent_black,
};

use super::{
    super::{Workspace, sprints::kit},
    Place,
    act::takes_drops,
};
use crate::{
    icons::Icon,
    scale::px,
    ui::{
        self,
        tokens::{self, PageColors},
    },
};

pub(super) const WIDTH: f32 = 220.;
pub(super) const GAP: f32 = 16.;
/// The narrowest page the tree stands beside the list on.
pub(super) const FROM: f32 = 760.;

/// One row of the tree.
struct Branch {
    id: FolderId,
    name: SharedString,
    depth: usize,
    /// `None` without folders in it.
    open: Option<bool>,
}

/// The folders of the tree that are in view, each under the one it lies in.
fn branches(folders: &Folders<'_>, open: impl Fn(FolderId) -> bool) -> Vec<Branch> {
    let known = |id: &FolderId| folders.get(*id).is_some();
    let mut live: Vec<Folder> = folders.iter().filter(|folder| !folder.archived).collect();
    // The last one first, as they are taken from the end.
    live.sort_by_key(|folder| std::cmp::Reverse((folder.name.to_lowercase(), folder.id)));
    let inside = |parent: Option<FolderId>, depth: usize| {
        let of = live
            .iter()
            .filter(move |folder| folder.parent.filter(known) == parent);
        of.map(move |folder| (*folder, depth))
    };
    let mut next: Vec<_> = inside(None, 0).collect();
    let mut shown = Vec::new();
    while let Some((folder, depth)) = next.pop() {
        let is_open = open(folder.id);
        let mut below: Vec<_> = inside(Some(folder.id), depth + 1).collect();
        shown.push(Branch {
            id: folder.id,
            name: folder.name.to_owned().into(),
            depth,
            open: (!below.is_empty()).then_some(is_open),
        });
        if is_open {
            next.append(&mut below);
        }
    }
    shown
}

impl Workspace {
    fn fold_docs(&mut self, folder: FolderId, open: bool, cx: &mut Context<Self>) {
        if let Some(screen) = &mut self.docs {
            if open {
                screen.open.insert(folder);
            } else {
                screen.open.remove(&folder);
            }
            cx.notify();
        }
    }
}

pub(super) fn render(
    this: &mut Workspace,
    project: ProjectId,
    may: bool,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let (branches, trashed) = {
        let model = this.engine.model();
        let open = this.docs.as_ref().map(|screen| &screen.open);
        let is_open = |id| open.is_some_and(|open| open.contains(&id));
        let trashed = model.trashed_folders(project).len() + model.trashed(project, None).len();
        (branches(&model.folders(project), is_open), trashed)
    };
    let place = this.docs.as_ref().map(|screen| screen.place);
    let here = |at: Place| place == Some(at);
    let top = Place::In(None);
    let all = line("docs-all", "All documents", Icon::Doc, here(top), 0, page);
    let all = goes(all, top, cx);
    let all = takes_drops(all, None, may, page, cx);
    let trash = line(
        "docs-trash",
        "Trash",
        Icon::Trash,
        here(Place::Trash),
        0,
        page,
    );
    let trash = goes(trash, Place::Trash, cx).when(trashed > 0, |row| {
        let count = div().text_size(px(12.)).text_color(page.mu);
        row.child(count.child(trashed.to_string()))
    });
    let rows: Vec<_> = branches
        .iter()
        .map(|branch| folder(branch, here(Place::In(Some(branch.id))), may, page, cx))
        .collect();
    kit::card(page)
        .id("docs-tree")
        .debug_selector(|| "docs-tree".to_owned())
        .role(Role::Tree)
        .aria_label("Folders")
        .flex_none()
        .w(px(WIDTH))
        .p(px(6.))
        .flex()
        .flex_col()
        .gap(px(1.))
        .child(all)
        .children(rows)
        .child(div().my(px(5.)).mx(px(8.)).h(px(1.)).bg(page.line))
        .child(trash)
        .into_any_element()
}

/// Pressing the row, or Enter on it, opens the place.
fn goes(row: Stateful<Div>, to: Place, cx: &mut Context<Workspace>) -> Stateful<Div> {
    row.on_click(cx.listener(move |this, _, window, cx| {
        cx.stop_propagation();
        this.show_docs_at(to, window, cx);
    }))
}

fn line(
    id: impl Into<SharedString>,
    name: impl Into<SharedString>,
    icon: Icon,
    on: bool,
    depth: usize,
    page: &PageColors,
) -> Stateful<Div> {
    let (id, name): (SharedString, SharedString) = (id.into(), name.into());
    let selector = format!("docs-tree-{name}");
    let (hov, ink) = (page.hov, if on { page.tx } else { page.tx2 });
    // At most eight deep.
    let indent = f32::from(u8::try_from(depth).unwrap_or(u8::MAX)) * 14.;
    div()
        .id(id)
        .debug_selector(move || selector)
        .role(Role::TreeItem)
        .aria_label(name.clone())
        .aria_level(depth + 1)
        .aria_selected(on)
        .tab_index(0)
        .h(px(32.))
        .pl(px(8. + indent))
        .pr(px(8.))
        .flex()
        .items_center()
        .gap(px(7.))
        .rounded(px(8.))
        .border_1()
        .border_color(transparent_black())
        .focus_visible(|row| row.border_color(tokens::FOCUS_RING))
        .clickable()
        .text_size(px(13.))
        .text_color(ink)
        .when(on, |row| {
            row.bg(page.row_sel).font_weight(FontWeight::MEDIUM)
        })
        .when(!on, |row| row.hover(move |row| row.bg(hov)))
        .child(ui::icon(icon, 15., if on { page.tx } else { page.mu }))
        .child(div().flex_1().min_w_0().truncate().child(name))
}

fn folder(
    branch: &Branch,
    on: bool,
    may: bool,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let (id, open) = (branch.id, branch.open);
    let row = line(
        format!("docs-branch-{id}"),
        branch.name.clone(),
        Icon::Folder,
        on,
        branch.depth,
        page,
    );
    let row = goes(row, Place::In(Some(id)), cx)
        .when_some(open, StatefulInteractiveElement::aria_expanded)
        // Left and Right close and open it, as in every tree.
        .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
            let to = match event.keystroke.key.as_str() {
                "right" => true,
                "left" => false,
                _ => return,
            };
            cx.stop_propagation();
            this.fold_docs(id, to, cx);
        }))
        .children(open.map(|open| {
            let (label, icon) = if open {
                (format!("Close {}", branch.name), Icon::ChevronDown)
            } else {
                (format!("Open {}", branch.name), Icon::Chevron)
            };
            let hov = page.hov;
            let selector = format!("docs-fold-{}", branch.name);
            div()
                .id(SharedString::from(format!("docs-fold-{id}")))
                .debug_selector(move || selector)
                .role(Role::Button)
                .aria_label(label)
                .size(px(24.))
                .mr(px(-4.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.))
                .hover(move |fold| fold.bg(hov))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.fold_docs(id, !open, cx);
                }))
                .child(ui::icon(icon, 12., page.mu))
        }));
    takes_drops(row, Some(id), may, page, cx)
}

/// "Website / Design / Screens": each part opens its folder and takes what is dropped on it.
pub(super) fn crumbs(
    this: &Workspace,
    project: ProjectId,
    may: bool,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let mut parts: Vec<(Place, SharedString)> = Vec::new();
    {
        let model = this.engine.model();
        let name = model.project(project).map(|row| row.name.clone());
        parts.push((Place::In(None), name.unwrap_or_default().into()));
        match this.docs.as_ref().map(|screen| screen.place) {
            Some(Place::In(Some(folder))) => {
                let folders = model.folders(project);
                let path = folders.path(folder);
                parts.extend(path.iter().filter_map(|id| {
                    let folder = folders.get(*id)?;
                    Some((Place::In(Some(*id)), folder.name.to_owned().into()))
                }));
            }
            Some(Place::Trash) => parts.push((Place::Trash, "Trash".into())),
            Some(Place::In(None)) | None => {}
        }
    }
    let last = parts.len() - 1;
    let crumbs = parts.into_iter().enumerate().map(|(at, (place, name))| {
        let here = at == last;
        let selector = format!("docs-crumb-{name}");
        let (hov, tx) = (page.hov, page.tx);
        let crumb = div()
            .id(("docs-crumb", at))
            .debug_selector(move || selector)
            .role(Role::Link)
            .aria_label(name.clone())
            .min_w(px(24.))
            .h(px(28.))
            .px(px(6.))
            .flex()
            .items_center()
            .rounded(px(7.))
            .border_1()
            .border_color(transparent_black())
            .text_color(if here { page.tx } else { page.mu })
            .when(here, |crumb| crumb.font_weight(FontWeight::MEDIUM))
            .when(!here, |crumb| {
                crumb
                    .tab_index(0)
                    .clickable()
                    .focus_visible(|crumb| crumb.border_color(tokens::FOCUS_RING))
                    .hover(move |crumb| crumb.bg(hov).text_color(tx))
            })
            .child(div().truncate().child(name));
        let crumb = if here { crumb } else { goes(crumb, place, cx) };
        let crumb = match place {
            Place::In(folder) if !here => takes_drops(crumb, folder, may, page, cx),
            _ => crumb,
        };
        let chevron = (at > 0).then(|| ui::icon(Icon::Chevron, 12., page.mu2));
        div()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(2.))
            .children(chevron)
            .child(crumb)
    });
    let crumbs: Vec<_> = crumbs.collect();
    div()
        .id("docs-crumbs")
        .role(Role::Navigation)
        .aria_label("Where you are")
        .min_w_0()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(2.))
        .ml(px(-7.))
        .text_size(px(13.))
        .children(crumbs)
}
