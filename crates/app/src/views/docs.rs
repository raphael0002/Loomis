//! Docs (G then D): the open project's own documents in folders, such as its architecture or SRS
//! (`Documents.dc.html`, the library). Everyone who sees the project opens them; members who may
//! edit its issues add, sort and remove them. The page looks and works like Windows' Explorer: the
//! folders at the left, the address over the list, and what is picked at the right. Files and folders
//! dropped from Explorer onto the page or one of its folders upload there.
use std::{
    cell::RefCell,
    cmp::Ordering,
    collections::{HashMap, HashSet},
    rc::Rc,
    time::Duration,
};

use domain::{
    Action, AttachmentId, Day, FileKind, Folder, FolderId, ProjectId, Target, UserId, can,
};
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, Div, Entity, FocusHandle, Focusable as _,
    KeyDownEvent, MouseButton, NavigationDirection, Role, ScrollHandle, SharedString, Stateful,
    Subscription, Window,
    component::input::{InputEvent, InputState},
    div,
    prelude::*,
};
use protocol::AttachmentRow;

use super::{
    ChooseAll, ColumnLeft, ColumnRight, GoBack, GoForward, OpenDocs, PageEnd, PageStart,
    ToggleChosen, Workspace,
    files::{Item, arriving},
    planning::{date_text, size_text, today},
    project_header::{self, avatar_slots},
    sprints::{
        kit::{self, Person},
        lines::Walk,
    },
};
use crate::{
    motion,
    scale::px,
    theme,
    ui::{self, tokens},
};

mod act;
mod bring;
mod inside;
mod name;
mod rows;
mod side;
mod tools;
mod tree;

pub(super) use bring::{Clashes, same_dialog};

/// What the list can be sorted by.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Column {
    Name,
    Kind,
    Owner,
    Size,
    Added,
}

/// The columns and their share of the width.
const COLUMNS: [(Column, &str, f32); 5] = [
    (Column::Name, "Name", 0.42),
    (Column::Kind, "Type", 0.11),
    (Column::Owner, "Owner", 0.22),
    (Column::Size, "Size", 0.11),
    (Column::Added, "Added", 0.14),
];

/// A folder or a file of the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Thing {
    Folder(FolderId),
    File(AttachmentId),
}

/// What the page lists while nothing is searched for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Place {
    /// `None` is the top.
    In(Option<FolderId>),
    /// The newest documents of all folders.
    Recent,
    Trash,
}

/// How many documents Recent lists.
const RECENT: usize = 50;
/// The bit of a kept look that says it goes without the details.
const BARE: u8 = 32;

/// How the page shows its things, kept on this device for each project.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Look {
    /// Large icons instead of the details.
    grid: bool,
    /// Without the pane of what is picked.
    bare: bool,
    /// The column sorted by, and whether from its high end.
    sort: (Column, bool),
}

impl Look {
    fn kept(number: Option<u8>) -> Self {
        let number = number.unwrap_or(18);
        let column = COLUMNS.get(usize::from(number % BARE / 4));
        Self {
            grid: number & 1 == 1,
            bare: number & BARE == BARE,
            sort: (
                column.map_or(Column::Added, |(column, ..)| *column),
                number & 2 == 2,
            ),
        }
    }

    fn number(self) -> u8 {
        let (by, down) = self.sort;
        let column = (0_u8..)
            .zip(COLUMNS)
            .find(|(_, (column, ..))| *column == by);
        let sort = column.map_or(4, |(at, _)| at) * 4 + u8::from(down) * 2;
        sort + u8::from(self.grid) + u8::from(self.bare) * BARE
    }
}

pub(super) struct Screen {
    /// The screen itself, focused while it has no rows, so its keys still work.
    pub(super) focus: FocusHandle,
    pub(super) walk: Walk<Thing>,
    /// Whose documents these are: another project starts at its top.
    of: Option<ProjectId>,
    place: Place,
    /// Where one was before, and where one came back from.
    back: Vec<Place>,
    ahead: Vec<Place>,
    /// How often the place changed, and whether the last time went back: what comes in slides from
    /// that side.
    went: (usize, bool),
    /// The folders opened in the tree.
    open: HashSet<FolderId>,
    /// Narrows the documents of all folders to those whose name holds it, and finds what stands
    /// inside files.
    search: Entity<InputState>,
    query: String,
    inside: inside::Inside,
    kind: Option<FileKind>,
    person: Option<UserId>,
    look: Look,
    /// Where a pick with Shift begins.
    from: Option<Thing>,
    /// What was cut, with the text it left on the clipboard.
    cut: Option<(String, Vec<Thing>)>,
    naming: Option<name::Naming>,
    /// What each column has of the width.
    shares: [f32; COLUMNS.len()],
    /// How many large icons stand beside each other.
    across: usize,
    nav: ScrollHandle,
    side: ScrollHandle,
    /// What the page lists, and what it was gathered for.
    built: RefCell<Option<(Built, Vec<Rc<Entry>>)>>,
    views: [FocusHandle; 2],
    /// New folder, Upload, Type, Owner and Sort.
    buttons: [FocusHandle; 5],
    _search: Subscription,
}

impl Screen {
    /// Whether things of all folders are listed together.
    fn searches(&self) -> bool {
        self.place != Place::Trash
            && (!self.query.is_empty() || self.kind.is_some() || self.person.is_some())
    }
}

pub(super) fn actions(root: Stateful<Div>, cx: &mut Context<Workspace>) -> Stateful<Div> {
    root.on_action(cx.listener(|this, _: &OpenDocs, window, cx| this.open_docs(window, cx)))
}

/// What the listed things depend on: the model's version, the day, and what is asked for.
#[derive(PartialEq, Eq)]
struct Built {
    version: u64,
    project: ProjectId,
    day: Day,
    place: Place,
    query: String,
    kind: Option<FileKind>,
    person: Option<UserId>,
    sort: (Column, bool),
}

/// One folder or document as the page lists it.
struct Entry {
    thing: Thing,
    name: SharedString,
    /// The name as it is sorted and searched.
    plain: String,
    /// The file itself; `None` for a folder.
    item: Option<Item>,
    /// "PDF", "DOCX", or "FILE" when the name has no extension.
    kind: SharedString,
    /// Bytes, or how many things are in the folder.
    size: u64,
    owner: Option<Person>,
    added_ms: i64,
    /// The folder it lies in, where things of several are listed.
    within: Option<String>,
}

impl Entry {
    fn file(file: &AttachmentRow, owner: Option<Person>, within: Option<String>) -> Self {
        let kind = file
            .name
            .rsplit_once('.')
            .map(|(_, ext)| ext)
            .filter(|ext| !ext.is_empty() && ext.len() <= 4)
            .unwrap_or("file")
            .to_uppercase();
        Self {
            thing: Thing::File(file.id),
            name: file.name.clone().into(),
            plain: file.name.to_lowercase(),
            item: Some(Item::stored(file)),
            kind: kind.into(),
            size: file.size,
            owner,
            added_ms: file.created_ms,
            within,
        }
    }

    fn folder(folder: &Folder<'_>, items: u64, within: Option<String>) -> Self {
        Self {
            thing: Thing::Folder(folder.id),
            name: folder.name.to_owned().into(),
            plain: folder.name.to_lowercase(),
            item: None,
            kind: "Folder".into(),
            size: items,
            owner: None,
            added_ms: folder.id.made_ms().unwrap_or_default(),
            within,
        }
    }

    fn owner_name(&self) -> &str {
        match (&self.owner, &self.item) {
            (Some(person), _) => person.name.as_str(),
            (None, Some(_)) => "Someone",
            (None, None) => "",
        }
    }

    /// "1.2 MB", or "6 items" of a folder.
    fn size_text(&self) -> String {
        match (&self.item, self.size) {
            (Some(_), size) => size_text(size),
            (None, 0) => "Empty".to_owned(),
            (None, 1) => "1 item".to_owned(),
            (None, items) => format!("{items} items"),
        }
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
        match column {
            Column::Name => self.plain.cmp(&other.plain),
            Column::Kind => self.kind.cmp(&other.kind),
            Column::Owner => {
                let name = |entry: &Self| entry.owner_name().to_lowercase();
                name(self).cmp(&name(other))
            }
            Column::Size => self.size.cmp(&other.size),
            Column::Added => self.added_ms.cmp(&other.added_ms),
        }
    }
}

impl Workspace {
    pub(super) fn open_docs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_none() {
            return self.show_toast(self.no_project_yet(), cx);
        }
        if self.docs.is_none() {
            self.close_screens(window, cx);
            self.close_picker(window, cx);
            let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search documents"));
            let searched = cx.subscribe_in(&search, window, |this, search, event, _, cx| {
                if let InputEvent::Change = event
                    && let Some(screen) = &mut this.docs
                {
                    screen.query = search.read(cx).value().trim().to_lowercase();
                    screen.walk.picked.clear();
                    if !matches!(screen.place, Place::In(_)) && !screen.query.is_empty() {
                        screen.place = Place::In(None);
                    }
                    this.look_inside_docs(cx);
                    cx.notify();
                }
            });
            let stop = || cx.focus_handle().tab_stop(true);
            let (views, buttons) = ([(); 2].map(|()| stop()), [(); 5].map(|()| stop()));
            let screen = Screen {
                focus: cx.focus_handle(),
                walk: Walk::new(),
                of: None,
                place: Place::In(None),
                back: Vec::new(),
                ahead: Vec::new(),
                went: (0, false),
                open: HashSet::new(),
                search,
                query: String::new(),
                inside: inside::Inside::default(),
                kind: None,
                person: None,
                look: Look::kept(None),
                from: None,
                cut: None,
                naming: None,
                shares: COLUMNS.map(|(.., share)| share),
                across: 1,
                nav: ScrollHandle::new(),
                side: ScrollHandle::new(),
                built: RefCell::default(),
                views,
                buttons,
                _search: searched,
            };
            screen.focus.focus(window, cx);
            self.docs = Some(screen);
        }
        self.settle_docs();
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

    /// Follows the open project, and leaves a folder that is not there any more.
    fn settle_docs(&mut self) {
        let Some(project) = self.selected else { return };
        let model = self.engine.model();
        let Some(screen) = &mut self.docs else { return };
        if screen.of != Some(project) {
            screen.of = Some(project);
            screen.place = Place::In(None);
            screen.inside = inside::Inside::default();
            (screen.kind, screen.person, screen.from) = (None, None, None);
            (screen.cut, screen.naming) = (None, None);
            (screen.back, screen.ahead) = (Vec::new(), Vec::new());
            screen.walk.picked.clear();
            screen.look = Look::kept(self.prefs.docs_look(project));
        }
        if let Place::In(folder) = screen.place
            && model.folders(project).is_there(folder).is_err()
        {
            screen.place = Place::In(None);
        }
    }

    /// Where new files and folders go: the open folder, or the top.
    pub(super) fn docs_folder(&self) -> Option<FolderId> {
        match self.docs.as_ref().map(|screen| screen.place) {
            Some(Place::In(folder)) => folder,
            Some(Place::Recent | Place::Trash) | None => None,
        }
    }

    /// Opens a folder of the page, the top, the newest or the trash.
    pub(super) fn show_docs_at(
        &mut self,
        place: Place,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settle_docs();
        if let Some(screen) = &mut self.docs
            && screen.place != place
        {
            screen.back.push(screen.place);
            screen.ahead.clear();
            screen.went = (screen.went.0 + 1, false);
        }
        self.land_docs(place, window, cx);
    }

    /// Back or forward through the places of the page; false when there is none. Folders that are
    /// gone are passed over.
    fn turn_docs(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.settle_docs();
        let Some(project) = self.selected else {
            return false;
        };
        let to = {
            let model = self.engine.model();
            let folders = model.folders(project);
            let Some(screen) = &mut self.docs else {
                return false;
            };
            let places = if back {
                &mut screen.back
            } else {
                &mut screen.ahead
            };
            std::iter::from_fn(|| places.pop()).find(|place| match place {
                Place::In(folder) => folders.is_there(*folder).is_ok(),
                Place::Recent | Place::Trash => true,
            })
        };
        let (Some(to), Some(screen)) = (to, &mut self.docs) else {
            return false;
        };
        if back {
            screen.ahead.push(screen.place);
        } else {
            screen.back.push(screen.place);
        }
        screen.went = (screen.went.0 + 1, back);
        self.land_docs(to, window, cx);
        true
    }

    /// The folder this one lies in.
    fn docs_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.docs_folder() else {
            return;
        };
        let up = self.engine.model().folder(folder).and_then(|f| f.parent);
        self.show_docs_at(Place::In(up), window, cx);
        if let Some(screen) = &mut self.docs {
            screen.went.1 = true;
        }
    }

    fn land_docs(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        let above = match (place, self.selected) {
            (Place::In(Some(folder)), Some(project)) => {
                self.engine.model().folders(project).path(folder)
            }
            _ => Vec::new(),
        };
        // From a folder to the one it lies in: it is picked there, so one sees where one was.
        let left = self.docs_folder().filter(|folder| {
            let model = self.engine.model();
            let parent = model.folder(*folder).map(|row| row.parent);
            parent.map(Place::In) == Some(place)
        });
        let Some(screen) = &mut self.docs else { return };
        screen.place = place;
        screen.open.extend(above);
        screen.naming = None;
        screen.from = left.map(Thing::Folder);
        screen.walk = Walk::new();
        screen.walk.picked.extend(screen.from);
        (screen.kind, screen.person) = (None, None);
        screen.focus.focus(window, cx);
        let search = screen.search.clone();
        search.update(cx, |search, cx| search.set_value("", window, cx));
        if let Some(screen) = &mut self.docs {
            screen.query.clear();
            screen.inside = inside::Inside::default();
        }
        cx.notify();
    }

    /// J and K, and the arrows down and up: the next or previous thing, among icons the one below
    /// or above.
    pub(super) fn step_docs(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        self.arrow_docs(if delta < 0 { "up" } else { "down" }, false, window, cx);
    }

    /// Picks the thing `by` places further, or with Shift all up to it, and shows it.
    fn go_to_doc(&mut self, by: isize, all: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.selected else {
            return;
        };
        let order = self.docs_order(project);
        let Some(screen) = &mut self.docs else { return };
        let last = order.len().saturating_sub(1);
        let now = screen.walk.current(window).or(screen.from);
        let at = now.and_then(|now| order.iter().position(|thing| *thing == now));
        let to = at.map_or(0, |at| at.saturating_add_signed(by).min(last));
        let Some(&thing) = order.get(to) else { return };
        if screen.look.grid {
            rows::reveal(&screen.walk.scroll, to, screen.across);
        }
        if all {
            self.pick_docs_to(thing, cx);
        } else {
            screen.walk.picked = vec![thing];
            screen.from = Some(thing);
        }
        self.focus_doc(thing, window, cx);
    }

    /// The arrows, Home and End.
    fn arrow_docs(
        &mut self,
        key: &str,
        all: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(screen) = &self.docs else {
            return false;
        };
        let (grid, across) = (screen.look.grid, screen.across);
        let row = if grid {
            isize::try_from(across).unwrap_or(1)
        } else {
            1
        };
        let by = match key {
            "up" => -row,
            "down" => row,
            "left" if grid => -1,
            "right" if grid => 1,
            "home" => isize::MIN,
            "end" => isize::MAX,
            _ => return false,
        };
        self.go_to_doc(by, all, window, cx);
        true
    }

    /// Whether this user may add and remove `project`'s documents: whoever may edit its issues.
    pub(super) fn may_edit_docs(&self, project: ProjectId) -> bool {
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

    /// Everything the page lists now, in its order.
    fn docs_order(&self, project: ProjectId) -> Vec<Thing> {
        let entries = self.entries(project).into_iter();
        entries.map(|entry| entry.thing).collect()
    }

    /// The files the preview steps through: those the page lists, or else the newest first.
    pub(super) fn docs_files(&self, project: ProjectId) -> Vec<Item> {
        if self.docs.is_some() && self.selected == Some(project) {
            let entries = self.entries(project).into_iter();
            return entries.filter_map(|entry| entry.item.clone()).collect();
        }
        let model = self.engine.model();
        let files = model.documents(project).into_iter();
        files.map(Item::stored).collect()
    }

    /// What the page lists now. It is drawn many times from what was gathered once.
    fn entries(&self, project: ProjectId) -> Vec<Rc<Entry>> {
        let Some(screen) = &self.docs else {
            return Vec::new();
        };
        let built = Built {
            version: self.engine.watch().borrow().version,
            project,
            day: today(),
            place: screen.place,
            query: screen.query.clone(),
            kind: screen.kind,
            person: screen.person,
            sort: screen.look.sort,
        };
        if let Some((of, entries)) = &*screen.built.borrow()
            && *of == built
        {
            return entries.clone();
        }
        let entries: Vec<_> = self.gather(project).into_iter().map(Rc::new).collect();
        *screen.built.borrow_mut() = Some((built, entries.clone()));
        entries
    }

    /// Folders first, each part as sorted.
    fn gather(&self, project: ProjectId) -> Vec<Entry> {
        let Some(screen) = &self.docs else {
            return Vec::new();
        };
        let model = self.engine.model();
        let folders = model.folders(project);
        let documents = model.documents(project);
        // Whatever lies in a folder this device does not know stands at the top.
        let known = |folder: Option<FolderId>| folder.filter(|id| folders.get(*id).is_some());
        let items = model.folder_items(project);
        let path = |folder: Option<FolderId>| -> String {
            let path = folder.map_or_default(|id| folders.path(id));
            let names = path.iter().filter_map(|id| folders.get(*id));
            names.map(|f| f.name).collect::<Vec<_>>().join(" / ")
        };
        let (searches, trash) = (screen.searches(), screen.place == Place::Trash);
        let recent = !searches && screen.place == Place::Recent;
        let within = |folder| (searches || trash || recent).then(|| path(folder));
        let lies_here = |folder| screen.place == Place::In(known(folder));

        let shown_folder = |folder: &Folder| {
            if trash {
                folder.archived
            } else if searches {
                screen.kind.is_none()
                    && screen.person.is_none()
                    && folder.name.to_lowercase().contains(&screen.query)
                    && !folders.in_trash(Some(folder.id))
            } else {
                !recent && !folder.archived && lies_here(folder.parent)
            }
        };
        let shown = folders.iter().filter(shown_folder);
        let mut entries: Vec<Entry> = shown
            .map(|folder| {
                let items = items.get(&folder.id).copied().unwrap_or_default();
                Entry::folder(&folder, items, within(folder.parent))
            })
            .collect();

        let slots = avatar_slots(&model);
        let shown_file = |file: &&AttachmentRow| {
            trash
                || recent
                || if searches {
                    screen.person.is_none_or(|person| person == file.uploader)
                        && screen
                            .kind
                            .is_none_or(|kind| kind == FileKind::of_type(&file.mime))
                        && file.name.to_lowercase().contains(&screen.query)
                } else {
                    lies_here(file.folder)
                }
        };
        let files = if trash {
            model.trashed(project, None)
        } else {
            documents
        };
        // They come newest first.
        let most = if recent { RECENT } else { usize::MAX };
        let files = files.into_iter().filter(shown_file).take(most);
        entries.extend(files.map(|file| {
            let owner = owner(&model, &slots, file);
            Entry::file(file, owner, within(file.folder))
        }));
        let (column, down) = screen.look.sort;
        entries.sort_by(|a, b| {
            let order = a.by(b, column);
            let order = if down { order.reverse() } else { order };
            let folders_first = a.item.is_some().cmp(&b.item.is_some());
            folders_first
                .then(order)
                .then_with(|| a.plain.cmp(&b.plain))
        });
        entries
    }

    fn pick_all_docs(&mut self, cx: &mut Context<Self>) {
        let Some(project) = self.selected else { return };
        let all = self.docs_order(project);
        if let Some(screen) = &mut self.docs {
            screen.walk.picked = all;
            cx.notify();
        }
    }

    fn docs_keys(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let (key, modifiers) = (event.keystroke.key.as_str(), event.keystroke.modifiers);
        let Some(screen) = &self.docs else { return };
        let current = screen.walk.current(window);
        // Not while something is typed in the search or a name.
        if screen.naming.is_some() || screen.search.focus_handle(cx).is_focused(window) {
            return;
        }
        let plain = !modifiers.control && !modifiers.alt && !modifiers.platform;
        if plain && self.arrow_docs(key, modifiers.shift, window, cx) {
            return cx.stop_propagation();
        }
        match key {
            "backspace" if !modifiers.modified() => self.docs_up(window, cx),
            "up" if modifiers.alt => self.docs_up(window, cx),
            "x" if modifiers.secondary(cx) => self.cut_docs(cx),
            "f2" => {
                let picked = self.docs.as_ref().and_then(|screen| screen.from);
                if let Some(thing) = current.or(picked) {
                    self.ask_doc_name(thing, window, cx);
                }
            }
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }
}

/// Who added a file.
fn owner(
    model: &client::Model,
    slots: &HashMap<UserId, ui::Face>,
    file: &AttachmentRow,
) -> Option<Person> {
    let member = model.member(file.uploader)?;
    Some(Person {
        user: member.user,
        name: member.name.clone(),
        slot: slots.get(&member.user).copied(),
    })
}

/// The Docs page in place of the issues, when open.
pub(super) fn render(
    this: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    this.docs.as_ref()?;
    this.settle_docs();
    let p = theme::palette(cx);
    let page = tokens::page(p.mode);
    let project = this.selected?;
    let may = this.may_edit_docs(project);
    let entries = this.entries(project);
    // A thing that left the page is let go.
    if let Some(screen) = &mut this.docs {
        let listed: HashSet<Thing> = entries.iter().map(|entry| entry.thing).collect();
        screen.walk.picked.retain(|thing| listed.contains(thing));
    }
    let width = this.page_width(window) - 58.;
    let header = project_header::top(this, project, ("docs-team", None), window, &p, cx);
    let filled = this.docs_are_filled(project);
    let wide = width >= side::FROM;
    let commands = tools::commands(this, project, (may, filled, wide), &p, cx);
    let address = filled.then(|| tools::address(this, (project, may), window, &p, cx));
    let tree = (filled && width >= tree::FROM).then(|| tree::render(this, project, may, &page, cx));
    let bare = this.docs.as_ref()?.look.bare;
    let side = (filled && wide && !bare).then(|| side::render(this, &entries, &p, cx));
    let side = side.flatten();
    let taken = tree.as_ref().map_or(0., |_| tree::WIDTH);
    let taken = taken + side.as_ref().map_or(0., |_| side::WIDTH);
    // The list and its headings stand 8 px off the edges.
    let across = width - taken - 16.;
    let status = filled.then(|| tools::status(this, &entries, &p, cx));
    let list = files(this, project, entries, (filled, may, across), &p, cx)?;
    let into = this.docs_folder();
    let trash = this.in_docs_trash();
    let screen = this.docs.as_ref()?;
    let explorer = kit::card(&page)
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(commands)
        .children(address.flatten())
        .child(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .children(tree)
                .child(list)
                .children(side),
        )
        .children(status.flatten());
    let page_body = div()
        .id("docs")
        .key_context("Docs")
        .track_focus(&screen.focus)
        .role(Role::Region)
        .aria_label("Documents")
        .flex_1()
        .min_w_0()
        .h_full()
        .pt(px(22.))
        .px(px(28.))
        .pb(px(24.))
        .flex()
        .flex_col()
        .gap(px(16.))
        .child(header)
        .child(explorer);
    let page_body = takes_keys(page_body, cx);
    // What is dropped beside the folders goes to the open one.
    let page_body = act::takes_files(page_body, into, may && !trash, &page, cx);
    Some(page_body.into_any_element())
}

/// The keys of an explorer, and the Back and Forward buttons of a mouse.
fn takes_keys(page: Stateful<Div>, cx: &mut Context<Workspace>) -> Stateful<Div> {
    page.on_key_down(cx.listener(Workspace::docs_keys))
        .on_action(cx.listener(|this, _: &ChooseAll, _, cx| this.pick_all_docs(cx)))
        .on_action(cx.listener(|this, _: &PageStart, window, cx| {
            this.go_to_doc(isize::MIN, false, window, cx);
        }))
        .on_action(cx.listener(|this, _: &PageEnd, window, cx| {
            this.go_to_doc(isize::MAX, false, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ColumnLeft, window, cx| {
            this.arrow_docs("left", false, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ColumnRight, window, cx| {
            this.arrow_docs("right", false, window, cx);
        }))
        .on_action(cx.listener(|this, _: &GoBack, window, cx| {
            if !this.turn_docs(true, window, cx) {
                cx.propagate();
            }
        }))
        .on_action(cx.listener(|this, _: &GoForward, window, cx| {
            if !this.turn_docs(false, window, cx) {
                cx.propagate();
            }
        }))
        .on_mouse_down(
            MouseButton::Navigate(NavigationDirection::Back),
            cx.listener(|this, _, window, cx| {
                if this.turn_docs(true, window, cx) {
                    cx.stop_propagation();
                }
            }),
        )
        .on_mouse_down(
            MouseButton::Navigate(NavigationDirection::Forward),
            cx.listener(|this, _, window, cx| {
                if this.turn_docs(false, window, cx) {
                    cx.stop_propagation();
                }
            }),
        )
        .on_action(cx.listener(|this, _: &ToggleChosen, window, cx| {
            let screen = this.docs.as_ref();
            match screen.and_then(|screen| screen.walk.current(window)) {
                Some(thing) => this.toggle_doc(thing, cx),
                None => cx.propagate(),
            }
        }))
}

/// The open place: its headings, and under them what is on its way, what it holds and what was
/// found inside files.
fn files(
    this: &mut Workspace,
    project: ProjectId,
    entries: Vec<Rc<Entry>>,
    (filled, may, width): (bool, bool, f32),
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    let page = tokens::page(p.mode);
    let inside = inside::render(this, &page, cx);
    // Nothing has that name, and that is no news beside what was found inside.
    let named = !entries.is_empty() || inside.is_none();
    let head = (!entries.is_empty()).then(|| rows::head(this, width, p, cx));
    let body = named.then(|| rows::body(this, entries, (filled, may, width), p, cx));
    let under = arriving(this, project, p, cx);
    let under = (!under.is_empty()).then(|| kit::card(&page).p(px(6.)).children(under));
    let screen = this.docs.as_ref()?;
    let (went, back) = screen.went;
    let from = if back { -SLIDE } else { SLIDE };
    let inner = div()
        .p(px(8.))
        .flex()
        .flex_col()
        .gap(px(14.))
        .children(under)
        .children(body)
        .children(inside)
        .with_animation(
            ("docs-went", went),
            Animation::new(Duration::from_millis(u64::from(motion::RISE)))
                .with_easing(motion::ease_standard),
            move |inner, t| {
                let left = px(motion::lerp(from, 0., t));
                inner.opacity(t).relative().left(left)
            },
        );
    let place = div()
        .id("docs-files")
        .debug_selector(|| "docs-files".to_owned())
        // A press beside the files lets go of what is picked.
        .on_click(cx.listener(|this, _, window, cx| {
            this.clear_doc_picks(window, cx);
        }))
        .child(inner);
    Some(
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .children(head.flatten())
            .child(kit::scrolled(&screen.walk.scroll, place)),
    )
}

/// How far a folder slides in when it opens.
const SLIDE: f32 = 18.;

#[cfg(test)]
mod tests;
