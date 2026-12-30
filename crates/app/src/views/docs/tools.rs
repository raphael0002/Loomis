//! What stands around the list, as in Explorer: the commands, the address bar with the search, and
//! the status bar with the two looks.
use std::rc::Rc;

use domain::{FileKind, ProjectId, UserId};
use gpui_kit::{
    ClickEvent, Div, FocusHandle, Role, Toggled, Window,
    component::{Disableable as _, button::ButtonVariants as _},
    div,
    prelude::*,
};

use super::{
    super::{
        Workspace,
        files::{Act, On},
        planning::size_text,
        sprints::{
            kit,
            menu::{self, Look as MenuLook, Mark, Row},
            picks::glyph,
        },
    },
    COLUMNS, Column, Entry, Look, Place, name, tree,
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
            if matches!(screen.place, Place::Trash | Place::Recent) {
                screen.place = Place::In(None);
            }
            cx.notify();
        }
    }
}

/// New folder and Upload, for those who may.
fn main(this: &mut Workspace, p: &Palette, cx: &mut Context<Workspace>) -> Option<Div> {
    let page = tokens::page(p.mode);
    let screen = this.docs.as_ref()?;
    let [new, upload, ..] = screen.buttons.clone();
    let look = MenuLook {
        title: "Upload".into(),
        width: 210.,
        right: false,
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
            .flex_none()
            .flex()
            .gap(px(8.))
            .child(div().relative().child(upload).children(menu))
            .child(new),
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
    let button = ui::Button::new(id)
        .debug_selector(move || id.to_owned())
        .ghost()
        .accessibility_label(name)
        .track_focus(focus)
        .flex_none()
        .h(px(34.))
        .px(px(9.))
        .rounded(px(8.))
        .gap(px(6.))
        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
            this.press_menu(&id.into(), event, window, cx);
        }))
        .child(ui::words(text))
        .child(ui::icon(Icon::ChevronDown, 11., page.mu));
    div().relative().flex_none().child(button).children(menu)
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

fn sorting(this: &mut Workspace, p: &Palette, cx: &mut Context<Workspace>) -> Option<Div> {
    let screen = this.docs.as_ref()?;
    let (by, focus) = (screen.look.sort.0, screen.buttons[4].clone());
    let row = |(column, name, _): (Column, &'static str, f32)| {
        Row::new(name, move |this, _, cx| this.sort_docs(column, cx)).on(column == by)
    };
    let rows = COLUMNS.map(row).into();
    let name = COLUMNS.iter().find(|(column, ..)| *column == by)?.1;
    let names = ("docs-sort", "Sort by", format!("Sort: {name}"));
    Some(choice(this, names, &focus, rows, p, cx))
}

/// Details or large icons.
fn looks(
    this: &Workspace,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<impl IntoElement + use<>> {
    let page = tokens::page(p.mode);
    let screen = this.docs.as_ref()?;
    let views = [
        (false, "docs-list-view", "Details", Icon::List),
        (true, "docs-grid-view", "Large icons", Icon::Project),
    ];
    let views = views.into_iter().zip(&screen.views);
    let views = views.map(|((grid, id, name, icon), focus)| {
        let on = grid == screen.look.grid;
        segmented::tab(id.into(), name, on, focus, Size::Small, p.mode)
            .role(Role::Button)
            .aria_toggled(Toggled::from(on))
            .w(px(28.))
            .px_0()
            .rounded(px(6.))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.look_docs(|look| look.grid = grid, cx);
            }))
            .child(ui::icon(icon, 15., if on { page.tx } else { page.mu }))
    });
    let views: Vec<_> = views.collect();
    Some(
        segmented::track("docs-views", "View", Size::Small, p.mode)
            .role(Role::Group)
            .children(views),
    )
}

/// What is picked, for the commands.
fn picked(this: &Workspace) -> Option<On> {
    match this.docs.as_ref()?.walk.picked.as_slice() {
        [] => None,
        [thing] => name::on(this, *thing),
        things => Some(On::Many(things.to_vec())),
    }
}

/// A command of the bar; without a press it is there but does nothing.
fn command(id: String, label: &str, icon: Icon, can: bool, page: &PageColors) -> ui::Button {
    glyph(id.into(), label.to_owned(), icon, page)
        .size(px(34.))
        .disabled(!can)
        .when(!can, |button| button.opacity(0.4))
}

fn rule(page: &PageColors) -> Div {
    div()
        .flex_none()
        .mx(px(4.))
        .w(px(1.))
        .h(px(20.))
        .bg(page.b2)
}

/// New folder and Upload, what can be done with what is picked, then Sort, the filters and the
/// details.
pub(super) fn commands(
    this: &mut Workspace,
    project: ProjectId,
    (may, filled, wide): (bool, bool, bool),
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let main = may.then(|| main(this, p, cx)).flatten();
    let bar = div()
        .flex_none()
        .px(px(10.))
        .py(px(8.))
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(4.))
        .border_b_1()
        .border_color(page.line)
        .when_some(main, |bar, main| {
            bar.child(main).when(filled, |bar| bar.child(rule(&page)))
        });
    if !filled {
        return bar.when(!may, Styled::hidden);
    }
    let on = picked(this);
    let can = on.as_ref().map_or_else(Vec::new, |on| this.acts_on(on));
    let trash = this.in_docs_trash();
    let cuts = !trash && may;
    let (cut, held) = (cuts && on.is_some(), this.may_paste_docs());
    let cutting = cuts.then(|| {
        let cut = command("docs-cut".into(), "Cut, Ctrl+X", Icon::Scissors, cut, &page)
            .on_click(cx.listener(|this, _, _, cx| this.cut_docs(cx)));
        let paste = command(
            "docs-paste".into(),
            "Paste, Ctrl+V",
            Icon::Paste,
            held,
            &page,
        )
        .on_click(cx.listener(|this, _, window, cx| {
            let item = cx.read_from_clipboard();
            this.paste_docs(item.as_ref(), window, cx);
        }));
        div().flex().gap(px(4.)).child(cut).child(paste)
    });
    let shown: &[Act] = match (trash, may) {
        (true, _) => &[Act::Restore, Act::Erase],
        (_, true) => &[
            Act::Rename,
            Act::Move,
            Act::CopyLink,
            Act::Download,
            Act::Delete,
        ],
        _ => &[Act::CopyLink, Act::Download],
    };
    let acts = shown.iter().map(|act| {
        let act = *act;
        let (name, icon, keys) = act.look();
        let label = if keys.is_empty() {
            name.to_owned()
        } else {
            format!("{name}, {keys}")
        };
        let on = on.clone().filter(|_| can.contains(&act));
        let id = format!("docs-act-{}", act.slug());
        let button = command(id, &label, icon, on.is_some(), &page);
        let button = button.when_some(on, |button, on| {
            button.on_click(cx.listener(move |this, event, window, cx| {
                spots::click(event);
                this.act_on(&on, act, window, cx);
            }))
        });
        div().flex_none().child(button).child(spots::spot(None))
    });
    let acts: Vec<_> = acts.collect();
    let sort = sorting(this, p, cx);
    let kinds = kind_filter(this, p, cx);
    let people = person_filter(this, project, p, cx);
    let bare = (this.docs.as_ref()).is_some_and(|screen| screen.look.bare);
    let said = if bare {
        "Show the details pane"
    } else {
        "Hide the details pane"
    };
    let details = wide.then(|| {
        glyph(
            "docs-details".into(),
            said.to_owned(),
            Icon::TaskDetails,
            &page,
        )
        .size(px(34.))
        .when(!bare, |button| button.bg(page.hov))
        .on_click(cx.listener(|this, _, _, cx| {
            this.look_docs(|look| look.bare = !look.bare, cx);
        }))
    });
    bar.children(cutting)
        .children(acts)
        .child(rule(&page))
        .children(sort)
        .child(kinds)
        .child(people)
        .child(div().flex_1())
        .children(details)
}

/// Back, Forward and Up, where the page is, and the search.
pub(super) fn address(
    this: &mut Workspace,
    (project, may): (ProjectId, bool),
    window: &Window,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    let page = tokens::page(p.mode);
    let screen = this.docs.as_ref()?;
    let (back, ahead) = (!screen.back.is_empty(), !screen.ahead.is_empty());
    let up = matches!(screen.place, Place::In(Some(_)));
    let search = screen.search.clone();
    let turn = |id: &str, label, icon, can| command(id.to_owned(), label, icon, can, &page);
    let back = turn("docs-back", "Back, Alt+Left", Icon::ArrowLeft, back).on_click(cx.listener(
        |this, _, window, cx| {
            this.turn_docs(true, window, cx);
        },
    ));
    let ahead = turn("docs-ahead", "Forward, Alt+Right", Icon::ArrowRight, ahead).on_click(
        cx.listener(|this, _, window, cx| {
            this.turn_docs(false, window, cx);
        }),
    );
    let up = turn("docs-up", "Up, Backspace", Icon::ArrowUp, up)
        .on_click(cx.listener(|this, _, window, cx| this.docs_up(window, cx)));
    let crumbs = tree::crumbs(this, project, may, p, cx);
    let names = (
        "docs-search",
        "Search names in all folders, and words inside files",
    );
    let search = kit::search_field(names, (&search, 240.), window, &page, cx)
        .h(px(34.))
        .rounded(px(8.))
        .flex_grow(0.)
        .flex_basis(px(240.));
    Some(
        div()
            .flex_none()
            .px(px(10.))
            .py(px(8.))
            .flex()
            .items_center()
            .gap(px(4.))
            .border_b_1()
            .border_color(page.line)
            .child(back)
            .child(ahead)
            .child(up)
            .child(crumbs)
            .child(div().w(px(4.)).flex_none())
            .child(search),
    )
}

/// How much is listed and picked, and the two looks.
pub(super) fn status(
    this: &Workspace,
    entries: &[Rc<Entry>],
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    let page = tokens::page(p.mode);
    let screen = this.docs.as_ref()?;
    let count = match (screen.searches(), entries.len()) {
        (true, 1) => "1 found".to_owned(),
        (true, count) => format!("{count} found"),
        (false, 1) => "1 item".to_owned(),
        (false, count) => format!("{count} items"),
    };
    let is_picked = |entry: &&Rc<Entry>| screen.walk.picked.contains(&entry.thing);
    let picked: Vec<_> = entries.iter().filter(is_picked).collect();
    let words = match picked.len() {
        1 => "1 item selected".to_owned(),
        count => format!("{count} items selected"),
    };
    // As in Explorer, folders do not say how much is in them.
    let words = if picked.iter().all(|entry| entry.item.is_some()) {
        let bytes: u64 = picked.iter().map(|entry| entry.size).sum();
        format!("{words}, {}", size_text(bytes))
    } else {
        words
    };
    let say = |id: &'static str, words: String| {
        div()
            .id(id)
            .role(Role::Status)
            .aria_label(words.clone())
            .flex_none()
            .child(words)
    };
    Some(
        div()
            .flex_none()
            .h(px(36.))
            .pl(px(16.))
            .pr(px(8.))
            .flex()
            .items_center()
            .gap(px(16.))
            .border_t_1()
            .border_color(page.line)
            .text_size(px(12.))
            .text_color(page.mu)
            .child(say("docs-count", count))
            .when(!picked.is_empty(), |bar| {
                bar.child(say("docs-picked", words))
            })
            .child(div().flex_1())
            .children(looks(this, p, cx)),
    )
}
