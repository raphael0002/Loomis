//! The folders and documents of the page, as a list whose headings sort it or as cards.
use crate::ui::Clickable as _;
use std::rc::Rc;

use domain::ProjectId;
use gpui_kit::{
    AnyElement, Div, FontWeight, Role, SharedString, Stateful, Toggled, div, prelude::*, relative,
    transparent_black,
};

use super::{
    super::{
        Workspace,
        files::{On, art_or_tile, keys_on, more_on, tile},
        list::tick_box,
        sprints::{
            kit,
            lines::{Line, Rows, lines},
            rise,
        },
    },
    COLUMNS, Column, Entry, Place, Thing,
    act::{Held, takes_drops},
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

/// The narrowest card and the space between two.
const CARD: f32 = 210.;
const GAP: f32 = 14.;
const CARD_HEIGHT: f32 = 180.;
/// Type, Owner and Size leave a list narrower than this.
const WIDE: f32 = 640.;
/// How many documents Recently added shows, in one row.
const RECENT: u16 = 4;
/// The boxes to tick, before the columns.
const BOXES: f32 = 34.;

/// What the rows are drawn with besides themselves.
#[derive(Clone, Copy)]
struct Shown {
    may: bool,
    trash: bool,
    width: f32,
}

/// The list, the cards, or why there is nothing.
pub(super) fn body(
    this: &mut Workspace,
    entries: Vec<Rc<Entry>>,
    (filled, may, width): (bool, bool, f32),
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(p.mode);
    let Some(screen) = &this.docs else {
        return div().into_any_element();
    };
    let trash = screen.place == Place::Trash;
    let shown = Shown { may, trash, width };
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
        return kit::card(&page)
            .child(kit::nothing(head, hint, &page))
            .into_any_element();
    }
    let sort = screen.look.sort;
    if screen.look.grid {
        rise("docs-grid-in", grid(&entries, shown, cx), 0).into_any_element()
    } else {
        rise("docs-list-in", list(entries, sort, shown, p, cx), 0).into_any_element()
    }
}

/// How many `minmax(210px, 1fr)` columns fit, 14 px apart.
fn across(width: f32) -> u16 {
    (1..=64)
        .rev()
        .find(|n| f32::from(*n) * (CARD + GAP) - GAP <= width)
        .unwrap_or(1)
}

/// The newest documents as cards, whichever folder they are in.
pub(super) fn recent(
    this: &mut Workspace,
    project: ProjectId,
    (may, width): (bool, f32),
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let columns = across(width).min(RECENT);
    let newest = this.newest_docs(project, columns.into());
    if newest.is_empty() {
        return None;
    }
    let shown = Shown {
        may,
        trash: false,
        width,
    };
    let cards: Vec<_> = (newest.iter())
        .map(|entry| card(this, entry, shown, p, cx))
        .collect();
    let section = div()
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
        .child(div().grid().grid_cols(columns).gap(px(GAP)).children(cards));
    Some(rise("docs-recent-in", section, 0).into_any_element())
}

/// Everything as cards, the rows in view drawn.
fn grid(entries: &[Rc<Entry>], shown: Shown, cx: &mut Context<Workspace>) -> Stateful<Div> {
    let across = across(shown.width);
    let rows = Rows {
        items: entries
            .chunks(across.into())
            .map(<[Rc<Entry>]>::to_vec)
            .collect(),
        height: CARD_HEIGHT + GAP,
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
            .children(row.iter().map(|entry| card(this, entry, shown, line.p, cx)))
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

/// A square with the picture of a file or its kind, or a folder's mark.
fn mark(
    this: &mut Workspace,
    entry: &Entry,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    match &entry.item {
        Some(item) => tile(this, item, (30., 9.), page, cx),
        None => div()
            .size(px(30.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(9.))
            .bg(page.soft)
            .child(ui::icon(Icon::Folder, 16., page.tx2)),
    }
}

/// The box that picks a row, faint until the pointer or the keyboard is on it.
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
                .opacity(0.55)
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

/// The upper part of a card: what the file looks like, or a folder.
fn top_of(
    this: &mut Workspace,
    entry: &Entry,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    match &entry.item {
        Some(item) => art_or_tile(this, item, (104., 13.), page, cx),
        None => div()
            .h(px(104.))
            .w_full()
            .flex_none()
            .rounded_t(px(13.))
            .bg(page.soft)
            .border_b_1()
            .border_color(page.line)
            .flex()
            .items_center()
            .justify_center()
            .child(ui::icon(Icon::Folder, 40., page.mu)),
    }
}

/// A card: a page with the name and kind, or a folder, its name, and who added it when.
fn card(
    this: &mut Workspace,
    entry: &Entry,
    shown: Shown,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let (thing, picked) = (entry.thing, is_picked(this, entry.thing));
    let art = top_of(this, entry, &page, cx);
    let (edge, lift) = (page.b4, ui::hovered(p));
    let title = div()
        .id("doc-title")
        .role(Role::Button)
        .aria_label(SharedString::from(format!("Open {}", entry.name)))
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
        .clickable()
        .on_click(cx.listener(move |this, event, window, cx| {
            cx.stop_propagation();
            this.press_doc(thing, event, window, cx);
        }))
        .child(entry.name.clone());
    let line = match (&entry.within, &entry.item) {
        (Some(path), _) if !path.is_empty() => path.clone(),
        (_, Some(_)) => format!("{} \u{b7} {}", entry.kind, entry.added()),
        (_, None) => entry.size_text(),
    };
    let owner = entry.item.as_ref();
    let foot = div()
        .pt(px(10.))
        .pr(px(8.))
        .pb(px(11.))
        .pl(px(8.))
        .flex()
        .flex_col()
        .gap(px(3.))
        .child(
            div()
                .min_h(px(28.))
                .flex()
                .items_center()
                .gap(px(4.))
                .child(
                    check(entry, picked, false, &page, cx)
                        .tab_index(0)
                        .rounded(px(6.))
                        .border_1()
                        .border_color(transparent_black())
                        .focus_visible(|check| check.border_color(tokens::FOCUS_RING)),
                )
                .child(title)
                .child(more_on(on(entry), &entry.name, &page, cx)),
        )
        .child(
            div()
                .pl(px(7.))
                .flex()
                .items_center()
                .gap(px(7.))
                .text_size(px(12.))
                .text_color(page.mu)
                .children(owner.map(|_| kit::face(entry.owner.as_ref(), 18., p)))
                .child(div().min_w_0().truncate().child(line)),
        );
    let selector = format!("doc-card-{}", entry.name);
    let card = div()
        .id(SharedString::from(format!("doc-card-{}", id_of(thing))))
        .debug_selector(move || selector.clone())
        .group("task-row")
        .role(Role::ListItem)
        .aria_label(entry.name.clone())
        .h(px(CARD_HEIGHT))
        .min_w_0()
        .rounded(px(14.))
        .border_1()
        .border_color(if picked { page.pri } else { page.b2 })
        .bg(if picked { page.row_sel } else { page.card })
        .flex()
        .flex_col()
        .clickable()
        .hover(move |card| card.border_color(edge).shadow(lift.clone()))
        .on_click(cx.listener(move |this, event, window, cx| {
            cx.stop_propagation();
            this.press_doc(thing, event, window, cx);
        }))
        .child(art)
        .child(foot);
    let card = moves(this, card, entry, shown, &page, cx);
    keys_on(card, on(entry), cx)
}

fn id_of(thing: Thing) -> String {
    match thing {
        Thing::Folder(id) => id.to_string(),
        Thing::File(id) => id.to_string(),
    }
}

/// The cells of a line, as wide as their columns; some leave a narrow list.
fn cells(line: Stateful<Div>, width: f32, cells: [Div; 5]) -> Stateful<Div> {
    let wide = width > WIDE;
    let last = COLUMNS.len() - 1;
    let shown = |column: Column| wide || matches!(column, Column::Name | Column::Added);
    let all: f32 = COLUMNS
        .iter()
        .filter(|(column, ..)| shown(*column))
        .map(|(.., share)| share)
        .sum();
    let cells = cells
        .into_iter()
        .zip(COLUMNS)
        .enumerate()
        .filter(|(_, (_, (column, ..)))| shown(*column))
        .map(|(at, (cell, (.., share)))| {
            cell.w(relative(share / all))
                .flex_none()
                .pl(px(if at == 0 { 0. } else { 10. }))
                .pr(px(if at == last { 16. } else { 10. }))
        });
    let row = div().flex_1().min_w_0().flex().items_center();
    line.child(row.children(cells))
}

/// The folders and documents as a table whose headings sort it.
fn list(
    entries: Vec<Rc<Entry>>,
    sort: (Column, bool),
    shown: Shown,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let count = entries.len();
    let heads =
        COLUMNS.map(|(column, name, _)| div().flex().child(heading(column, name, sort, &page, cx)));
    let head = div()
        .id("docs-head")
        .h(px(38.))
        .flex()
        .items_center()
        .child(div().flex_none().w(px(BOXES + 6.)));
    let rows = lines(
        Rows {
            items: entries,
            height: 46.,
            id: |entry: &Rc<Entry>| entry.thing,
            walk: |this| this.docs.as_mut().map(|screen| &mut screen.walk),
        },
        move |this, entry, line, cx| row(this, entry, line, shown, cx),
        cx,
    );
    kit::card(&page)
        .id("doc-list")
        .role(Role::List)
        .aria_label(format!("Documents, {count}"))
        .overflow_hidden()
        .child(cells(head, shown.width, heads))
        .child(rows)
        .children(ui::corners(14., page.b1, page.bg))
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
fn name_cell(entry: &Entry, page: &PageColors) -> Div {
    let path = entry.within.as_ref().filter(|path| !path.is_empty());
    div()
        .debug_selector(|| "doc-open".to_owned())
        .flex_1()
        .min_w_0()
        .child(
            div()
                .truncate()
                .text_size(px(13.5))
                .line_height(px(18.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(page.tx)
                .child(entry.name.clone()),
        )
        .children(path.map(|path| {
            div()
                .truncate()
                .text_size(px(11.5))
                .line_height(px(15.))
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
        .gap(px(11.))
        .child(mark(this, entry, &page, cx))
        .child(name_cell(entry, &page))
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
            cell.child(kit::face(entry.owner.as_ref(), 22., line.p))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .child(entry.owner_name().to_owned()),
                )
        });
    let base = kit::row(
        format!("doc-{}", id_of(thing)).into(),
        (Role::ListItem, label),
        line,
        (0., picked),
    )
    .aria_selected(picked)
    .h(px(46.))
    .gap_0()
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
    cells(base, shown.width, texts).into_any_element()
}
