//! The folders beside the list, and the way to the open folder over it, as in Explorer.
use crate::ui::Clickable as _;
use domain::{Folder, FolderId, Folders, ProjectId};
use gpui_kit::{
    AnyElement, ClickEvent, Div, FontWeight, KeyDownEvent, Role, SharedString, Stateful, div,
    prelude::*, transparent_black,
};

use super::{
    super::{
        Workspace,
        sprints::{
            kit,
            menu::{self, Look, Mark, Row},
        },
    },
    Place,
    act::takes_drops,
    rows,
};
use crate::{
    icons::Icon,
    scale::px,
    theme::Palette,
    ui::{
        self,
        tokens::{self, PageColors},
    },
};

pub(super) const WIDTH: f32 = 220.;
/// The narrowest page the tree stands beside the list on.
pub(super) const FROM: f32 = 760.;
/// The arrow that opens a folder of the tree.
const FOLD: f32 = 20.;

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
    let screen = this.docs.as_ref();
    let place = screen.map(|screen| screen.place);
    let scroll = screen.map_or_else(Default::default, |screen| screen.nav.clone());
    let here = |at: Place| place == Some(at);
    let mark = |icon, at| {
        let ink = if here(at) { page.tx } else { page.mu };
        ui::icon(icon, 16., ink).into_any_element()
    };
    let top = Place::In(None);
    let all = line("docs-all", "All documents", here(top), 0, page)
        .child(blank())
        .child(mark(Icon::Home, top))
        .child(named("All documents"));
    let all = takes_drops(goes(all, top, cx), None, may, page, cx);
    let recent = line("docs-recent", "Recent", here(Place::Recent), 0, page)
        .child(blank())
        .child(mark(Icon::Clock, Place::Recent))
        .child(named("Recent"));
    let trash = line("docs-trash", "Trash", here(Place::Trash), 0, page)
        .child(blank())
        .child(mark(Icon::Trash, Place::Trash))
        .child(named("Trash"));
    let trash = goes(trash, Place::Trash, cx).when(trashed > 0, |row| {
        let count = div().text_size(px(12.)).text_color(page.mu);
        row.child(count.child(trashed.to_string()))
    });
    let rule = || div().my(px(6.)).mx(px(8.)).h(px(1.)).bg(page.line);
    let some = !branches.is_empty();
    let rows: Vec<_> = branches
        .iter()
        .map(|branch| folder(branch, here(Place::In(Some(branch.id))), may, page, cx))
        .collect();
    let rows = div()
        .id("docs-tree")
        .debug_selector(|| "docs-tree".to_owned())
        .role(Role::Tree)
        .aria_label("Folders")
        .on_key_down(|event: &KeyDownEvent, window, cx| {
            match event.keystroke.key.as_str() {
                "up" => window.focus_prev(cx),
                "down" => window.focus_next(cx),
                _ => return,
            }
            cx.stop_propagation();
        })
        .child(
            div()
                .p(px(8.))
                .flex()
                .flex_col()
                .gap(px(1.))
                .child(all)
                .child(goes(recent, Place::Recent, cx))
                .when(some, |tree| tree.child(rule()))
                .children(rows)
                .child(rule())
                .child(trash),
        );
    div()
        .flex_none()
        .w(px(WIDTH))
        .h_full()
        .flex()
        .flex_col()
        .border_r_1()
        .border_color(page.line)
        .child(kit::scrolled(&scroll, rows))
        .into_any_element()
}

/// Where a folder has the arrow that opens it.
fn blank() -> Div {
    div().flex_none().w(px(FOLD))
}

fn named(name: impl Into<SharedString>) -> Div {
    div().flex_1().min_w_0().truncate().child(name.into())
}

/// Pressing the row, or Enter on it, opens the place.
fn goes(row: Stateful<Div>, to: Place, cx: &mut Context<Workspace>) -> Stateful<Div> {
    row.on_click(cx.listener(move |this, _, window, cx| {
        cx.stop_propagation();
        this.show_docs_at(to, window, cx);
    }))
}

/// A row of the tree without its parts; the open place has a bar at its left.
fn line(
    id: impl Into<SharedString>,
    name: impl Into<SharedString>,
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
        .aria_label(name)
        .aria_level(depth + 1)
        .aria_selected(on)
        .tab_index(0)
        .relative()
        .h(px(30.))
        .pl(px(4. + indent))
        .pr(px(8.))
        .flex()
        .items_center()
        .gap(px(7.))
        .rounded(px(6.))
        .border_1()
        .border_color(transparent_black())
        .focus_visible(|row| row.border_color(tokens::FOCUS_RING))
        .clickable()
        .text_size(px(13.))
        .text_color(ink)
        .when(on, |row| {
            let bar = div().absolute().left_0().top(px(6.)).h(px(16.)).w(px(3.));
            row.bg(page.row_sel)
                .font_weight(FontWeight::MEDIUM)
                .child(bar.rounded(px(2.)).bg(page.acc))
        })
        .when(!on, |row| row.hover(move |row| row.bg(hov)))
}

fn folder(
    branch: &Branch,
    on: bool,
    may: bool,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let (id, open) = (branch.id, branch.open);
    let arrow = match open {
        None => blank().into_any_element(),
        Some(open) => {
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
                .size(px(FOLD))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(5.))
                .hover(move |fold| fold.bg(hov))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.fold_docs(id, !open, cx);
                }))
                .child(ui::icon(icon, 12., page.mu))
                .into_any_element()
        }
    };
    let id_text = format!("docs-branch-{id}");
    let row = line(id_text, branch.name.clone(), on, branch.depth, page);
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
        .child(arrow)
        .child(rows::folder(17.))
        .child(named(branch.name.clone()));
    takes_drops(row, Some(id), may, page, cx)
}

/// A part of the way: its place, its name and the folders in it.
struct Part {
    place: Place,
    name: SharedString,
    below: Vec<(FolderId, String)>,
}

/// From the project down to the open folder.
fn parts(this: &Workspace, project: ProjectId) -> Vec<Part> {
    let model = this.engine.model();
    let folders = model.folders(project);
    let below = |parent: Option<FolderId>| {
        let inside = folders
            .iter()
            .filter(|folder| !folder.archived && folder.parent == parent);
        let mut below: Vec<_> = inside
            .map(|folder| (folder.id, folder.name.to_owned()))
            .collect();
        below.sort_by_key(|(id, name)| (name.to_lowercase(), *id));
        below
    };
    let project = model.project(project).map(|row| row.name.clone());
    let mut parts = vec![Part {
        place: Place::In(None),
        name: project.unwrap_or_default().into(),
        below: below(None),
    }];
    let last = |place, name: &'static str| Part {
        place,
        name: name.into(),
        below: Vec::new(),
    };
    match this.docs.as_ref().map(|screen| screen.place) {
        Some(Place::In(Some(folder))) => {
            let path = folders.path(folder);
            parts.extend(path.iter().filter_map(|id| {
                Some(Part {
                    place: Place::In(Some(*id)),
                    name: folders.get(*id)?.name.to_owned().into(),
                    below: below(Some(*id)),
                })
            }));
        }
        Some(Place::Trash) => parts.push(last(Place::Trash, "Trash")),
        Some(Place::Recent) => parts.push(last(Place::Recent, "Recent")),
        Some(Place::In(None)) | None => {}
    }
    parts
}

/// The address bar, "Website › Design › Screens": each part opens its folder and takes what is
/// dropped on it, and the arrow after it lists the folders in it.
pub(super) fn crumbs(
    this: &mut Workspace,
    project: ProjectId,
    may: bool,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let parts = parts(this, project);
    let last = parts.len() - 1;
    let mut shown = Vec::new();
    for (at, part) in parts.into_iter().enumerate() {
        let here = at == last;
        let arrow = (!part.below.is_empty() || !here).then(|| arrow(this, at, &part, p, cx));
        shown.push(
            div()
                .min_w_0()
                .flex()
                .items_center()
                .child(crumb(at, &part, (here, may), &page, cx))
                .children(arrow),
        );
    }
    let mark = match this.docs.as_ref().map(|screen| screen.place) {
        Some(Place::Trash) => ui::icon(Icon::Trash, 15., page.mu).into_any_element(),
        Some(Place::Recent) => ui::icon(Icon::Clock, 15., page.mu).into_any_element(),
        _ => rows::folder(16.).into_any_element(),
    };
    div()
        .id("docs-crumbs")
        .role(Role::Navigation)
        .aria_label("Where you are")
        .flex_1()
        .min_w(px(120.))
        .h(px(34.))
        .px(px(10.))
        .flex()
        .items_center()
        .gap(px(4.))
        .rounded(px(8.))
        .border_1()
        .border_color(page.b2)
        .bg(page.bg)
        .text_size(px(13.))
        .child(mark)
        .children(shown)
}

fn crumb(
    at: usize,
    part: &Part,
    (here, may): (bool, bool),
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let (name, place) = (part.name.clone(), part.place);
    let selector = format!("docs-crumb-{name}");
    let (hov, tx) = (page.hov, page.tx);
    let crumb = div()
        .id(("docs-crumb", at))
        .debug_selector(move || selector)
        .role(Role::Link)
        .aria_label(name.clone())
        .min_w(px(24.))
        .h(px(26.))
        .px(px(6.))
        .flex()
        .items_center()
        .rounded(px(5.))
        .border_1()
        .border_color(transparent_black())
        .text_color(if here { page.tx } else { page.tx3 })
        .when(here, |crumb| crumb.font_weight(FontWeight::MEDIUM))
        .when(!here, |crumb| {
            crumb
                .tab_index(0)
                .clickable()
                .focus_visible(|crumb| crumb.border_color(tokens::FOCUS_RING))
                .hover(move |crumb| crumb.bg(hov).text_color(tx))
        })
        .child(div().truncate().child(name));
    if here {
        return crumb;
    }
    let crumb = goes(crumb, place, cx);
    match place {
        Place::In(folder) => takes_drops(crumb, folder, may, page, cx),
        Place::Recent | Place::Trash => crumb,
    }
}

/// The arrow after a part, with the menu of the folders in it.
fn arrow(
    this: &mut Workspace,
    at: usize,
    part: &Part,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let icon = |icon| ui::icon(icon, 11., page.mu);
    if part.below.is_empty() {
        return div().flex_none().px(px(4.)).child(icon(Icon::Chevron));
    }
    let id = SharedString::from(format!("docs-below-{at}"));
    let look = Look {
        title: format!("Folders in {}", part.name).into(),
        width: 220.,
        right: false,
        under: 26.,
    };
    let rows = |_: &Workspace| {
        let row = |(id, name): &(FolderId, String)| {
            let to = Place::In(Some(*id));
            Row::new(name.clone(), move |this, window, cx| {
                this.show_docs_at(to, window, cx);
            })
            .mark(Mark::Icon(Icon::Folder))
        };
        part.below.iter().map(row).collect()
    };
    let menu = menu::under(this, &id, &look, rows, p, cx);
    let (hov, press, selector) = (page.hov, id.clone(), id.to_string());
    let turned = if menu.is_some() {
        Icon::ChevronDown
    } else {
        Icon::Chevron
    };
    let button = div()
        .id(id)
        .debug_selector(move || selector)
        .role(Role::Button)
        .aria_label(format!("Folders in {}", part.name))
        .tab_index(0)
        .w(px(20.))
        .h(px(26.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(5.))
        .border_1()
        .border_color(transparent_black())
        .focus_visible(|arrow| arrow.border_color(tokens::FOCUS_RING))
        .clickable()
        .hover(move |arrow| arrow.bg(hov))
        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
            cx.stop_propagation();
            this.press_menu(&press, event, window, cx);
        }))
        .child(icon(turned));
    div().relative().flex_none().child(button).children(menu)
}
