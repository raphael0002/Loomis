//! The files of the workspace in one list: newest, largest, the trash, not sent, without a preview.
//! Filters narrow it down; ticked files are deleted, restored or erased together.
use crate::ui::Clickable as _;
use std::{collections::HashMap, time::Duration};

use client::Model;
use domain::{AttachmentId, FileKind, ProjectId, UserId};
use gpui_kit::{
    AnyElement, ClickEvent, Context, Div, Entity, FontWeight, Role, SharedString, Stateful,
    Toggled, Window,
    component::input::{Input, InputState},
    div,
    prelude::*,
};
use protocol::{FileEntry, FileListing, FileSort, ListedFiles, Op};

use super::{
    super::{
        super::{
            Workspace,
            chat::file_tile,
            confirm::{self, Question},
            files::{self, From, Item, place},
            list::tick_box,
            menu::{self, Side, Text},
            pager::{self, Listed},
            planning::{date_text, day_at, today},
            project_header::avatar_slots,
        },
        Open, WALK, ask, kit, menu_rows, with_menu,
    },
    Pick, Storage, card_head, files_text, kind_name, person, room,
};
use crate::{
    components::segmented::{self, Size},
    icons::Icon,
    scale::px,
    spots,
    theme::Palette,
    ui::{
        self,
        tokens::{self, PageColors},
    },
};

pub(super) const SORTS: [(FileSort, &str, &str); 5] = [
    (FileSort::Newest, "files-newest", "Newest"),
    (FileSort::Largest, "files-largest", "Largest"),
    (FileSort::Trash, "files-in-trash", "Trash"),
    (FileSort::Unsent, "files-unsent", "Not sent"),
    (FileSort::Failed, "files-failed", "No preview"),
];

const DAYS: [(Option<u16>, &str); 4] = [
    (None, "Any time"),
    (Some(7), "Last 7 days"),
    (Some(30), "Last 30 days"),
    (Some(365), "Last year"),
];

const PAGES: Listed = Listed {
    id: "files",
    rows: "files",
    turn: Workspace::turn_files,
};

/// The card with the list, for the page to scroll to.
pub(super) const SPOT: &str = "files-all";

/// The table's columns beside the name.
const PLACE: f32 = 190.;
const WHO: f32 = 150.;
const SIZE: f32 = 76.;
const WHEN: f32 = 110.;
const ENDS: f32 = 84.;

/// Whether `file` was moved to or out of the trash since the server listed it.
pub(super) fn moved(model: &Model, file: &FileEntry) -> bool {
    let row = model.attachment(file.id);
    row.is_some_and(|row| model.file_trashed(row) != file.archived_ms.is_some())
}

/// Whether `file` is in the trash with a folder: it comes back, or is erased, only with it.
fn with_folder(model: &Model, file: &FileEntry) -> bool {
    let row = model.attachment(file.id);
    file.archived_ms.is_some() && row.is_some_and(|row| !row.archived)
}

fn count_text(count: usize) -> String {
    files_text(u32::try_from(count).unwrap_or(u32::MAX))
}

impl Workspace {
    fn more_files(&mut self, cx: &mut Context<Self>) {
        let Some(storage) = self.storage() else {
            return;
        };
        let shown = storage.list.here().map_or(0, |list| list.files.len());
        if storage.more.is_some() || shown == 0 {
            return;
        }
        let mut asked = storage.asked.clone();
        asked.skip = u32::try_from(shown).unwrap_or(u32::MAX);
        let task = self.ask_once(
            "Loomis could not load more files.",
            async move |auth, token, workspace| auth.file_list(&token, workspace, &asked).await,
            |this, page: Option<ListedFiles>, _| {
                let Some(storage) = this.storage() else {
                    return;
                };
                storage.more = None;
                if let (Some(mut new), Some(list)) = (page, storage.list.here_mut()) {
                    // One that was added meanwhile pushes others onto the next page again.
                    new.files
                        .retain(|file| list.files.iter().all(|old| old.id != file.id));
                    list.files.append(&mut new.files);
                    list.more = new.more;
                }
            },
            cx,
        );
        if let Some(storage) = self.storage() {
            storage.more = Some(task);
        }
        cx.notify();
    }

    fn tick_file(&mut self, id: AttachmentId, cx: &mut Context<Self>) {
        if let Some(storage) = self.storage() {
            if !storage.chosen.remove(&id) {
                storage.chosen.insert(id);
            }
            cx.notify();
        }
    }

    /// Moves `ids` to the trash or back, with Undo.
    fn move_files(&mut self, ids: &[AttachmentId], archived: bool, cx: &mut Context<Self>) {
        let ops = ids.iter().map(|&id| Op::ArchiveAttachment { id, archived });
        if let Some(storage) = self.storage() {
            storage.chosen.clear();
        }
        if let Some(step) = self.edit(ops.collect(), cx) {
            let count = count_text(ids.len());
            let done = if archived {
                format!("Moved {count} to the trash.")
            } else {
                format!("Restored {count}.")
            };
            self.show_undo(done, step, cx);
        }
    }

    fn ask_trash_files(ids: Vec<AttachmentId>, window: &mut Window, cx: &mut Context<Self>) {
        let question = Question {
            title: format!("Delete {}?", count_text(ids.len())),
            text: "They move to the trash of their task or project, where they can be restored."
                .to_owned(),
            verb: "Delete",
            icon: Icon::Trash,
        };
        let yes = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            this.move_files(&ids, true, cx);
        };
        confirm::ask(question, yes, window, cx);
    }

    fn ask_erase_files(
        ids: Vec<AttachmentId>,
        bytes: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let count = count_text(ids.len());
        let question = Question {
            title: format!("Erase {count} for good?"),
            text: format!(
                "{} leave the server at once and nobody can bring them back.",
                room(bytes)
            ),
            verb: "Erase",
            icon: Icon::Trash,
        };
        let yes = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            if let Some(storage) = this.storage() {
                storage.chosen.clear();
                if let Some(list) = storage.list.here_mut() {
                    list.files.retain(|file| !ids.contains(&file.id));
                }
            }
            let ops = ids.into_iter().map(|id| Op::EraseAttachment { id });
            if this.send(ops.collect(), cx) {
                this.show_toast(format!("Erased {count}."), cx);
                this.ask_file_totals(super::SETTLED, cx);
                this.ask_file_list(super::SETTLED, cx);
            }
        };
        confirm::ask(question, yes, window, cx);
    }

    /// Opens what a file belongs to.
    fn go_to_file(&mut self, file: &FileEntry, window: &mut Window, cx: &mut Context<Self>) {
        match (file.issue, file.project, file.message) {
            (Some(issue), ..) => self.open_task(issue, window, cx),
            (None, Some(project), _) => {
                self.select_project(project, window, cx);
                self.open_docs(window, cx);
            }
            (None, None, Some(message)) => self.go_to_message(message, window, cx),
            (None, None, None) => {}
        }
    }
}

pub(super) fn render(
    this: &mut Workspace,
    width: f32,
    p: &Palette,
    page: &PageColors,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    // The columns need this much beside the name; else a file is two lines.
    let narrow = width < 820.;
    let retry = |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| {
        this.ask_file_list(Duration::ZERO, cx);
    };
    let storage = &this.people.as_ref()?.storage;
    let waiting = ask::waiting(
        &storage.list,
        ("files-listing", "the files"),
        page,
        retry,
        cx,
    );
    let (files, more) = {
        let model = this.engine.model();
        let list = storage.list.here();
        let files = list.map_or(&[][..], |list| &list.files).iter();
        let files: Vec<_> = files.filter(|file| !moved(&model, file)).cloned().collect();
        // An older server does not say how many there are.
        let more = list.is_some_and(|list| list.more && list.total.is_none());
        (files, more)
    };
    let total = storage.list.here().and_then(|list| list.total);
    let pages =
        total.and_then(|total| pager::foot(PAGES, (storage.paging, total), narrow, page, cx));
    let trash = storage.asked.list == FileSort::Trash;
    let chosen: Vec<&FileEntry> = (files.iter())
        .filter(|file| storage.chosen.contains(&file.id))
        .collect();
    let bar = (!chosen.is_empty()).then(|| chosen_bar(&chosen, trash, page, cx));
    let nothing = files.is_empty().then(|| empty(storage));
    let loading = storage.more.is_some();
    let tools = toolbar(this, width, p, page, window, cx)?;
    let body: AnyElement = if let Some(waiting) = waiting {
        waiting.into_any_element()
    } else if let Some((title, line)) = nothing {
        kit::nothing(title, line, page).into_any_element()
    } else {
        let slots = avatar_slots(&this.engine.model());
        let beside: Vec<Item> = files.iter().filter_map(Item::listed).collect();
        let rows: Vec<_> = (files.iter())
            .map(|file| row(this, file, &beside, (narrow, trash, &slots), p, page, cx))
            .collect();
        div()
            .id("files-list")
            .role(Role::List)
            .aria_label("All files")
            .children(rows)
            .into_any_element()
    };
    let more = more.then(|| {
        let press = |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| {
            this.more_files(cx);
        };
        let name = if loading { "Loading…" } else { "Show more" };
        div()
            .p(px(12.))
            .border_t_1()
            .border_color(page.b1)
            .child(kit::button("files-more", "Show more files", page, press, cx).child(name))
    });
    Some(
        kit::card(page)
            .relative()
            .child(spots::name(SPOT))
            .child(card_head("All files", page))
            .child(tools)
            .children(bar)
            .child(body)
            .children(more)
            .children(pages),
    )
}

fn empty(storage: &Storage) -> (&'static str, &'static str) {
    let asked = &storage.asked;
    let left = |list: &ListedFiles| list.total > u32::try_from(list.files.len()).ok();
    if storage.list.here().is_some_and(left) {
        // Those of this page have just gone.
        return ("One moment", "The other files are on their way.");
    }
    let plain = FileListing {
        list: asked.list,
        ..FileListing::default()
    };
    if *asked != plain {
        return ("Nothing found", "Try another word or fewer filters.");
    }
    match asked.list {
        FileSort::Trash => (
            "The trash is empty",
            "Deleted files wait here until they are erased.",
        ),
        FileSort::Unsent => (
            "Nothing is waiting",
            "Files put into a chat and not sent yet are listed here.",
        ),
        FileSort::Failed => (
            "Every file has its preview",
            "Files no preview could be made of are listed here.",
        ),
        FileSort::Newest | FileSort::Largest => (
            "No files yet",
            "Files added to tasks, documents and chats are listed here.",
        ),
    }
}

/// What to do with the ticked files.
fn chosen_bar(
    chosen: &[&FileEntry],
    trash: bool,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    // A chat's file goes with its message.
    let ids: Vec<_> = (chosen.iter())
        .filter(|file| file.project.is_some())
        .map(|file| file.id)
        .collect();
    let bytes = chosen.iter().map(|file| file.size).sum();
    let text = format!("{} chosen · {}", count_text(chosen.len()), room(bytes));
    let clear = |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| {
        if let Some(storage) = this.storage() {
            storage.chosen.clear();
            cx.notify();
        }
    };
    let (id, verb, icon) = if trash {
        ("files-restore", "Restore", Icon::Undo)
    } else {
        ("files-delete", "Move to the trash", Icon::Trash)
    };
    let moves = (!ids.is_empty()).then(|| {
        let ids = ids.clone();
        let press = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
            if trash {
                this.move_files(&ids, false, cx);
            } else {
                Workspace::ask_trash_files(ids.clone(), window, cx);
            }
        };
        kit::button(id, verb, page, press, cx)
            .child(ui::icon(icon, 14., page.tx))
            .child(verb)
    });
    let erase = (trash && !ids.is_empty()).then(|| {
        let press = move |_: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
            Workspace::ask_erase_files(ids.clone(), bytes, window, cx);
        };
        kit::button("files-erase", "Erase for good", page, press, cx)
            .text_color(page.bad_fg)
            .child("Erase for good…")
    });
    div()
        .mx(px(12.))
        .mb(px(10.))
        .px(px(12.))
        .py(px(8.))
        .rounded(px(12.))
        .bg(page.soft)
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.))
        .text_size(px(13.))
        .child(
            div()
                .id("files-chosen")
                .role(Role::Status)
                .aria_label(text.clone())
                .flex_1()
                .min_w(px(150.))
                .font_weight(FontWeight::MEDIUM)
                .child(text),
        )
        .children(moves)
        .children(erase)
        .child(kit::button("files-clear", "Choose none", page, clear, cx).child("Clear"))
}

/// A filter: which one, its button's id and its name.
type Filter = (Pick, &'static str, &'static str);

/// `now` in a button that opens all its `ways`; a pick lists the files anew.
fn filter<T: Copy + PartialEq + 'static>(
    this: &Workspace,
    (pick, id, name): Filter,
    (now, ways): (T, Vec<(T, String)>),
    set: fn(&mut FileListing, T),
    (page, window): (&PageColors, &Window),
    cx: &mut Context<Workspace>,
) -> Div {
    let kind = Open::Files(pick);
    let at = ways.iter().position(|(way, _)| *way == now).unwrap_or(0);
    let count = ways.len();
    let shown = ways.get(at).map_or(String::new(), |(_, name)| name.clone());
    let open = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
        this.open_people_menu(kind, (count, at), window, cx);
    };
    let button = kit::select(id, name, shown, page, open, cx);
    with_menu(this, (kind, Side::Left), button, window, cx, |rows, cx| {
        let items = ways.into_iter().zip(rows).enumerate();
        let items = items.map(|(at, ((way, name), focus))| {
            let text = Text {
                name,
                ..Text::default()
            };
            let pick = cx.listener(move |this, _: &ClickEvent, window, cx| {
                cx.stop_propagation();
                this.close_people_popup(window, cx);
                this.look_up_files(Duration::ZERO, |asked| set(asked, way), cx);
            });
            menu::item(format!("{id}-{at}"), Some(focus), text, way == now, page).on_click(pick)
        });
        let items: Vec<_> = items.collect();
        menu::panel(name, 230., page, WALK, cx).child(menu_rows(id, name, items, page))
    })
}

/// `all` by name, after the row for no filter.
fn named<T>(any: &str, all: impl Iterator<Item = (T, String)>) -> Vec<(Option<T>, String)> {
    let mut rows: Vec<_> = all.map(|(id, name)| (Some(id), name)).collect();
    rows.sort_by_key(|(_, name)| name.to_lowercase());
    rows.insert(0, (None, any.to_owned()));
    rows
}

fn find_box(find: &Entity<InputState>, page: &PageColors) -> Div {
    kit::field_box(page)
        .h(px(34.))
        .flex_1()
        .min_w(px(180.))
        .child(ui::icon(Icon::Search, 14., page.mu))
        .child(
            Input::new(find)
                .aria_label("Search files by name")
                .appearance(false)
                .p_0()
                .text_size(px(13.5)),
        )
}

fn toolbar(
    this: &Workspace,
    width: f32,
    p: &Palette,
    page: &PageColors,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    let storage = &this.people.as_ref()?.storage;
    let asked = storage.asked.clone();
    let size = if width < 560. {
        Size::Small
    } else {
        Size::Large
    };
    let tabs = SORTS.into_iter().zip(&storage.tabs);
    let tabs = tabs.map(|((sort, id, name), focus)| {
        segmented::tab(id.into(), name, sort == asked.list, focus, size, p.mode)
            .flex_none()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.look_up_files(Duration::ZERO, |asked| asked.list = sort, cx);
            }))
            .child(name)
    });
    let tabs: Vec<_> = tabs.collect();
    let tabs = segmented::track("files-lists", "Files shown", size, p.mode)
        .max_w_full()
        .overflow_x_scroll()
        .restrict_scroll_to_axis()
        .children(tabs);
    let (projects, people) = {
        let model = this.engine.model();
        let projects = model.projects();
        let projects = projects
            .filter(|project| !project.archived || Some(project.id) == asked.project)
            .map(|project| (project.id, project.name.clone()));
        let people = model.members();
        let people = people.map(|member| (member.user, person(&model, member.user)));
        (
            named::<ProjectId>("Every project", projects),
            named::<UserId>("Everyone", people),
        )
    };
    let kinds = FileKind::ALL.into_iter();
    let kinds = named(
        "Every kind",
        kinds.map(|kind| (kind, kind_name(kind).to_owned())),
    );
    let spans = DAYS.map(|(days, name)| (days, name.to_owned())).to_vec();
    let at = (page, window);
    let filters = [
        filter(
            this,
            (Pick::Kind, "files-kind", "Kind"),
            (asked.kind, kinds),
            |asked, kind| asked.kind = kind,
            at,
            cx,
        ),
        filter(
            this,
            (Pick::Project, "files-project", "Project"),
            (asked.project, projects),
            |asked, project| asked.project = project,
            at,
            cx,
        ),
        filter(
            this,
            (Pick::Person, "files-person", "Added by"),
            (asked.person, people),
            |asked, person| asked.person = person,
            at,
            cx,
        ),
        filter(
            this,
            (Pick::Days, "files-days", "Added"),
            (asked.days, spans),
            |asked, days| asked.days = days,
            at,
            cx,
        ),
    ];
    let line = div()
        .w_full()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.))
        .child(find_box(&storage.find, page))
        .children(filters);
    Some(
        div()
            .px(px(12.))
            .pb(px(12.))
            .flex()
            .flex_col()
            .items_start()
            .gap(px(10.))
            .child(tabs)
            .child(line),
    )
}

/// The box that ticks `file`.
fn tick(
    file: &FileEntry,
    on: bool,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let (id, selector) = (file.id, format!("files-tick-{}", file.name));
    tick_box(Toggled::from(on), page)
        .id(SharedString::from(format!("files-tick-{id}")))
        .debug_selector(move || selector)
        .role(Role::CheckBox)
        .aria_label(format!("Choose {}", file.name))
        .aria_toggled(Toggled::from(on))
        .tab_index(0)
        .clickable()
        .focus_visible(|tick| tick.border_color(tokens::FOCUS_RING))
        .on_click(cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            this.tick_file(id, cx);
        }))
}

/// Restore and Erase of a file in the trash; else its menu.
fn ends(
    file: &FileEntry,
    item: Option<&Item>,
    trash: bool,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let whole = kit::column(ENDS).justify_end().gap(px(4.));
    if !trash {
        return whole.children(item.map(|item| files::more(item, page, cx)));
    }
    let (id, bytes, name) = (file.id, file.size, &file.name);
    let restore = move |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| {
        this.move_files(&[id], false, cx);
    };
    let erase = move |_: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
        Workspace::ask_erase_files(vec![id], bytes, window, cx);
    };
    let square = |button: Stateful<Div>| button.size(px(30.)).px_0();
    let restore_id = format!("files-restore-{name}");
    let erase_id = format!("files-erase-{name}");
    let restore = kit::button(restore_id, format!("Restore {name}"), page, restore, cx);
    let erase = kit::button(erase_id, format!("Erase {name} for good"), page, erase, cx);
    whole
        .child(square(restore).child(ui::icon(Icon::Undo, 14., page.tx)))
        .child(square(erase).child(ui::icon(Icon::Trash, 14., page.bad_fg)))
}

/// Where a file belongs; a press goes there.
fn place_cell(
    file: &FileEntry,
    place: &str,
    reachable: bool,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let words = div().min_w_0().truncate().child(place.to_owned());
    let cell = kit::column(PLACE).pr(px(10.));
    if !reachable {
        return cell.child(words.text_color(page.mu));
    }
    let to = file.clone();
    let go = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
        this.go_to_file(&to, window, cx);
    };
    let id = format!("files-place-{}", file.name);
    let button = kit::cell_button(id, format!("Go to {place}"), page, go, cx);
    cell.child(button.max_w_full().min_w_0().flex_shrink(1.).child(words))
}

fn row(
    this: &mut Workspace,
    file: &FileEntry,
    beside: &[Item],
    (narrow, trash, slots): (bool, bool, &HashMap<UserId, ui::Face>),
    p: &Palette,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    // What is in the trash is shown to nobody.
    let item = Item::listed(file).filter(|_| !trash);
    let slot = slots.get(&file.uploader).copied();
    let (place, who, with_folder) = {
        let model = this.engine.model();
        let within = with_folder(&model, file);
        (place(&model, file), person(&model, file.uploader), within)
    };
    let people = this.people.as_ref();
    let chosen = people.is_some_and(|people| people.storage.chosen.contains(&file.id));
    let day = date_text(day_at(file.archived_ms.unwrap_or(file.created_ms)), today());
    let when = if trash { format!("Deleted {day}") } else { day };
    let with = if with_folder { " with its folder" } else { "" };
    let size = room(file.size);
    let picture = match &item {
        Some(item) => files::tile(this, item, (32., 8.), page, cx),
        None => file_tile(&file.name, 32., 8., page),
    };
    let selector = format!("files-row-{}", file.name);
    let hov = page.row_hov;
    let name = div()
        .min_w_0()
        .truncate()
        .font_weight(FontWeight::MEDIUM)
        .child(file.name.clone());
    let row = div()
        .id(SharedString::from(format!("files-row-{}", file.id)))
        .debug_selector(move || selector)
        .role(Role::ListItem)
        .aria_label(format!(
            "{}, {place}, {who}, {size}, {when}{with}",
            file.name
        ))
        .min_h(px(50.))
        .px(px(16.))
        .py(px(7.))
        .border_t_1()
        .border_color(page.b1)
        .flex()
        .items_center()
        .gap(px(11.))
        .text_size(px(13.))
        .when(chosen, |row| row.bg(hov))
        .hover(move |row| row.bg(hov))
        .map(|row| {
            if with_folder {
                row.child(div().flex_none().size(px(16.)))
            } else {
                row.child(tick(file, chosen, page, cx))
            }
        })
        .child(picture);
    let row = if narrow {
        let under = div()
            .truncate()
            .text_size(px(12.))
            .text_color(page.mu)
            .child(format!("{size} · {place} · {who}, {when}"));
        row.child(div().flex_1().min_w_0().child(name).child(under))
    } else {
        let face = ui::avatar(&who, slot, 20., p);
        let quiet = |width: f32| kit::column(width).justify_end().text_color(page.mu);
        row.child(kit::wide().pr(px(12.)).child(name))
            .child(place_cell(file, &place, item.is_some(), page, cx))
            .child(
                kit::column(WHO)
                    .gap(px(7.))
                    .pr(px(8.))
                    .child(face)
                    .child(div().min_w_0().truncate().child(who)),
            )
            .child(quiet(SIZE).child(size))
            .child(quiet(WHEN).child(when))
    };
    let row = row.child(if with_folder {
        let quiet = kit::column(ENDS).justify_end().text_size(px(12.));
        quiet.text_color(page.mu).child("With its folder")
    } else {
        ends(file, item.as_ref(), trash, page, cx)
    });
    let Some(item) = item else {
        return row.into_any_element();
    };
    let all = beside.to_vec();
    files::file_keys(row.clickable().tab_index(0), &item, cx)
        .on_click(cx.listener(move |this, _, window, cx| {
            this.preview_among(&item, From::Chat(all.clone()), window, cx);
        }))
        .into_any_element()
}
