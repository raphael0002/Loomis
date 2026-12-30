//! The folders and documents of the page as in Explorer: details whose headings sort them and are
//! dragged wider, or large icons.
use crate::ui::Clickable as _;
use std::rc::Rc;

use gpui_kit::{
    AnyElement, Div, DragMoveEvent, FontWeight, Role, ScrollHandle, SharedString, Stateful,
    Toggled, Window, div, point, prelude::*, relative, transparent_black,
};

use super::{
    super::{
        Workspace,
        files::{On, art_or_tile, keys_on, more_on, tile},
        list::tick_box,
        sprints::{
            kit,
            lines::{Line, Rows, lines},
        },
    },
    COLUMNS, Column, Entry, Place, Thing,
    act::{Held, takes_drops},
    name,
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

/// The narrowest icon with its name, and the space between two.
const TILE: f32 = 124.;
const GAP: f32 = 6.;
const TILE_HEIGHT: f32 = 152.;
/// A line of the details.
const ROW: f32 = 36.;
const ROW_OF_TILES: f32 = TILE_HEIGHT + GAP;
/// Type, Owner and Size leave a list narrower than this.
const WIDE: f32 = 640.;
/// The least share of the width a column is dragged to.
const LEAST: f32 = 0.06;
/// The boxes to tick, before the columns.
const BOXES: f32 = 34.;

/// What the rows are drawn with besides themselves.
#[derive(Clone, Copy)]
struct Shown {
    may: bool,
    trash: bool,
    width: f32,
    /// What each column has of the width.
    shares: [f32; COLUMNS.len()],
}

/// The right edge of the column of this number, while it is dragged.
struct Edge(usize);

impl Render for Edge {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// `shares` once the right edge of column `at` lies at `to` of the width of the columns `seen`.
/// The column after it gives or takes the room.
fn widened(
    mut shares: [f32; COLUMNS.len()],
    seen: &[usize],
    at: usize,
    to: f32,
) -> [f32; COLUMNS.len()] {
    let Some(place) = seen.iter().position(|column| *column == at) else {
        return shares;
    };
    let Some(&next) = seen.get(place + 1) else {
        return shares;
    };
    let all: f32 = seen.iter().map(|column| shares[*column]).sum();
    let before: f32 = seen[..place].iter().map(|column| shares[*column]).sum();
    let both = shares[at] + shares[next];
    if both > 2. * LEAST {
        shares[at] = (to * all - before).clamp(LEAST, both - LEAST);
        shares[next] = both - shares[at];
    }
    shares
}

/// The columns a list this wide has.
fn seen(width: f32) -> Vec<usize> {
    let wide = width > WIDE;
    let columns = COLUMNS.iter().enumerate();
    columns
        .filter(|(_, (column, ..))| wide || matches!(column, Column::Name | Column::Added))
        .map(|(at, _)| at)
        .collect()
}

/// A folder as Explorer draws it: its back with the tab, and its front.
pub(super) fn folder(width: f32) -> Div {
    let [back, front] = tokens::FOLDER;
    let height = width * 0.78;
    let part = |top: f32, tall: f32, ink| {
        div()
            .absolute()
            .left_0()
            .top(px(height * top))
            .h(px(height * tall))
            .rounded(px((width * 0.07).max(1.5)))
            .bg(ink)
    };
    div()
        .relative()
        .flex_none()
        .w(px(width))
        .h(px(height))
        .child(part(0., 0.5, back).w(px(width * 0.46)))
        .child(part(0.13, 0.8, back).w_full())
        .child(part(0.28, 0.72, front).w_full())
}

/// The details, the icons, or why there is nothing.
pub(super) fn body(
    this: &mut Workspace,
    entries: Vec<Rc<Entry>>,
    (filled, may, width): (bool, bool, f32),
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(p.mode);
    let Some(screen) = &mut this.docs else {
        return div().into_any_element();
    };
    let trash = screen.place == Place::Trash;
    let shown = Shown {
        may,
        trash,
        width,
        shares: screen.shares,
    };
    screen.across = across(width).into();
    if entries.is_empty() {
        let (head, hint) = match (screen.searches(), trash, filled) {
            (true, ..) if screen.has_inside() => ("Looking inside files", "One moment."),
            (true, ..) => (
                "No documents found",
                "Try a shorter search, or take a filter away.",
            ),
            (_, true, _) => (
                "The trash is empty",
                "Files and folders deleted here can be brought back from it.",
            ),
            _ if screen.place == Place::Recent => (
                "Nothing was added yet",
                "The newest documents of all folders show here.",
            ),
            (_, _, true) => (
                "This folder is empty",
                if may {
                    "Drop files or folders here, or press Upload."
                } else {
                    "Nothing was put in it yet."
                },
            ),
            _ if may => (
                "No documents yet",
                "Keep the specs, contracts and designs the team needs in one place. Drop files or \
                 whole folders here, or press Upload.",
            ),
            _ => (
                "No documents yet",
                "Members who edit this project's tasks add them.",
            ),
        };
        return kit::nothing(head, hint, &page).into_any_element();
    }
    if screen.look.grid {
        grid(&entries, shown, cx).into_any_element()
    } else {
        list(entries, shown, cx).into_any_element()
    }
}

/// How many icons fit beside each other.
fn across(width: f32) -> u16 {
    (1..=64)
        .rev()
        .find(|n| f32::from(*n) * (TILE + GAP) - GAP <= width)
        .unwrap_or(1)
}

/// Scrolls so that the large icon of this number is in view.
pub(super) fn reveal(scroll: &ScrollHandle, at: usize, across: usize) {
    let row = at / across.max(1);
    let (top, view) = (px(ROW_OF_TILES) * row, scroll.bounds().size.height);
    let offset = scroll.offset();
    let y = offset
        .y
        .max(-top)
        .min(view - top - px(ROW_OF_TILES + 16.))
        .min(px(0.));
    scroll.set_offset(point(offset.x, y));
}

/// Everything as large icons, the rows in view drawn.
fn grid(entries: &[Rc<Entry>], shown: Shown, cx: &mut Context<Workspace>) -> Stateful<Div> {
    let across = across(shown.width);
    let rows = Rows {
        items: entries
            .chunks(across.into())
            .map(<[Rc<Entry>]>::to_vec)
            .collect(),
        height: ROW_OF_TILES,
        id: |row: &Vec<Rc<Entry>>| row[0].thing,
        walk: |this| this.docs.as_mut().map(|screen| &mut screen.walk),
    };
    let draw = move |this: &mut Workspace,
                     row: &Vec<Rc<Entry>>,
                     line: &Line,
                     cx: &mut Context<Workspace>| {
        div()
            .w_full()
            .grid()
            .grid_cols(across)
            .gap(px(GAP))
            .children(row.iter().map(|entry| icon(this, entry, shown, line.p, cx)))
            .into_any_element()
    };
    div()
        .id("doc-grid")
        .role(Role::List)
        .aria_label(format!("Documents, {}", entries.len()))
        .child(lines(rows, draw, cx))
}

/// What the menu and the keys of a row work on.
fn on(entry: &Entry) -> On {
    match (&entry.item, entry.thing) {
        (Some(item), _) => On::File(item.clone()),
        (None, Thing::Folder(id)) => On::Folder(id),
        (None, Thing::File(_)) => On::Many(vec![entry.thing]),
    }
}

/// The row of `entry` can be dragged, and a folder takes what is dropped on it.
fn moves(
    this: &Workspace,
    row: Stateful<Div>,
    entry: &Entry,
    shown: Shown,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    if !shown.may || shown.trash {
        return row;
    }
    let held = Held {
        things: this.docs_with(entry.thing),
        name: entry.name.clone(),
    };
    let row = row.on_drag(held, |held, _, _, cx| cx.new(|_| held.clone()));
    match entry.thing {
        Thing::Folder(id) => takes_drops(row, Some(id), true, page, cx),
        Thing::File(_) => row,
    }
}

/// A small picture of a file or its kind, or a folder.
fn mark(
    this: &mut Workspace,
    entry: &Entry,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    match &entry.item {
        Some(item) => tile(this, item, (24., 6.), page, cx),
        None => div()
            .w(px(24.))
            .flex_none()
            .flex()
            .justify_center()
            .child(folder(21.)),
    }
}

/// Things that are cut are pale until they are pasted.
fn is_cut(this: &Workspace, thing: Thing) -> bool {
    let cut = this.docs.as_ref().and_then(|screen| screen.cut.as_ref());
    cut.is_some_and(|(_, things)| things.contains(&thing))
}

/// The box that picks a row, seen while the pointer or the keyboard is on it.
fn check(
    entry: &Entry,
    picked: bool,
    focused: bool,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let thing = entry.thing;
    let selector = format!("doc-check-{}", entry.name);
    div()
        .id("doc-check")
        .debug_selector(move || selector)
        .role(Role::CheckBox)
        .aria_label(format!("Select {}", entry.name))
        .aria_toggled(Toggled::from(picked))
        .flex_none()
        .size(px(28.))
        .flex()
        .items_center()
        .justify_center()
        .clickable()
        .when(!picked && !focused, |check| {
            check
                .opacity(0.)
                .group_hover("task-row", |check| check.opacity(1.))
        })
        .on_click(cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            this.toggle_doc(thing, cx);
        }))
        .child(tick_box(Toggled::from(picked), page))
}

fn is_picked(this: &Workspace, thing: Thing) -> bool {
    let screen = this.docs.as_ref();
    screen.is_some_and(|screen| screen.walk.picked.contains(&thing))
}

/// A large icon with its name under it.
fn icon(
    this: &mut Workspace,
    entry: &Entry,
    shown: Shown,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let (thing, picked) = (entry.thing, is_picked(this, entry.thing));
    let art = match &entry.item {
        Some(item) => div()
            .w(px(100.))
            .rounded(px(6.))
            .overflow_hidden()
            .border_1()
            .border_color(page.b1)
            .child(art_or_tile(this, item, (80., 5.), &page, cx)),
        None => folder(92.),
    };
    let label = match (&entry.within, &entry.item) {
        (Some(path), _) if !path.is_empty() => format!("{}, in {path}", entry.name),
        (_, Some(_)) => format!("{}, {}, {}", entry.name, entry.kind, entry.size_text()),
        (_, None) => format!("Folder {}, {}", entry.name, entry.size_text()),
    };
    let title = match name::field(this, thing, &page) {
        Some(field) => div().w_full().flex().child(field),
        None => div()
            .w_full()
            .debug_selector({
                let name = entry.name.clone();
                move || format!("doc-open-{name}")
            })
            .text_size(px(12.5))
            .line_height(px(17.))
            .text_center()
            .text_color(page.tx)
            .line_clamp(2)
            .text_ellipsis()
            .child(entry.name.clone()),
    };
    let focus = (this.docs.as_mut()).map(|screen| screen.walk.focus(thing, cx));
    let selector = format!("doc-card-{}", entry.name);
    let (hov, is_cut) = (page.hov, self::is_cut(this, thing));
    let corner = || div().absolute().top(px(4.));
    let icon = div()
        .id(SharedString::from(format!("doc-card-{}", id_of(thing))))
        .debug_selector(move || selector.clone())
        .group("task-row")
        .role(Role::ListItem)
        .aria_label(label)
        .aria_selected(picked)
        .when_some(focus.as_ref(), InteractiveElement::track_focus)
        .h(px(TILE_HEIGHT))
        .min_w_0()
        .p(px(8.))
        .rounded(px(6.))
        .border_1()
        .border_color(if picked {
            page.acc
        } else {
            transparent_black().into()
        })
        .when(picked, |icon| icon.bg(page.row_sel))
        .when(is_cut, |icon| icon.opacity(0.5))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(8.))
        .clickable()
        .when(!picked, |icon| icon.hover(move |icon| icon.bg(hov)))
        .focus_visible(|icon| icon.border_color(tokens::FOCUS_RING))
        .on_click(cx.listener(move |this, event, window, cx| {
            cx.stop_propagation();
            this.press_doc(thing, event, window, cx);
        }))
        .child(
            div()
                .h(px(84.))
                .flex_none()
                .flex()
                .items_end()
                .justify_center()
                .child(art),
        )
        .child(title)
        .child(
            corner()
                .left(px(4.))
                .child(check(entry, picked, false, &page, cx)),
        )
        .child(corner().right(px(4.)).child(kit::on_hover(
            div().child(more_on(on(entry), &entry.name, &page, cx)),
            picked,
        )));
    let icon = moves(this, icon, entry, shown, &page, cx);
    keys_on(icon, on(entry), cx)
}

fn id_of(thing: Thing) -> String {
    match thing {
        Thing::Folder(id) => id.to_string(),
        Thing::File(id) => id.to_string(),
    }
}

/// The cells of a line, as wide as their columns; some leave a narrow list.
fn cells(line: Stateful<Div>, shown: Shown, cells: [Div; COLUMNS.len()]) -> Stateful<Div> {
    let seen = seen(shown.width);
    let all: f32 = seen.iter().map(|column| shown.shares[*column]).sum();
    let cells = cells.into_iter().enumerate();
    let cells = cells.filter(|(at, _)| seen.contains(at)).map(|(at, cell)| {
        cell.w(relative(shown.shares[at] / all))
            .flex_none()
            .pl(px(if at == 0 { 0. } else { 10. }))
            .pr(px(10.))
    });
    let row = div().flex_1().min_w_0().h_full().flex().items_center();
    line.child(row.children(cells))
}

/// The headings, which stay while the rows scroll under them.
pub(super) fn head(
    this: &Workspace,
    width: f32,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<Stateful<Div>> {
    let page = tokens::page(p.mode);
    let screen = this.docs.as_ref().filter(|screen| !screen.look.grid)?;
    let (sort, shares) = (screen.look.sort, screen.shares);
    let columns = seen(width);
    let last = columns.last().copied();
    let mut at = 0..;
    let heads = COLUMNS.map(|(column, name, _)| {
        let at = at.next().unwrap_or_default();
        let hov = page.b3;
        let line = div().w(px(1.)).h(px(16.)).bg(page.b2);
        let edge = (Some(at) != last).then(|| {
            div()
                .id(("docs-edge", at))
                .debug_selector(move || format!("docs-edge-{name}"))
                .group("docs-edge")
                .absolute()
                .right_0()
                .top_0()
                .w(px(9.))
                .h_full()
                .flex()
                .items_center()
                .justify_end()
                .cursor_col_resize()
                .on_drag(Edge(at), |edge, _, _, cx| cx.new(|_| Edge(edge.0)))
                .child(line.group_hover("docs-edge", move |line| line.bg(hov)))
        });
        div()
            .relative()
            .h_full()
            .flex()
            .items_center()
            .child(heading(column, name, sort, &page, cx))
            .children(edge)
    });
    let shown = Shown {
        may: false,
        trash: false,
        width,
        shares,
    };
    let boxes = BOXES + 6.;
    let head = div()
        .id("docs-head")
        .flex_none()
        .h(px(34.))
        .px(px(8.))
        .flex()
        .items_center()
        .border_b_1()
        .border_color(page.line)
        .on_drag_move(
            cx.listener(move |this, event: &DragMoveEvent<Edge>, _, cx| {
                let (at, room) = (event.drag(cx).0, event.bounds);
                let left = room.left() + px(boxes + 8.);
                let to = (event.event.position.x - left) / (room.right() - px(8.) - left);
                if let Some(screen) = &mut this.docs {
                    screen.shares = widened(screen.shares, &columns, at, to);
                    cx.notify();
                }
            }),
        )
        .child(div().flex_none().w(px(boxes)));
    Some(cells(head, shown, heads))
}

/// The folders and documents as a table.
fn list(entries: Vec<Rc<Entry>>, shown: Shown, cx: &mut Context<Workspace>) -> Stateful<Div> {
    let count = entries.len();
    let rows = lines(
        Rows {
            items: entries,
            height: ROW,
            id: |entry: &Rc<Entry>| entry.thing,
            walk: |this| this.docs.as_mut().map(|screen| &mut screen.walk),
        },
        move |this, entry, line, cx| row(this, entry, line, shown, cx),
        cx,
    );
    div()
        .id("doc-list")
        .role(Role::List)
        .aria_label(format!("Documents, {count}"))
        .child(rows)
}

/// A column's name; pressing it sorts by it, pressing it again turns the order.
fn heading(
    column: Column,
    name: &'static str,
    (by, down): (Column, bool),
    page: &PageColors,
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
        .clickable()
        .hover(move |head| head.text_color(tx))
        .on_click(cx.listener(move |this, _, _, cx| this.sort_docs(column, cx)))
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

/// The name of a row, with the folder it lies in where things of several are listed.
fn name_cell(this: &Workspace, entry: &Entry, page: &PageColors) -> Stateful<Div> {
    if let Some(field) = name::field(this, entry.thing, page) {
        return field;
    }
    let path = entry.within.as_ref().filter(|path| !path.is_empty());
    div()
        .id("doc-open")
        .debug_selector({
            let name = entry.name.clone();
            move || format!("doc-open-{name}")
        })
        .flex_1()
        .min_w_0()
        .flex()
        .items_baseline()
        .gap(px(9.))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_color(page.tx)
                .child(entry.name.clone()),
        )
        .children(path.map(|path| {
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(11.5))
                .text_color(page.mu)
                .child(path.clone())
        }))
}

/// One folder or document: its box, tile, name, kind, who added it, its size and when it came.
fn row(
    this: &mut Workspace,
    entry: &Entry,
    line: &Line,
    shown: Shown,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(line.p.mode);
    let (thing, picked) = (entry.thing, is_picked(this, entry.thing));
    let (added, size) = (entry.added(), entry.size_text());
    let label = match &entry.item {
        Some(_) => format!(
            "{}, {size} \u{b7} {} \u{b7} {added}",
            entry.name,
            entry.owner_name()
        ),
        None => format!("Folder {}, {size}", entry.name),
    };
    let more = more_on(on(entry), &entry.name, &page, cx);
    let name = div()
        .flex()
        .items_center()
        .gap(px(9.))
        .child(mark(this, entry, &page, cx))
        .child(name_cell(this, entry, &page))
        .child(kit::on_hover(
            div().flex_none().child(more),
            line.focused || picked,
        ));
    let owner = div()
        .flex()
        .items_center()
        .gap(px(8.))
        .text_color(page.tx2)
        .when(entry.item.is_some(), |cell| {
            cell.child(kit::face(entry.owner.as_ref(), 20., line.p))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .child(entry.owner_name().to_owned()),
                )
        });
    let selector = format!("doc-card-{}", entry.name);
    let base = kit::row(
        format!("doc-{}", id_of(thing)).into(),
        (Role::ListItem, label),
        line,
        (0., picked),
    )
    .debug_selector(move || selector)
    .aria_selected(picked)
    .h(px(ROW))
    .gap_0()
    .rounded(px(5.))
    .border_color(transparent_black())
    .when(is_cut(this, thing), |row| row.opacity(0.5))
    .text_size(px(13.))
    .on_click(cx.listener(move |this, event, window, cx| {
        cx.stop_propagation();
        this.press_doc(thing, event, window, cx);
    }))
    .child(div().flex_none().w(px(BOXES + 6.)).pl(px(8.)).child(check(
        entry,
        picked,
        line.focused,
        &page,
        cx,
    )));
    let base = moves(this, base, entry, shown, &page, cx);
    let base = keys_on(base, on(entry), cx);
    let cell = |text: SharedString| div().text_color(page.tx3).truncate().child(text);
    let texts = [
        name,
        cell(entry.kind.clone()),
        owner,
        cell(size.into()),
        cell(added.into()),
    ];
    cells(base, shown, texts).into_any_element()
}

#[cfg(test)]
mod tests;
