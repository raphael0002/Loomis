//! Settings' Files: how much room the workspace's files take and where, all of them in lists with
//! the trash, and what may be uploaded. For owners and admins; of projects and chats they are not
//! in they see sizes only.
mod list;
mod rules;

use crate::ui::Clickable as _;
use std::{collections::HashSet, time::Duration};

use domain::{AttachmentId, FileKind, ProjectId, UserId};
use gpui_kit::{
    Context, Div, Entity, FocusHandle, FontWeight, Pixels, Role, SharedString, Stateful,
    Subscription, Task, Window,
    component::input::{InputEvent, InputState},
    div, point,
    prelude::*,
};
use protocol::{FileListing, FileSettings, FileShare, FileTotals, ListedFiles};

use super::{
    super::{
        Workspace,
        confirm::{self, Question},
        pager::Paging,
        planning::today,
        sidebar::tip,
    },
    ask,
    ask::Asked,
    kit,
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

/// How long typing rests before the files are searched.
const TYPING: Duration = Duration::from_millis(250);
/// How long after a change of a file here the server is asked again.
const SETTLED: Duration = Duration::from_millis(700);
/// The projects and people shown in the overview; the filters have them all.
const TOP: usize = 6;

/// What the overview adds up by.
#[derive(Clone, Copy, PartialEq, Eq)]
enum By {
    Kind,
    Project,
    Person,
}

const WAYS: [(By, &str, &str); 3] = [
    (By::Kind, "files-by-kind", "Kind"),
    (By::Project, "files-by-project", "Project"),
    (By::Person, "files-by-person", "Person"),
];

/// Which menu of the page is open.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Pick {
    Kind,
    Project,
    Person,
    Days,
    Quality,
    Largest,
    Trash,
    Space,
    /// The kinds that may be uploaded.
    Allowed,
}

pub(super) struct Storage {
    pub(super) totals: Asked<FileTotals>,
    pub(super) list: Asked<ListedFiles>,
    pub(super) rules: Asked<FileSettings>,
    by: By,
    ways: [FocusHandle; WAYS.len()],
    /// What the filters and the search let through, on all pages.
    asked: FileListing,
    paging: Paging,
    tabs: [FocusHandle; list::SORTS.len()],
    find: Entity<InputState>,
    /// More files on their way.
    more: Option<Task<()>>,
    /// Ticked in the list.
    chosen: HashSet<AttachmentId>,
    /// Files of the list that were moved to or from the trash, or erased, since it came.
    moved: usize,
    _typed: Subscription,
}

impl Storage {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let find = cx.new(|cx| InputState::new(window, cx).placeholder("Search by name"));
        let typed = cx.subscribe(&find, |this, find, event: &InputEvent, cx| {
            if let InputEvent::Change = event {
                let text = find.read(cx).value().trim().to_owned();
                this.look_up_files(TYPING, |asked| asked.text = text, cx);
            }
        });
        Self {
            totals: Asked::default(),
            list: Asked::default(),
            rules: Asked::default(),
            by: By::Kind,
            ways: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            asked: FileListing::default(),
            paging: Paging::first(cx),
            tabs: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            find,
            more: None,
            chosen: HashSet::new(),
            moved: 0,
            _typed: typed,
        }
    }

    /// The page of them that shows.
    fn page_asked(&self) -> FileListing {
        FileListing {
            skip: self.paging.skip(),
            limit: Some(self.paging.size()),
            ..self.asked.clone()
        }
    }

    /// Whether the last files went from the page that shows, and there are others before it.
    pub(super) fn past_the_end(&self) -> bool {
        let list = self.list.here().filter(|_| self.list.asking.is_none());
        !self.paging.is_first() && list.is_some_and(|list| list.files.is_empty())
    }

    /// Asked again each time the page opens, as others change them.
    pub(super) fn forget(&mut self) {
        self.totals = Asked::default();
        self.list = Asked::default();
        self.rules = Asked::default();
        self.chosen.clear();
    }
}

impl Workspace {
    fn storage(&mut self) -> Option<&mut Storage> {
        Some(&mut self.people.as_mut()?.storage)
    }

    pub(super) fn ask_file_totals(&mut self, after: Duration, cx: &mut Context<Self>) {
        self.fetch(
            |this| Some(&mut this.storage()?.totals),
            after,
            async move |auth, token, workspace| auth.file_totals(&token, workspace).await,
            cx,
        );
    }

    pub(super) fn ask_file_rules(&mut self, cx: &mut Context<Self>) {
        self.fetch(
            |this| Some(&mut this.storage()?.rules),
            Duration::ZERO,
            async move |auth, token, workspace| auth.file_settings(&token, workspace).await,
            cx,
        );
    }

    pub(super) fn ask_file_list(&mut self, after: Duration, cx: &mut Context<Self>) {
        let Some(storage) = self.storage() else {
            return;
        };
        // They would follow the files about to go.
        storage.more = None;
        let asked = storage.page_asked();
        self.fetch(
            |this| Some(&mut this.storage()?.list),
            after,
            async move |auth, token, workspace| auth.file_list(&token, workspace, &asked).await,
            cx,
        );
    }

    /// Lists other files: `change` says which.
    fn look_up_files(
        &mut self,
        after: Duration,
        change: impl FnOnce(&mut FileListing),
        cx: &mut Context<Self>,
    ) {
        let Some(storage) = self.storage() else {
            return;
        };
        let old = storage.asked.clone();
        change(&mut storage.asked);
        if storage.asked != old {
            storage.chosen.clear();
            storage.paging.restart();
            self.ask_file_list(after, cx);
        }
    }

    /// Shows another page of the files, from the top of the list.
    fn turn_files(&mut self, to: Paging, cx: &mut Context<Self>) {
        let Some(people) = &mut self.people else {
            return;
        };
        people.storage.paging = to;
        // What is ticked can be seen, always.
        people.storage.chosen.clear();
        if let Some(list) = spots::named(list::SPOT) {
            let (seen, was) = (people.scroll.bounds(), people.scroll.offset());
            let above = (seen.top() - list.top()).max(Pixels::ZERO);
            people.scroll.set_offset(point(was.x, was.y + above));
        }
        self.ask_file_list(Duration::ZERO, cx);
    }

    /// Shows the last page there is.
    pub(super) fn turn_files_back(&mut self, cx: &mut Context<Self>) {
        if let Some(storage) = self.storage() {
            let total = storage.list.here().and_then(|list| list.total);
            storage.paging = storage.paging.within(total.unwrap_or(0));
            self.ask_file_list(Duration::ZERO, cx);
        }
    }

    /// Follows what became of the listed files since the server listed them: those that moved
    /// leave the list at once, and the numbers are asked for again.
    pub(in crate::views) fn follow_stored_files(&mut self, cx: &mut Context<Self>) {
        let moved = {
            let model = self.engine.model();
            let Some(people) = self.people.as_ref() else {
                return;
            };
            let files = people
                .storage
                .list
                .here()
                .map_or(&[][..], |list| &list.files);
            let gone = files.iter().filter(|file| list::moved(&model, file));
            gone.count()
        };
        let Some(storage) = self.storage() else {
            return;
        };
        if std::mem::replace(&mut storage.moved, moved) != moved && moved > 0 {
            self.ask_file_totals(SETTLED, cx);
            self.ask_file_list(SETTLED, cx);
        }
    }

    fn ask_empty_trash(trash: FileShare, window: &mut Window, cx: &mut Context<Self>) {
        let question = Question {
            title: "Empty the trash?".to_owned(),
            text: format!(
                "{} of up to {} leave the server for good, and nobody can bring them back. Files \
                 in projects you are not in stay.",
                files_text(trash.files),
                room(trash.bytes)
            ),
            verb: "Empty the trash",
            icon: Icon::Trash,
        };
        let yes = |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            this.ask_once(
                "Loomis could not empty the trash.",
                async move |auth, token, workspace| auth.empty_file_trash(&token, workspace).await,
                |this, erased: Option<u32>, cx| {
                    if let Some(erased) = erased {
                        this.show_toast(format!("Erased {} for good.", files_text(erased)), cx);
                        this.ask_file_totals(Duration::ZERO, cx);
                        this.ask_file_list(Duration::ZERO, cx);
                    }
                },
                cx,
            )
            .detach();
        };
        confirm::ask(question, yes, window, cx);
    }
}

/// "1 file", "1,284 files".
fn files_text(files: u32) -> String {
    match files {
        1 => "1 file".to_owned(),
        _ => format!("{} files", grouped(files)),
    }
}

fn grouped(number: u32) -> String {
    let digits = number.to_string();
    let mut text = String::with_capacity(digits.len() + 3);
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// "840 KB", "3.1 MB", "4.2 GB".
fn room(bytes: u64) -> String {
    const UNITS: [(u64, &str); 2] = [(1 << 30, "GB"), (1 << 20, "MB")];
    for (unit, name) in UNITS {
        if bytes >= unit {
            let tenths = (bytes.saturating_mul(10) + unit / 2) / unit;
            return match tenths {
                0..1000 => format!("{}.{} {name}", tenths / 10, tenths % 10),
                _ => format!("{} {name}", tenths / 10),
            };
        }
    }
    match bytes {
        0..1024 => format!("{bytes} B"),
        _ => format!("{} KB", bytes.div_ceil(1024)),
    }
}

/// How much of `whole` `part` is, between 0 and 1.
#[expect(clippy::cast_precision_loss, reason = "only the length of a bar")]
fn portion(part: u64, whole: u64) -> f32 {
    if whole == 0 {
        0.
    } else {
        (part as f32 / whole as f32).clamp(0., 1.)
    }
}

const fn kind_name(kind: FileKind) -> &'static str {
    match kind {
        FileKind::Picture => "Pictures",
        FileKind::Pdf => "PDF",
        FileKind::Text => "Text and code",
        FileKind::Word => "Word",
        FileKind::Excel => "Excel",
        FileKind::PowerPoint => "PowerPoint",
        FileKind::Video => "Videos",
        FileKind::Sound => "Sounds",
        FileKind::Other => "Other",
    }
}

pub(super) fn render(
    this: &mut Workspace,
    p: &Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    let page = tokens::page(p.mode);
    let line = "What this workspace keeps, how much room it takes, and what may be uploaded.";
    let retry = |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| {
        this.ask_file_totals(Duration::ZERO, cx);
    };
    let storage = &this.people.as_ref()?.storage;
    let about = ("files-waiting", "the files");
    let waiting = ask::waiting(&storage.totals, about, &page, retry, cx);
    let totals = storage.totals.here().cloned();
    let width = this.section_width(window);
    let whole = kit::section("Files", line, None, p);
    let whole = match (waiting, totals) {
        (None, Some(totals)) => whole
            .children(warning(&totals, &page))
            .child(tiles(&totals, &page, cx))
            .child(kit::columns(
                [shares(this, &totals, p, &page, cx)],
                [growth(&totals, &page)],
            ))
            .children(health(&totals, &page)),
        (waiting, _) => whole.child(kit::card(&page).children(waiting)),
    };
    Some(
        whole
            .child(list::render(this, width, p, &page, window, cx)?)
            .child(rules::render(this, &page, window, cx)?),
    )
}

/// Said when the room that is allowed is nearly used up.
fn warning(totals: &FileTotals, page: &PageColors) -> Option<Stateful<Div>> {
    let used = portion(totals.space, totals.limit?);
    let text = if used >= 1. {
        "There is no room left: nothing more can be uploaded. Empty the trash, erase large files, \
         or raise the limit below."
    } else if used >= 0.95 {
        "Almost no room is left. Soon nothing more can be uploaded."
    } else if used >= 0.8 {
        "More than 80 % of the room is used."
    } else {
        return None;
    };
    Some(
        div()
            .id("files-warning")
            .role(Role::Alert)
            .aria_label(text)
            .px(px(14.))
            .py(px(11.))
            .rounded(px(12.))
            .bg(page.soft)
            .flex()
            .items_center()
            .gap(px(10.))
            .text_size(px(13.5))
            .child(ui::icon(Icon::Warning, 16., page.bad_fg))
            .child(div().flex_1().min_w_0().child(text)),
    )
}

/// One number of the overview.
fn tile(name: &'static str, value: String, line: String, page: &PageColors) -> Stateful<Div> {
    div()
        .id(name)
        .role(Role::Group)
        .aria_label(format!("{name}: {value}. {line}"))
        .flex_1()
        .min_w(px(180.))
        .p(px(16.))
        .rounded(px(14.))
        .border_1()
        .border_color(page.b1)
        .bg(page.card)
        .flex()
        .flex_col()
        .gap(px(3.))
        .child(div().text_size(px(12.5)).text_color(page.mu).child(name))
        .child(
            div()
                .text_size(px(22.))
                .line_height(px(30.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(value),
        )
        .child(div().text_size(px(12.5)).text_color(page.mu).child(line))
}

/// A bar filled to `part`.
fn bar(part: f32, height: f32, page: &PageColors) -> Div {
    let full = part >= 0.95;
    div()
        .w_full()
        .h(px(height))
        .rounded_full()
        .bg(page.soft)
        .child(
            div()
                .h_full()
                .min_w(px(height))
                .w(gpui_kit::relative(part))
                .rounded_full()
                .bg(if full { page.bad_fg } else { page.acc_fill }),
        )
}

fn tiles(totals: &FileTotals, page: &PageColors, cx: &mut Context<Workspace>) -> Div {
    let of = totals.limit.map_or_else(
        || "No limit is set".to_owned(),
        |limit| format!("of {} allowed", room(limit)),
    );
    let used = tile("Used", room(totals.space), of, page).children(
        totals
            .limit
            .map(|limit| bar(portion(totals.space, limit), 6., page).mt(px(9.))),
    );
    let files = tile(
        "Files",
        grouped(totals.files.files),
        format!("{} together", room(totals.files.bytes)),
        page,
    );
    let trash = totals.trash;
    let emptied = (trash.files > 0).then(|| {
        let press = move |_: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
            Workspace::ask_empty_trash(trash, window, cx);
        };
        kit::button("files-empty-trash", "Empty the trash", page, press, cx)
            .h(px(30.))
            .mt(px(8.))
            .self_start()
            .text_color(page.bad_fg)
            .child("Empty…")
    });
    let trash = tile(
        "In the trash",
        grouped(trash.files),
        room(trash.bytes),
        page,
    )
    .children(emptied);
    let hidden = (totals.hidden.files > 0).then(|| {
        tile(
            "Private",
            grouped(totals.hidden.files),
            format!(
                "{} in projects and chats you are not in. Only counted, never listed.",
                room(totals.hidden.bytes)
            ),
            page,
        )
    });
    div()
        .flex()
        .flex_wrap()
        .gap(px(12.))
        .child(used)
        .child(files)
        .child(trash)
        .children(hidden)
}

/// A press on a row of the overview lists those files.
#[derive(Clone, Copy)]
enum Only {
    Kind(FileKind),
    Project(ProjectId),
    Person(UserId),
}

fn shares(
    this: &Workspace,
    totals: &FileTotals,
    p: &Palette,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let by = this
        .people
        .as_ref()
        .map_or(By::Kind, |people| people.storage.by);
    let model = this.engine.model();
    let rows: Vec<(String, FileShare, Only)> = match by {
        By::Kind => (totals.kinds.iter())
            .map(|&(kind, share)| (kind_name(kind).to_owned(), share, Only::Kind(kind)))
            .collect(),
        By::Project => (totals.projects.iter())
            .filter_map(|&(id, share)| {
                let name = model.project(id)?.name.clone();
                Some((name, share, Only::Project(id)))
            })
            .take(TOP)
            .collect(),
        By::Person => (totals.people.iter())
            .map(|&(id, share)| (person(&model, id), share, Only::Person(id)))
            .take(TOP)
            .collect(),
    };
    drop(model);
    let most = rows.iter().map(|(_, share, _)| share.bytes).max();
    let most = most.unwrap_or(0);
    let empty = rows.is_empty();
    let rows: Vec<_> = (rows.into_iter().enumerate())
        .map(|(at, (name, share, only))| share_row(at, name, (share, most), only, page, cx))
        .collect();
    let handles = this.people.as_ref().map(|people| &people.storage.ways);
    let tabs = WAYS.into_iter().zip(handles.into_iter().flatten());
    let tabs = tabs.map(|((way, id, name), focus)| {
        segmented::tab(id.into(), name, way == by, focus, Size::Small, p.mode)
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(storage) = this.storage() {
                    storage.by = way;
                    cx.notify();
                }
            }))
            .child(name)
    });
    let tabs = segmented::track("files-ways", "Added up by", Size::Small, p.mode)
        .children(tabs.collect::<Vec<_>>());
    let head = card_head("Where the room goes", page).child(tabs);
    let list = div()
        .id("files-shares")
        .role(Role::List)
        .aria_label("Where the room goes")
        .px(px(8.))
        .pb(px(8.))
        .children(rows);
    kit::card(page)
        .child(head)
        .child(if empty { nothing(page) } else { list })
}

fn nothing(page: &PageColors) -> Stateful<Div> {
    kit::nothing(
        "No files yet",
        "Files added to tasks, documents and chats are counted here.",
        page,
    )
}

fn card_head(title: &'static str, page: &PageColors) -> Div {
    div()
        .min_h(px(52.))
        .px(px(16.))
        .py(px(8.))
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(12.))
        .child(
            div()
                .id(title)
                .role(Role::Heading)
                .aria_label(title)
                .flex_1()
                .min_w(px(140.))
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(page.tx)
                .child(title),
        )
}

fn person(model: &client::Model, user: UserId) -> String {
    let member = model.member(user);
    member.map_or_else(|| "Former member".to_owned(), |member| member.name.clone())
}

fn share_row(
    at: usize,
    name: String,
    (share, most): (FileShare, u64),
    only: Only,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let hov = page.hov;
    let (files, bytes) = (files_text(share.files), room(share.bytes));
    div()
        .id(("files-share", at))
        .debug_selector(move || format!("files-share-{at}"))
        .role(Role::Button)
        .aria_label(format!("{name}, {bytes}, {files}. List them"))
        .tab_index(0)
        .px(px(8.))
        .py(px(7.))
        .rounded(px(10.))
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .focus_visible(|row| row.border_color(tokens::FOCUS_RING))
        .hover(move |row| row.bg(hov))
        .clickable()
        .flex()
        .flex_col()
        .gap(px(6.))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.look_up_files(
                Duration::ZERO,
                |asked| match only {
                    Only::Kind(kind) => asked.kind = Some(kind),
                    Only::Project(project) => asked.project = Some(project),
                    Only::Person(person) => asked.person = Some(person),
                },
                cx,
            );
        }))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .text_size(px(13.))
                .child(div().flex_1().min_w_0().truncate().child(name))
                .child(div().text_size(px(12.)).text_color(page.mu).child(files))
                .child(
                    div()
                        .w(px(66.))
                        .text_right()
                        .font_weight(FontWeight::MEDIUM)
                        .child(bytes),
                ),
        )
        .child(bar(portion(share.bytes, most).min(0.94), 5., page))
}

/// The last twelve months, `2026-01` first, whatever months had files.
fn last_months(months: &[(String, u64)], (year, month): (i32, u32)) -> Vec<(String, u64)> {
    let last = year * 12 + i32::try_from(month).unwrap_or(1) - 1;
    (last - 11..=last)
        .map(|at| {
            let name = format!("{:04}-{:02}", at.div_euclid(12), at.rem_euclid(12) + 1);
            let bytes = months.iter().find(|(month, _)| *month == name);
            (name, bytes.map_or(0, |&(_, bytes)| bytes))
        })
        .collect()
}

/// What each of the last twelve months added.
fn growth(totals: &FileTotals, page: &PageColors) -> Div {
    let (year, month, _) = today().ymd();
    let months = last_months(&totals.months, (year, month));
    let most = months.iter().map(|(_, bytes)| *bytes).max().unwrap_or(0);
    let columns = months.into_iter().enumerate().map(|(at, (month, bytes))| {
        let number = month.get(5..).and_then(|month| month.parse::<usize>().ok());
        let name = number
            .and_then(|month| client::MONTHS.get(month - 1))
            .copied();
        let name = name.unwrap_or_default();
        let shown = room(bytes);
        let height = 4. + 116. * portion(bytes, most);
        let year = month.get(..4).unwrap_or_default().to_owned();
        let column = div()
            .id(("files-month", at))
            .role(Role::ListItem)
            .aria_label(format!("{name}: {shown}"))
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .justify_end()
            .items_center()
            .gap(px(6.))
            .child(
                div()
                    .w_full()
                    .max_w(px(26.))
                    .h(px(height))
                    .rounded(px(5.))
                    .bg(if bytes == 0 { page.soft } else { page.acc_fill }),
            )
            .child(div().text_size(px(11.)).text_color(page.mu).child(name));
        tip(column, format!("{name} {year}: {shown}"))
    });
    kit::card(page)
        .child(card_head("Added in the last 12 months", page))
        .child(
            div()
                .id("files-months")
                .role(Role::List)
                .aria_label("Added in the last 12 months")
                .h(px(160.))
                .px(px(16.))
                .pb(px(14.))
                .flex()
                .gap(px(6.))
                .children(columns),
        )
}

/// What the server still has to do, or could not.
fn health(totals: &FileTotals, page: &PageColors) -> Option<Stateful<Div>> {
    let mut parts = Vec::new();
    if totals.waiting > 0 {
        parts.push(format!(
            "Previews of {} are being made.",
            files_text(totals.waiting)
        ));
    }
    if totals.failed > 0 {
        parts.push(format!(
            "No preview could be made of {}; they open and download as usual.",
            files_text(totals.failed)
        ));
    }
    if totals.unmoved > 0 {
        parts.push(format!(
            "{} still to move from the database to the files folder.",
            files_text(totals.unmoved)
        ));
    }
    let text: SharedString = parts.join(" ").into();
    (!text.is_empty()).then(|| {
        div()
            .id("files-health")
            .role(Role::Status)
            .aria_label(text.clone())
            .text_size(px(12.5))
            .line_height(px(18.))
            .text_color(page.mu)
            .child(text)
    })
}

#[cfg(test)]
mod tests;
