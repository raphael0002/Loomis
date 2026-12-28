//! What opens at a file: its menu, a new name for it, and the files deleted from a task or a
//! project.
use domain::{AttachmentId, file_rename};
use gpui_kit::{
    AnyElement, Bounds, Div, Entity, FocusHandle, Focusable, FontWeight, Pixels, Role,
    ScrollHandle, SharedString, Subscription, Window,
    component::input::{Input, InputEvent, InputState},
    deferred, div,
    prelude::*,
    transparent_black,
};
use protocol::{AttachTo, Op};

use super::{Act, Item, Workspace, card::tile, pressed, viewer::KEYS};
use crate::{
    icons::Icon,
    keys,
    scale::px,
    spots, theme,
    ui::{
        self,
        tokens::{self, PageColors},
    },
    views::{
        confirm::{self, Question},
        menu::{self, Mark, Menu},
        people::kit::{self, Ends},
        planning::size_text,
    },
};

/// The key context of a file that has the keyboard.
pub(super) const CARD: &str = "File";
const WIDTH: f32 = 240.;

pub(super) struct OpenMenu {
    item: Item,
    menu: Menu<AttachmentId>,
    at: Bounds<Pixels>,
    back: Option<FocusHandle>,
}

pub(super) struct Dialog {
    ends: Ends,
    back: Option<FocusHandle>,
    what: What,
}

enum What {
    Name {
        item: Item,
        input: Entity<InputState>,
        /// What was typed when it was refused.
        refused: Option<SharedString>,
        _typed: Subscription,
    },
    Trash(AttachTo, ScrollHandle),
}

impl Dialog {
    pub(super) const fn focus(&self) -> &FocusHandle {
        &self.ends.all
    }
}

impl Act {
    /// Its name, icon and keys.
    fn look(self) -> (&'static str, Icon, &'static str) {
        match self {
            Self::Open => ("Open", Icon::Eye, "Enter"),
            Self::Download => ("Download", Icon::Download, "Ctrl+S"),
            Self::OpenOutside => ("Open in its program", Icon::Outward, ""),
            Self::CopyPicture => ("Copy picture", Icon::Copy, ""),
            Self::CopyText => ("Copy text", Icon::Copy, ""),
            Self::CopyLink => ("Copy link", Icon::Link, ""),
            Self::Rename => ("Rename", Icon::Edit, ""),
            Self::Details => ("Details", Icon::About, ""),
            Self::Delete => ("Delete", Icon::Trash, "Delete"),
        }
    }
}

impl Workspace {
    /// Opens the menu of `item` at `at`, or at the control that was pressed.
    pub(in crate::views) fn open_file_menu(
        &mut self,
        item: &Item,
        at: Option<Bounds<Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(at) = at.or_else(|| pressed(window, cx)) else {
            return;
        };
        let back = window.focused(cx);
        let acts = self.menu_acts(item);
        let mut menu = Menu::new();
        menu.open(item.id, acts.len(), 0, window, cx);
        self.files.menu = Some(OpenMenu {
            item: item.clone(),
            menu,
            at,
            back,
        });
        cx.notify();
    }

    /// The rows of the menu; what the preview shows already is not offered in it.
    fn menu_acts(&self, item: &Item) -> Vec<Act> {
        let mut acts = self.file_acts(item);
        if self.files.viewer.is_some() {
            acts.retain(|act| !matches!(act, Act::Open | Act::Details | Act::Download));
        }
        acts
    }

    /// True if a menu or dialog of a file was open.
    pub(in crate::views) fn close_file_popup(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let menu = self.files.menu.take().map(|menu| menu.back);
        let back = menu.or_else(|| self.files.dialog.take().map(|dialog| dialog.back));
        let Some(back) = back else {
            return false;
        };
        match back {
            Some(back) => back.focus(window, cx),
            None => self.focus.focus(window, cx),
        }
        cx.notify();
        true
    }

    fn pick_from_file_menu(&mut self, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.files.menu.as_ref().map(|menu| menu.item.clone()) else {
            return;
        };
        self.close_file_popup(window, cx);
        self.act_on_file(&item, act, window, cx);
    }

    pub(super) fn ask_file_name(
        &mut self,
        item: &Item,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(item.name.clone()));
        let typed =
            cx.subscribe_in(
                &input,
                window,
                |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::PressEnter { .. } => this.save_file_name(window, cx),
                    InputEvent::Change | InputEvent::Focus | InputEvent::Blur => cx.notify(),
                },
            );
        let back = window.focused(cx);
        input.focus_handle(cx).focus(window, cx);
        self.files.dialog = Some(Dialog {
            ends: Ends::new(cx),
            back,
            what: What::Name {
                item: item.clone(),
                input,
                refused: None,
                _typed: typed,
            },
        });
        cx.notify();
    }

    fn save_file_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(What::Name {
            item,
            input,
            refused,
            ..
        }) = self.files.dialog.as_mut().map(|dialog| &mut dialog.what)
        else {
            return;
        };
        let typed = input.read(cx).value();
        let Ok(name) = file_rename(&item.name, &typed) else {
            *refused = Some(typed);
            return cx.notify();
        };
        let (id, same) = (item.id, name == item.name.as_ref());
        self.close_file_popup(window, cx);
        if same {
            return;
        }
        let text = format!("Renamed to {name}.");
        if let Some(step) = self.edit(vec![Op::RenameAttachment { id, name }], cx) {
            self.show_undo(text, step, cx);
        }
    }

    pub(in crate::views) fn open_file_trash(
        &mut self,
        of: AttachTo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (ends, back) = (Ends::new(cx), window.focused(cx));
        ends.first.focus(window, cx);
        self.files.dialog = Some(Dialog {
            ends,
            back,
            what: What::Trash(of, ScrollHandle::new()),
        });
        cx.notify();
    }

    /// The deleted files of a task or a project, by name.
    pub(in crate::views) fn trashed_files(&self, of: AttachTo) -> Vec<Item> {
        let model = self.engine.model();
        let (project, issue) = match of {
            AttachTo::Issue(issue) => match model.issue(issue) {
                Some(row) => (row.project, Some(issue)),
                None => return Vec::new(),
            },
            AttachTo::Project(project) => (project, None),
            AttachTo::Channel(_) => return Vec::new(),
        };
        let files = model.trashed(project, issue).into_iter();
        files.map(Item::stored).collect()
    }

    fn ask_erase(item: &Item, window: &mut Window, cx: &mut Context<Self>) {
        let question = Question {
            title: format!("Erase {} for good?", item.name),
            text: "It leaves the server at once and nobody can bring it back.".to_owned(),
            verb: "Erase",
            icon: Icon::Trash,
        };
        let (id, done) = (item.id, format!("Erased {}.", item.name));
        let yes = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            if this.send(vec![Op::EraseAttachment { id }], cx) {
                this.show_toast(done, cx);
            }
        };
        confirm::ask(question, yes, window, cx);
    }
}

/// The open menu and dialog, over everything but a question.
pub(in crate::views) fn layers(
    this: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> [Option<AnyElement>; 2] {
    [menu_layer(this, window, cx), dialog_layer(this, window, cx)]
}

fn step(this: &mut Workspace, forward: bool, window: &mut Window, cx: &mut Context<Workspace>) {
    if let Some(open) = &this.files.menu {
        open.menu.step(forward, window, cx);
    }
}

fn menu_layer(
    this: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let open = this.files.menu.as_ref()?;
    let acts = this.menu_acts(&open.item);
    let page = tokens::page(theme::palette(cx).mode);
    let rows = acts.into_iter().enumerate().map(|(at, act)| {
        let (name, icon, key) = act.look();
        let text = menu::Text {
            name: name.to_owned(),
            hint: keys::hint(key).to_owned(),
            mark: Mark::Icon(icon),
            danger: act == Act::Delete,
            ..menu::Text::default()
        };
        let id = format!("file-{}", name.to_lowercase().replace(' ', "-"));
        menu::item(id, open.menu.rows().get(at), text, false, &page).on_click(cx.listener(
            move |this, _, window, cx| {
                cx.stop_propagation();
                this.pick_from_file_menu(act, window, cx);
            },
        ))
    });
    let rows: Vec<_> = rows.collect();
    let panel = menu::surface("file-menu", open.item.name.clone(), WIDTH, &page, step, cx)
        .debug_selector(|| "file-menu".to_owned())
        // The keys of the page under the preview stay quiet, as in the preview itself.
        .when(this.files.viewer.is_some(), |panel| panel.key_context(KEYS))
        .on_mouse_down_out(cx.listener(|this, _, window, cx| {
            this.close_file_popup(window, cx);
        }))
        .child(menu::title(open.item.name.clone(), &page).truncate())
        .children(rows);
    let popup = spots::popup(open.at, WIDTH, panel, window);
    Some(deferred(popup).with_priority(1).into_any_element())
}

fn dialog_layer(
    this: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let page = tokens::page(theme::palette(cx).mode);
    let of = match &this.files.dialog.as_ref()?.what {
        What::Name { .. } => return name_dialog(this, &page, window, cx),
        What::Trash(of, _) => *of,
    };
    trash_dialog(this, of, &page, window, cx)
}

/// The title of a dialog, a line under it, and Close.
fn head(
    title: &'static str,
    line: SharedString,
    ends: &Ends,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let words = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(
            div()
                .text_size(px(17.))
                .line_height(px(24.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(div().text_size(px(12.5)).text_color(page.mu).child(line));
    div()
        .flex()
        .items_start()
        .pt(px(16.))
        .pl(px(20.))
        .pr(px(12.))
        .child(words)
        .child(
            kit::button("file-dialog-close", "Close", page, kit::close, cx)
                .track_focus(&ends.first)
                .size(px(32.))
                .px_0()
                .border_color(transparent_black())
                .bg(transparent_black())
                .child(ui::icon(Icon::Cancel, 15., page.mu)),
        )
}

fn name_dialog(
    this: &Workspace,
    page: &PageColors,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let dialog = this.files.dialog.as_ref()?;
    let What::Name {
        item,
        input,
        refused,
        ..
    } = &dialog.what
    else {
        return None;
    };
    let wrong = refused.as_ref() == Some(&input.read(cx).value());
    let edge = if wrong {
        page.bad_fg
    } else if input.focus_handle(cx).is_focused(window) {
        tokens::FOCUS_RING
    } else {
        page.b2
    };
    let field = kit::field_box(page)
        .debug_selector(|| "file-name".to_owned())
        .border_color(edge)
        .child(
            div().flex_1().min_w_0().child(
                Input::new(input)
                    .aria_label("Name of the file")
                    .appearance(false)
                    .px_0()
                    .py_0()
                    .text_size(px(13.5)),
            ),
        );
    let (hint, role, ink) = if wrong {
        let text = "Not a name a file can have here. Programs are refused.";
        (text, Role::Alert, page.bad_fg)
    } else {
        let text = "The ending stays when you leave it out.";
        (text, Role::Label, page.mu)
    };
    let hint = div()
        .id("file-name-hint")
        .role(role)
        .aria_label(hint)
        .text_size(px(12.5))
        .text_color(ink)
        .child(hint);
    let foot = div()
        .flex()
        .justify_end()
        .gap(px(10.))
        .py(px(12.))
        .px(px(16.))
        .border_t_1()
        .border_color(page.b1)
        .child(kit::button("file-name-cancel", "Cancel", page, kit::close, cx).child("Cancel"))
        .child(
            kit::primary(
                "file-name-save",
                "Rename",
                page,
                Workspace::save_file_name,
                cx,
            )
            .track_focus(&dialog.ends.last)
            .child("Rename"),
        );
    let body = div()
        .flex()
        .flex_col()
        .child(head(
            "Rename file",
            item.name.clone(),
            &dialog.ends,
            page,
            cx,
        ))
        .child(
            div()
                .px(px(20.))
                .pt(px(14.))
                .pb(px(18.))
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(field)
                .child(hint),
        )
        .child(foot);
    let frame = kit::Dialog {
        id: "file-name-dialog",
        label: "Rename file".into(),
        width: 440.,
        top: 0.2,
        stays: false,
    };
    Some(frame.show(&dialog.ends, body, page, window, cx))
}

fn trash_dialog(
    this: &mut Workspace,
    of: AttachTo,
    page: &PageColors,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let files = this.trashed_files(of);
    let erases = this.may_erase();
    let rows: Vec<_> = files
        .iter()
        .map(|item| trashed(this, item, erases, page, cx))
        .collect();
    let asking = this.confirming.is_some();
    let dialog = this.files.dialog.as_ref()?;
    let What::Trash(_, scroll) = &dialog.what else {
        return None;
    };
    let list = if rows.is_empty() {
        let line = "Files deleted here can be brought back from it.";
        kit::nothing("The trash is empty", line, page).into_any_element()
    } else {
        div()
            .id("trashed-files")
            .role(Role::List)
            .aria_label(format!("Deleted files, {}", rows.len()))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(scroll)
            .px(px(12.))
            .py(px(8.))
            .children(rows)
            .into_any_element()
    };
    let line = "They are erased for good once this workspace's time for the trash is over.";
    let foot = div()
        .flex()
        .justify_end()
        .py(px(12.))
        .px(px(16.))
        .border_t_1()
        .border_color(page.b1)
        .child(
            kit::button("file-trash-done", "Done", page, kit::close, cx)
                .track_focus(&dialog.ends.last)
                .child("Done"),
        );
    let body = div()
        .min_h_0()
        .flex()
        .flex_col()
        .child(head("Deleted files", line.into(), &dialog.ends, page, cx))
        .child(list)
        .child(foot);
    let frame = kit::Dialog {
        id: "file-trash-dialog",
        label: "Deleted files".into(),
        width: 560.,
        top: 0.12,
        // A press on the question over it is not a press beside it.
        stays: asking,
    };
    Some(frame.show(&dialog.ends, body, page, window, cx))
}

fn trashed(
    this: &mut Workspace,
    item: &Item,
    erases: bool,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let art = tile(this, item, (34., 8.), page, cx);
    let may = this.may_change_file(item);
    let selector = format!("trashed-{}", item.name);
    let by = item.by.and_then(|by| {
        let model = this.engine.model();
        model.member(by).map(|member| member.name.clone())
    });
    let line = match by {
        Some(name) => format!("{}, added by {name}", size_text(item.size)),
        None => size_text(item.size),
    };
    let restore = may.then(|| {
        let (id, name) = (item.id, item.name.clone());
        let back = move |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
            this.restore_file(id, &name, cx);
        };
        let id = format!("restore-{}", item.id);
        kit::button(id, format!("Restore {}", item.name), page, back, cx)
            .h(px(30.))
            .child("Restore")
    });
    let erase = erases.then(|| {
        let gone = item.clone();
        let ask = move |_: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
            Workspace::ask_erase(&gone, window, cx);
        };
        let id = format!("erase-{}", item.id);
        kit::button(id, format!("Erase {} for good", item.name), page, ask, cx)
            .h(px(30.))
            .text_color(page.bad_fg)
            .child("Erase")
    });
    let words = div()
        .flex_1()
        .min_w_0()
        .child(
            div()
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .truncate()
                .child(item.name.clone()),
        )
        .child(
            div()
                .text_size(px(12.))
                .text_color(page.mu)
                .truncate()
                .child(line.clone()),
        );
    div()
        .id(SharedString::from(format!("trashed-{}", item.id)))
        .debug_selector(move || selector)
        .role(Role::ListItem)
        .aria_label(format!("{}, {line}", item.name))
        .min_h(px(50.))
        .px(px(8.))
        .flex()
        .items_center()
        .gap(px(10.))
        .child(art)
        .child(words)
        .children(restore)
        .children(erase)
        .into_any_element()
}
