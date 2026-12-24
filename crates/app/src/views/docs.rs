//! Docs (G then D): the open project's own documents, such as its architecture or SRS
//! (`Documents.dc.html`, the library). Everyone who sees the project opens them; members who may
//! edit its issues upload and remove them. Files dropped from Explorer onto the page upload too.
use std::cmp::Ordering;

use domain::{Action, AttachmentId, Day, ProjectId, Target, can};
use gpui_kit::{
    AnyElement, App, ClickEvent, Div, Entity, ExternalPaths, FocusHandle, FontWeight, Role,
    SharedString, Stateful, Subscription, Toggled, Window,
    component::{
        input::{InputEvent, InputState},
        tooltip::Tooltip,
    },
    div,
    prelude::*,
    relative, transparent_black,
};
use protocol::{AttachTo, Op};

use super::{
    OpenDocs, Workspace,
    confirm::{self, Question},
    planning::{date_text, size_text, today},
    project_header::avatar_slots,
    sprints::{
        kit::{self, Person},
        lines::{Line, Rows, Walk, lines},
        picks::glyph,
        rise,
    },
    team,
};
use crate::theme::wave::zone;
use crate::{
    components::segmented::{self, Size},
    icons::Icon,
    scale::px,
    theme::{self, Palette},
    ui::{self, tokens},
};

/// How many documents Recently added shows.
const RECENT: usize = 4;
/// The narrowest card and the space between two.
const CARD: f32 = 230.;
const GAP: f32 = 14.;
const CARD_HEIGHT: f32 = 180.;

/// What the list can be sorted by.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Column {
    Name,
    Kind,
    Owner,
    Added,
}

/// The columns with the design's widths; Task has no data, so its tenth goes to the name.
const COLUMNS: [(Column, &str, f32); 4] = [
    (Column::Name, "Name", 0.54),
    (Column::Kind, "Type", 0.14),
    (Column::Owner, "Owner", 0.18),
    (Column::Added, "Added", 0.14),
];

pub(super) struct Screen {
    /// The screen itself, focused while it has no rows, so its keys still work.
    pub(super) focus: FocusHandle,
    pub(super) walk: Walk<AttachmentId>,
    /// Narrows the documents to those whose name holds it.
    search: Entity<InputState>,
    query: String,
    /// Cards instead of the list.
    grid: bool,
    views: [FocusHandle; 2],
    /// The column sorted by, and whether from its high end.
    sort: (Column, bool),
    upload: FocusHandle,
    _search: Subscription,
}

pub(super) fn actions(root: Stateful<Div>, cx: &mut Context<Workspace>) -> Stateful<Div> {
    root.on_action(cx.listener(|this, _: &OpenDocs, window, cx| this.open_docs(window, cx)))
}

/// One document as the page lists it.
#[derive(Clone)]
struct Doc {
    id: AttachmentId,
    name: SharedString,
    /// "PDF", "DOCX", or "FILE" when the name has no extension.
    kind: SharedString,
    size: String,
    owner: Option<Person>,
    added_ms: i64,
}

impl Doc {
    fn owner_name(&self) -> &str {
        self.owner
            .as_ref()
            .map_or("Someone", |person| person.name.as_str())
    }

    /// "Today", "Yesterday", "Dec 10".
    fn added(&self) -> String {
        let (day, now) = (Day::from_ms(self.added_ms), today());
        match now.days() - day.days() {
            0 => "Today".to_owned(),
            1 => "Yesterday".to_owned(),
            _ => date_text(day, now),
        }
    }

    fn by(&self, other: &Self, column: Column) -> Ordering {
        let text = |a: &str, b: &str| a.to_lowercase().cmp(&b.to_lowercase());
        match column {
            Column::Name => text(&self.name, &other.name),
            Column::Kind => text(&self.kind, &other.kind),
            Column::Owner => text(self.owner_name(), other.owner_name()),
            Column::Added => self.added_ms.cmp(&other.added_ms),
        }
    }
}

impl Workspace {
    pub(super) fn open_docs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_none() {
            return self.show_toast("Create a project first: press Ctrl+Shift+N.", cx);
        }
        if self.docs.is_none() {
            self.close_screens(window, cx);
            self.close_picker(window, cx);
            let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search titles"));
            let searched = cx.subscribe_in(&search, window, |this, search, event, _, cx| {
                if let InputEvent::Change = event
                    && let Some(screen) = &mut this.docs
                {
                    screen.query = search.read(cx).value().trim().to_lowercase();
                    cx.notify();
                }
            });
            let screen = Screen {
                focus: cx.focus_handle(),
                walk: Walk::new(),
                search,
                query: String::new(),
                grid: false,
                views: [(); 2].map(|()| cx.focus_handle().tab_stop(true)),
                sort: (Column::Added, true),
                upload: cx.focus_handle().tab_stop(true),
                _search: searched,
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

    /// J and K: the next or previous document of the list.
    pub(super) fn step_docs(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.selected else {
            return;
        };
        let order: Vec<_> = self.shown_docs(project).iter().map(|doc| doc.id).collect();
        if let Some(screen) = self.docs.as_mut().filter(|screen| !screen.grid) {
            screen.walk.step(&order, delta, window, cx);
        }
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

    fn remove_doc(id: AttachmentId, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let question = Question {
            title: format!("Delete {name}?"),
            text: "It leaves the project’s documents for everyone.".to_owned(),
            verb: "Delete",
            icon: Icon::Trash,
        };
        let done = format!("Deleted {name}.");
        let op = Op::ArchiveAttachment { id, archived: true };
        let yes = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            if let Some(step) = this.edit(vec![op], cx) {
                this.show_undo(done, step, cx);
            }
        };
        confirm::ask(question, yes, window, cx);
    }

    /// Every document of the project, newest first.
    fn project_docs(&self, project: ProjectId) -> Vec<Doc> {
        let model = self.engine.model();
        let slots = avatar_slots(&model);
        model
            .documents(project)
            .into_iter()
            .map(|file| {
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
                    size: size_text(file.size),
                    owner: model.member(file.uploader).map(|member| Person {
                        user: member.user,
                        name: member.name.clone(),
                        slot: slots.get(&member.user).copied(),
                    }),
                    added_ms: file.created_ms,
                }
            })
            .collect()
    }

    /// The documents the search lets through, as sorted.
    fn shown_docs(&self, project: ProjectId) -> Vec<Doc> {
        let mut docs = self.project_docs(project);
        if let Some(screen) = &self.docs {
            docs.retain(|doc| doc.name.to_lowercase().contains(&screen.query));
            let (column, down) = screen.sort;
            docs.sort_by(|a, b| {
                let order = a.by(b, column);
                if down { order.reverse() } else { order }
            });
        }
        docs
    }
}

/// The Docs page in place of the issues, when open.
pub(super) fn render(
    this: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    this.docs.as_ref()?;
    let p = theme::palette(cx);
    let page = tokens::page(p.mode);
    let project = this.selected?;
    let may = this.may_edit_docs(project);
    let all = this.project_docs(project);
    let shown = this.shown_docs(project);
    let width = this.page_width(window) - 56.;
    let header = zone("docs-header", &p, |p| {
        header(this, project, all.len(), p, cx)
    });
    let toolbar = zone("docs-toolbar", &p, |p| toolbar(this, may, window, p, cx));
    let screen = this.docs.as_ref()?;
    let recent = !screen.grid && screen.query.is_empty() && !all.is_empty();
    let body = if all.is_empty() {
        empty(may, &page).into_any_element()
    } else if shown.is_empty() {
        let none = kit::nothing("No documents found", "Try a shorter search.", &page);
        kit::card(&page).child(none).into_any_element()
    } else if screen.grid {
        let grid = zone("docs-grid", &p, |_| grid(&shown, (width, may), cx));
        rise("docs-grid-in", grid, 0).into_any_element()
    } else {
        let sort = screen.sort;
        let list = zone("docs-list", &p, |p| list(shown, (sort, width, may), p, cx));
        rise("docs-list-in", list, 40).into_any_element()
    };
    let recent = recent.then(|| {
        let newest = &all[..all.len().min(RECENT)];
        recently_added(newest, (width, may), &p, cx)
    });
    let screen = this.docs.as_ref()?;
    let (accent, hover) = (page.acc, page.drop_bg);
    Some(
        div()
            .id("docs")
            .key_context("Docs")
            .track_focus(&screen.focus)
            .role(Role::Region)
            .aria_label("Documents")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .track_scroll(&screen.walk.scroll)
            // Files dragged in from Explorer light the page up and upload where they land.
            .drag_over::<ExternalPaths>(move |style, _, _, _| {
                style.border_color(accent).bg(hover)
            })
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| this.drop_docs(paths, cx)))
            .child(
                div()
                    .pt(px(22.))
                    .px(px(28.))
                    .pb(px(40.))
                    .flex()
                    .flex_col()
                    .gap(px(18.))
                    .child(header)
                    .child(toolbar)
                    .children(recent)
                    .child(body),
            )
            .into_any_element(),
    )
}

/// Breadcrumb, title and count, and the team.
fn header(
    this: &mut Workspace,
    project: ProjectId,
    count: usize,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let stack = team::stack(this, project, "docs-team", p, cx);
    let name = this
        .engine
        .model()
        .project(project)
        .map_or_else(String::new, |row| row.name.clone());
    let count = match count {
        1 => "1 document".to_owned(),
        n => format!("{n} documents"),
    };
    div()
        .flex()
        .flex_wrap()
        .items_end()
        .gap_x(px(16.))
        .gap_y(px(12.))
        .child(
            div()
                .flex_1()
                .min_w(px(240.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(ui::breadcrumb(
                    "docs-crumbs",
                    [this.title.clone(), name.into()],
                    "Documents",
                    &page,
                ))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_x(px(10.))
                        .gap_y(px(8.))
                        .child(kit::title("docs-title", "Documents".to_owned(), &page))
                        .child(div().text_size(px(13.)).text_color(page.mu).child(count)),
                ),
        )
        .child(stack)
}

/// The search, List or Grid, and Upload for those who may.
fn toolbar(
    this: &Workspace,
    may: bool,
    window: &Window,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let Some(screen) = &this.docs else {
        return div();
    };
    let search = kit::search_field(
        ("docs-search", "Search titles"),
        (&screen.search, 230.),
        window,
        &page,
        cx,
    );
    let views = [
        (false, "docs-list-view", "List", Icon::List),
        (true, "docs-grid-view", "Grid", Icon::Project),
    ];
    let views = views
        .into_iter()
        .zip(&screen.views)
        .map(|((grid, id, name, icon), focus)| {
            let on = grid == screen.grid;
            segmented::tab(id.into(), name, on, focus, Size::Small, p.mode)
                .role(Role::Button)
                .aria_toggled(Toggled::from(on))
                .w(px(32.))
                .px_0()
                .rounded(px(8.))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(screen) = &mut this.docs {
                        screen.grid = grid;
                        cx.notify();
                    }
                }))
                .child(ui::icon(icon, 15., if on { page.tx } else { page.mu }))
        });
    let views = segmented::track("docs-views", "View", Size::Large, p.mode)
        .role(Role::Group)
        .children(views);
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_end()
        .gap(px(10.))
        .child(search)
        .child(views)
        .when(may, |bar| {
            bar.child(
                ui::primary("docs-upload", "Upload", &screen.upload, p)
                    .tooltip("Upload documents, or drop files on this page")
                    .on_click(cx.listener(|this, _, window, cx| this.upload_docs(window, cx)))
                    .child(ui::icon(Icon::Upload, 14., page.onpri))
                    .child(ui::words("Upload")),
            )
        })
}

/// No documents: one sentence, and where to drop them.
fn empty(may: bool, page: &tokens::PageColors) -> Div {
    let hint = if may {
        "Upload the architecture, SRS or any file the team needs, or drop files here."
    } else {
        "Members who edit this project's issues add them."
    };
    kit::card(page).child(kit::nothing("No documents yet", hint, page))
}

/// The newest documents as cards.
fn recently_added(
    docs: &[Doc],
    look: (f32, bool),
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let section = zone("docs-recent", p, |p| {
        div()
            .id("docs-recent")
            .role(Role::Group)
            .aria_label("Recently added")
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tokens::page(p.mode).tx3)
                    .child("Recently added"),
            )
            .child(cards(docs, look, p, cx))
    });
    rise("docs-recent-in", section, 0).into_any_element()
}

/// How many `minmax(230px, 1fr)` columns fit, 14 px apart.
fn across(width: f32) -> u16 {
    (1..=64)
        .rev()
        .find(|n| f32::from(*n) * (CARD + GAP) - GAP <= width)
        .unwrap_or(1)
}

/// One row of cards.
fn cards(docs: &[Doc], (width, may): (f32, bool), p: &Palette, cx: &mut Context<Workspace>) -> Div {
    div()
        .grid()
        .grid_cols(across(width))
        .gap(px(GAP))
        .children(docs.iter().map(|doc| card(doc, may, p, cx)))
}

/// Every document as a card, the rows in view drawn.
fn grid(docs: &[Doc], look: (f32, bool), cx: &mut Context<Workspace>) -> Stateful<Div> {
    let rows = Rows {
        items: docs
            .chunks(across(look.0).into())
            .map(<[Doc]>::to_vec)
            .collect(),
        height: CARD_HEIGHT + GAP,
        id: |row: &Vec<Doc>| row[0].id,
        walk: |this| this.docs.as_mut().map(|screen| &mut screen.walk),
    };
    let draw =
        move |_: &mut Workspace, row: &Vec<Doc>, line: &Line, cx: &mut Context<Workspace>| {
            cards(row, look, line.p, cx).into_any_element()
        };
    div()
        .id("doc-grid")
        .role(Role::List)
        .aria_label(format!("Documents, {}", docs.len()))
        .child(lines(rows, draw, cx))
}

/// Opens the document in the browser, by a signed link.
fn open(doc: &Doc, cx: &Context<Workspace>) -> impl Fn(&ClickEvent, &mut Window, &mut App) + use<> {
    let (id, name) = (doc.id, doc.name.clone());
    let workspace = cx.entity();
    move |_, window, cx| {
        cx.stop_propagation();
        workspace.update(cx, |this, cx| {
            this.open_attachment(id, name.clone(), window, cx);
        });
    }
}

/// Remove, seen while the pointer or the keyboard is on the document.
fn remove(
    doc: &Doc,
    (selector, focused): (&'static str, bool),
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let (id, name) = (doc.id, doc.name.clone());
    kit::on_hover(
        div().flex_none().child(
            glyph(selector.into(), "Delete".to_owned(), Icon::Trash, page).on_click(cx.listener(
                move |_, _, window, cx| {
                    cx.stop_propagation();
                    Workspace::remove_doc(id, &name, window, cx);
                },
            )),
        ),
        focused,
    )
}

/// The top of a card: the corner of a page with the name, kind and size on it.
fn preview(doc: &Doc, p: &Palette) -> Div {
    let page = tokens::page(p.mode);
    div()
        .h(px(104.))
        .pt(px(16.))
        .px(px(18.))
        .bg(page.soft)
        .rounded_t(px(13.))
        .border_b_1()
        .border_color(page.line)
        .overflow_hidden()
        .child(
            div()
                .h_full()
                .pt(px(12.))
                .px(px(14.))
                .rounded_t(px(8.))
                .bg(page.card)
                .border_t_1()
                .border_x_1()
                .border_color(page.b1)
                .shadow(ui::resting(p))
                .text_size(px(8.5))
                .line_height(relative(1.55))
                .text_color(page.mu)
                .child(
                    div()
                        .pb(px(3.))
                        .text_size(px(10.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(page.tx)
                        .truncate()
                        .child(doc.name.clone()),
                )
                .child(format!("{}, {}", doc.kind, doc.size)),
        )
}

/// A document as a card: a page with its name and kind, its name, and who added it when.
fn card(doc: &Doc, may: bool, p: &Palette, cx: &mut Context<Workspace>) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let (edge, lift) = (page.b4, ui::hovered(p));
    let title = div()
        .id("doc-title")
        .role(Role::Button)
        .aria_label(SharedString::from(format!("Open {}", doc.name)))
        .tab_index(0)
        .flex_1()
        .min_w_0()
        .truncate()
        .rounded(px(4.))
        .border_1()
        .border_color(transparent_black())
        .focus_visible(|title| title.border_color(tokens::FOCUS_RING))
        .text_size(px(13.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(page.tx)
        .cursor_pointer()
        .on_click(open(doc, cx))
        .child(doc.name.clone());
    let foot = div()
        .pt(px(12.))
        .pr(px(10.))
        .pb(px(11.))
        .pl(px(14.))
        .flex()
        .flex_col()
        .gap(px(5.))
        .child(
            div()
                .min_h(px(28.))
                .flex()
                .items_center()
                .gap(px(6.))
                .child(title)
                .when(may, |line| {
                    line.child(remove(doc, ("doc-card-remove", false), &page, cx))
                }),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(7.))
                .text_size(px(12.))
                .text_color(page.mu)
                .child(kit::face(doc.owner.as_ref(), 18., 7.5, p))
                .child(format!("{} \u{b7} {}", doc.kind, doc.added())),
        );
    let selector = format!("doc-card-{}", doc.name);
    div()
        .id(SharedString::from(format!("doc-card-{}", doc.id)))
        .debug_selector(move || selector.clone())
        .group("task-row")
        .role(Role::ListItem)
        .aria_label(doc.name.clone())
        .h(px(CARD_HEIGHT))
        .min_w_0()
        .rounded(px(14.))
        .border_1()
        .border_color(page.b2)
        .bg(page.card)
        .flex()
        .flex_col()
        .hover(move |card| card.border_color(edge).shadow(lift.clone()))
        .child(preview(doc, p))
        .child(foot)
}

/// The cells of a line, as wide as their columns; Type and Owner leave a narrow page.
fn cells(line: Stateful<Div>, width: f32, cells: [Div; 4]) -> Stateful<Div> {
    let wide = width > 664.;
    let last = COLUMNS.len() - 1;
    let shown = |column: Column| wide || matches!(column, Column::Name | Column::Added);
    let all: f32 = COLUMNS
        .iter()
        .filter(|(column, ..)| shown(*column))
        .map(|(.., share)| share)
        .sum();
    line.children(
        cells
            .into_iter()
            .zip(COLUMNS)
            .enumerate()
            .filter(|(_, (_, (column, ..)))| shown(*column))
            .map(|(at, (cell, (.., share)))| {
                cell.w(relative(share / all))
                    .flex_none()
                    .pl(px(if at == 0 { 16. } else { 10. }))
                    .pr(px(if at == last { 16. } else { 10. }))
            }),
    )
}

/// The documents as a table whose headings sort it.
fn list(
    docs: Vec<Doc>,
    (sort, width, may): ((Column, bool), f32, bool),
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let count = docs.len();
    let heads =
        COLUMNS.map(|(column, name, _)| div().flex().child(heading(column, name, sort, &page, cx)));
    let head = div().id("docs-head").h(px(38.)).flex().items_center();
    let rows = lines(
        Rows {
            items: docs,
            height: 46.,
            id: |doc: &Doc| doc.id,
            walk: |this| this.docs.as_mut().map(|screen| &mut screen.walk),
        },
        move |_, doc, line, cx| row(doc, line, (width, may), cx),
        cx,
    );
    kit::card(&page)
        .id("doc-list")
        .role(Role::List)
        .aria_label(format!("Documents, {count}"))
        .overflow_hidden()
        .child(cells(head, width, heads))
        .child(rows)
        .children(ui::corners(14., page.b1, page.bg))
}

/// A column's name; pressing it sorts by it, pressing it again turns the order.
fn heading(
    column: Column,
    name: &'static str,
    (by, down): (Column, bool),
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let on = by == column;
    let label = match (on, down) {
        (false, _) => format!("Sort by {name}"),
        (true, true) => format!("{name}, sorted high to low"),
        (true, false) => format!("{name}, sorted low to high"),
    };
    let tx = page.tx;
    div()
        .id(name)
        .debug_selector(move || format!("docs-sort-{name}"))
        .role(Role::Button)
        .aria_label(label)
        .tab_index(0)
        .h(px(26.))
        .flex()
        .items_center()
        .gap(px(5.))
        .rounded(px(6.))
        .border_1()
        .border_color(transparent_black())
        .focus_visible(|head| head.border_color(tokens::FOCUS_RING))
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(if on { page.tx } else { page.mu })
        .cursor_pointer()
        .hover(move |head| head.text_color(tx))
        .on_click(cx.listener(move |this, _, _, cx| {
            if let Some(screen) = &mut this.docs {
                // Names and people read from A; dates from the newest.
                screen.sort = (column, if on { !down } else { column == Column::Added });
                cx.notify();
            }
        }))
        .child(name)
        .when(on, |head| {
            let arrow = if down {
                Icon::ToBacklog
            } else {
                Icon::ToSprint
            };
            head.child(ui::icon(arrow, 11., page.tx))
        })
}

/// One document: its tile, name, kind, who added it and when. Its size is in the tooltip.
fn row(
    doc: &Doc,
    line: &Line,
    (width, may): (f32, bool),
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(line.p.mode);
    let added = doc.added();
    let label = format!(
        "{}, {} \u{b7} {} \u{b7} {added}",
        doc.name,
        doc.size,
        doc.owner_name()
    );
    let name = div()
        .flex()
        .items_center()
        .gap(px(11.))
        .child(
            div()
                .size(px(30.))
                .flex_none()
                .rounded(px(9.))
                .bg(page.info_bg)
                .flex()
                .items_center()
                .justify_center()
                .child(ui::icon(Icon::Doc, 15., page.info_fg)),
        )
        .child(
            div()
                .debug_selector(|| "doc-open".to_owned())
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(13.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(page.tx)
                .child(doc.name.clone()),
        )
        .when(may, |name| {
            name.child(remove(doc, ("doc-remove", line.focused), &page, cx))
        });
    let owner = div()
        .flex()
        .items_center()
        .gap(px(8.))
        .text_color(page.tx2)
        .child(kit::face(doc.owner.as_ref(), 22., 9., line.p))
        .child(
            div()
                .min_w_0()
                .truncate()
                .child(doc.owner_name().to_owned()),
        );
    let size = SharedString::from(doc.size.clone());
    let base = kit::row(
        format!("doc-{}", doc.id).into(),
        (Role::ListItem, label),
        line,
        (0., false),
    )
    .h(px(46.))
    .gap_0()
    .text_size(px(13.))
    .tooltip(move |window, cx| Tooltip::new(size.clone()).build(window, cx))
    .on_click(open(doc, cx));
    let cell = |text: SharedString| div().text_color(page.tx3).truncate().child(text);
    cells(
        base,
        width,
        [name, cell(doc.kind.clone()), owner, cell(added.into())],
    )
    .into_any_element()
}
