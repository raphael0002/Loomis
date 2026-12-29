//! What stands over the list: New folder and Upload, the way to the open folder, the filters, the
//! search and the two looks; and the bar for the picked things over the page's foot.
use std::rc::Rc;

use domain::{FileKind, ProjectId, UserId};
use gpui_kit::{
    AnyElement, ClickEvent, Div, FocusHandle, FontWeight, Role, SharedString, Stateful, Toggled,
    Window, component::button::ButtonVariants as _, div, prelude::*,
};

use super::{
    super::{
        Workspace,
        files::On,
        sprints::{
            kit,
            menu::{self, Look as MenuLook, Mark, Row},
            picks::glyph,
        },
    },
    COLUMNS, Column, Entry, Look, Place, Thing, tree,
};
use crate::{
    components::segmented::{self, Size},
    icons::Icon,
    motion,
    scale::px,
    spots,
    theme::Palette,
    ui::{self, tokens},
};

/// The kinds one can filter by.
const KINDS: [(FileKind, &str); 8] = [
    (FileKind::Picture, "Pictures"),
    (FileKind::Pdf, "PDFs"),
    (FileKind::Word, "Word"),
    (FileKind::Excel, "Excel"),
    (FileKind::PowerPoint, "PowerPoint"),
    (FileKind::Text, "Text and code"),
    (FileKind::Video, "Videos"),
    (FileKind::Sound, "Sound"),
];

impl Workspace {
    /// Whether the project has any folder or document, one in the trash too.
    pub(super) fn docs_are_filled(&self, project: ProjectId) -> bool {
        let model = self.engine.model();
        model.folders(project).iter().next().is_some()
            || !model.documents(project).is_empty()
            || !model.trashed(project, None).is_empty()
    }

    /// Changes how the page shows its things, and keeps that for this project.
    fn look_docs(&mut self, change: impl FnOnce(&mut Look), cx: &mut Context<Self>) {
        let Some(screen) = &mut self.docs else { return };
        change(&mut screen.look);
        let look = screen.look.number();
        let kept = screen.of.map(|of| self.prefs.set_docs_look(of, look));
        if let Some(Err(error)) = kept {
            self.show_toast(format!("Loomis could not keep that: {error}"), cx);
        }
        cx.notify();
    }

    /// Sorts by `column`, or turns the order when it does already.
    pub(super) fn sort_docs(&mut self, column: Column, cx: &mut Context<Self>) {
        self.look_docs(
            |look| {
                let (by, down) = look.sort;
                // Names and people read from A; dates and sizes from the high end.
                let first = matches!(column, Column::Added | Column::Size);
                look.sort = (column, if by == column { !down } else { first });
            },
            cx,
        );
    }

    fn filter_docs(
        &mut self,
        change: impl FnOnce(&mut Option<FileKind>, &mut Option<UserId>),
        cx: &mut Context<Self>,
    ) {
        if let Some(screen) = &mut self.docs {
            change(&mut screen.kind, &mut screen.person);
            screen.walk.picked.clear();
            if screen.place == Place::Trash {
                screen.place = Place::In(None);
            }
            cx.notify();
        }
    }
}

/// New folder and Upload, for those who may.
pub(super) fn main(
    this: &mut Workspace,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let page = tokens::page(p.mode);
    let screen = this.docs.as_ref()?;
    let [new, upload, ..] = screen.buttons.clone();
    let look = MenuLook {
        title: "Upload".into(),
        width: 210.,
        right: true,
        under: 36.,
    };
    let rows = |_: &Workspace| {
        let row = |name, icon, folders| {
            Row::new(name, move |this, window, cx| {
                this.pick_docs(folders, window, cx);
            })
            .mark(Mark::Icon(icon))
        };
        vec![
            row("Files\u{2026}", Icon::Doc, false),
            row("Whole folders\u{2026}", Icon::Folder, true),
        ]
    };
    let menu = menu::under(this, "docs-upload", &look, rows, p, cx);
    let new = ui::outlined("docs-new-folder", "New folder", &new, p)
        .px(px(12.))
        .rounded(px(10.))
        .border_color(page.b2)
        .gap(px(7.))
        .on_click(cx.listener(|this, _, window, cx| {
            if let Some(project) = this.selected {
                let parent = this.docs_folder();
                this.ask_new_folder(project, parent, window, cx);
            }
        }))
        .child(ui::icon(Icon::Folder, 15., page.tx))
        .child(ui::words("New folder"));
    let upload = ui::primary("docs-upload", "Upload", &upload, p)
        .tooltip("Upload documents, or drop files and folders on this page")
        .gap(px(7.))
        .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
            this.press_menu(&"docs-upload".into(), event, window, cx);
        }))
        .child(ui::icon(Icon::Upload, 14., page.onpri))
        .child(ui::words("Upload"))
        .child(ui::icon(Icon::ChevronDown, 12., page.onpri));
    Some(
        div()
            .flex()
            .gap(px(10.))
            .child(new)
            .child(div().relative().child(upload).children(menu))
            .into_any_element(),
    )
}

/// A button that says what its menu is set to, with that menu.
fn choice(
    this: &mut Workspace,
    (id, name, text): (&'static str, &'static str, String),
    focus: &FocusHandle,
    rows: Vec<Row>,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let look = MenuLook {
        title: name.into(),
        width: 200.,
        right: false,
        under: 36.,
    };
    let menu = menu::under(this, id, &look, |_| rows, p, cx);
    let button = ui::outlined(id, name, focus, p)
        .px(px(12.))
        .rounded(px(10.))
        .border_color(page.b2)
        .gap(px(7.))
        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
            this.press_menu(&id.into(), event, window, cx);
        }))
        .child(ui::words(text))
        .child(ui::icon(Icon::ChevronDown, 12., page.tx));
    div().relative().child(button).children(menu)
}

fn kind_filter(this: &mut Workspace, p: &Palette, cx: &mut Context<Workspace>) -> Div {
    let Some(screen) = &this.docs else {
        return div();
    };
    let (now, focus) = (screen.kind, screen.buttons[2].clone());
    let row = |name: &'static str, kind: Option<FileKind>| {
        Row::new(name, move |this, _, cx| {
            this.filter_docs(|of, _| *of = kind, cx);
        })
        .on(kind == now)
    };
    let mut rows = vec![row("Any type", None)];
    rows.extend(KINDS.map(|(kind, name)| row(name, Some(kind))));
    let text = KINDS.iter().find(|(kind, _)| Some(*kind) == now);
    let text = text.map_or("Type", |(_, name)| name).to_owned();
    choice(this, ("docs-kind", "Type", text), &focus, rows, p, cx)
}

/// The people who added documents here.
fn person_filter(
    this: &mut Workspace,
    project: ProjectId,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let Some(screen) = &this.docs else {
        return div();
    };
    let (now, focus) = (screen.person, screen.buttons[3].clone());
    let mut people: Vec<(String, UserId)> = {
        let model = this.engine.model();
        let files = model.documents(project).into_iter();
        let by: std::collections::HashSet<_> = files.map(|file| file.uploader).collect();
        let by = by.into_iter().filter_map(|user| model.member(user));
        by.map(|member| (member.name.clone(), member.user))
            .collect()
    };
    people.sort();
    let text = people.iter().find(|(_, user)| Some(*user) == now);
    let text = text.map_or_else(|| "Owner".to_owned(), |(name, _)| name.clone());
    let row = |name: String, user: Option<UserId>| {
        Row::new(name, move |this, _, cx| {
            this.filter_docs(|_, of| *of = user, cx);
        })
        .on(user == now)
    };
    let mut rows = vec![row("Anyone".to_owned(), None)];
    rows.extend(people.into_iter().map(|(name, user)| row(name, Some(user))));
    let names = ("docs-person", "Owner", text);
    choice(this, names, &focus, rows, p, cx)
}

/// Cards have no headings to sort by.
fn sorting(this: &mut Workspace, p: &Palette, cx: &mut Context<Workspace>) -> Option<Div> {
    let screen = this.docs.as_ref().filter(|screen| screen.look.grid)?;
    let (by, focus) = (screen.look.sort.0, screen.buttons[4].clone());
    let row = |(column, name, _): (Column, &'static str, f32)| {
        Row::new(name, move |this, _, cx| this.sort_docs(column, cx)).on(column == by)
    };
    let rows = COLUMNS.map(row).into();
    let name = COLUMNS.iter().find(|(column, ..)| *column == by)?.1;
    let names = ("docs-sort", "Sort by", format!("Sort: {name}"));
    Some(choice(this, names, &focus, rows, p, cx))
}

/// List or Grid.
fn looks(
    this: &Workspace,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<impl IntoElement + use<>> {
    let page = tokens::page(p.mode);
    let screen = this.docs.as_ref()?;
    let views = [
        (false, "docs-list-view", "List", Icon::List),
        (true, "docs-grid-view", "Grid", Icon::Project),
    ];
    let views = views.into_iter().zip(&screen.views);
    let views = views.map(|((grid, id, name, icon), focus)| {
        let on = grid == screen.look.grid;
        segmented::tab(id.into(), name, on, focus, Size::Small, p.mode)
            .role(Role::Button)
            .aria_toggled(Toggled::from(on))
            .w(px(32.))
            .px_0()
            .rounded(px(8.))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.look_docs(|look| look.grid = grid, cx);
            }))
            .child(ui::icon(icon, 15., if on { page.tx } else { page.mu }))
    });
    let views: Vec<_> = views.collect();
    Some(
        segmented::track("docs-views", "View", Size::Large, p.mode)
            .role(Role::Group)
            .children(views),
    )
}

/// Where the page is and how much it lists, then the filters, the search, and List or Grid.
pub(super) fn toolbar(
    this: &mut Workspace,
    (project, may, count): (ProjectId, bool, usize),
    beside: bool,
    window: &Window,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let kinds = kind_filter(this, p, cx);
    let people = person_filter(this, project, p, cx);
    let sort = sorting(this, p, cx);
    let looks = looks(this, p, cx);
    let Some(screen) = &this.docs else {
        return div();
    };
    // Nothing to search, filter or sort.
    let bare = count == 0 && !screen.searches() && !matches!(screen.place, Place::In(Some(_)));
    let count = match (screen.searches(), count) {
        (true, 1) => "1 found".to_owned(),
        (true, count) => format!("{count} found"),
        (false, 1) => "1 item".to_owned(),
        (false, count) => format!("{count} items"),
    };
    let search = kit::search_field(
        (
            "docs-search",
            "Search names in all folders, and words inside files",
        ),
        (&screen.search, 210.),
        window,
        &page,
        cx,
    );
    let trash = screen.place == Place::Trash;
    // The tree beside the list has it otherwise.
    let to_trash = (!beside).then(|| {
        glyph(
            "docs-to-trash".into(),
            "Trash".to_owned(),
            Icon::Trash,
            &page,
        )
        .when(trash, |button| button.bg(page.hov))
        .on_click(cx.listener(move |this, _, window, cx| {
            let to = if trash { Place::In(None) } else { Place::Trash };
            this.show_docs_at(to, window, cx);
        }))
    });
    let place = div()
        .flex_1()
        .min_w(px(180.))
        .flex()
        .items_center()
        .gap(px(10.))
        .child(tree::crumbs(this, project, may, &page, cx))
        .child(
            div()
                .id("docs-count")
                .role(Role::Status)
                .aria_label(count.clone())
                .flex_none()
                .text_size(px(12.5))
                .text_color(page.mu)
                .child(count),
        );
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(10.))
        .child(place)
        .when(!bare, |bar| {
            bar.child(kinds)
                .child(people)
                .children(sort)
                .child(search)
                .children(looks)
        })
        .children(to_trash)
}

/// "2 selected" and what can be done with them; a thing that left the page is let go.
pub(super) fn bulk(
    this: &mut Workspace,
    entries: &[Rc<Entry>],
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<Stateful<Div>> {
    let page = tokens::page(p.mode);
    let screen = this.docs.as_mut()?;
    if screen.walk.picked.is_empty() {
        return None;
    }
    let listed: std::collections::HashSet<Thing> =
        entries.iter().map(|entry| entry.thing).collect();
    screen.walk.picked.retain(|thing| listed.contains(thing));
    let things = screen.walk.picked.clone();
    let count = things.len();
    if count == 0 {
        return None;
    }
    let on = On::Many(things);
    let actions = this.acts_on(&on).into_iter().map(|act| {
        let (name, icon, _) = act.look();
        let id = SharedString::from(format!("docs-bulk-{}", act.slug()));
        let selector = id.to_string();
        let on = on.clone();
        let ink = if act.is_danger() {
            page.bad_fg
        } else {
            page.tx
        };
        let button = ui::Button::new(id)
            .debug_selector(move || selector.clone())
            .ghost()
            .accessibility_label(name)
            .flex_none()
            .h(px(32.))
            .px(px(10.))
            .gap(px(6.))
            .rounded(px(9.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(ink)
            .child(ui::icon(icon, 14., ink))
            .child(ui::words(name))
            .on_click(cx.listener(move |this, event, window, cx| {
                spots::click(event);
                this.act_on(&on, act, window, cx);
            }));
        div().flex_none().child(button).child(spots::spot(None))
    });
    let actions: Vec<_> = actions.collect();
    let clear = glyph(
        "docs-bulk-clear".into(),
        "Clear selection, Esc".to_owned(),
        Icon::X,
        &page,
    )
    .size(px(32.))
    .on_click(cx.listener(|this, _, window, cx| {
        this.clear_doc_picks(window, cx);
    }));
    let names = ("docs-bulk", "docs-picked", "Selected documents");
    let bar = ui::bulk_bar(names, count, actions, clear, &page).shadow(ui::lifted(p));
    Some(
        div()
            .id("docs-bulk-in")
            .child(motion::pop_in("docs-bulk-rise", bar)),
    )
}
