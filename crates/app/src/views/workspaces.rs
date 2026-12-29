//! The workspaces this person is in: the list, going to another one, making one and renaming the
//! open one. The server says which there are; until it answers, only the open one is known.
use std::sync::Arc;

use client::{AuthError, Connection, Prefs};
use domain::{
    PictureId, WorkspaceId, can_create_workspace, can_run_workspace, usual_look, week_start,
    workspace_name,
};
use gpui_kit::{
    AnyView, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, ImageSource, RenderImage,
    Role, SharedString, Subscription, Window, actions,
    component::input::{Input, InputEvent, InputState},
    div, img,
    prelude::*,
};
use protocol::{MyWorkspace, Op};

use super::{
    CreateWorkspace, Dismiss, FocusNext, FocusPrevious, Workspace, WorkspaceEvent,
    chat::Tab,
    confirm::{self, Question},
    crop::{self, Crop, Cut, For, Opened},
    people::kit,
    planning::today,
    shapes::LookPick,
};
use crate::{
    icons::Icon,
    links::{To, Waiting},
    scale::px,
    theme,
    ui::{
        self, pictures,
        tokens::{self, PageColors},
    },
};

actions!(loomis, [SubmitWorkspace]);

/// The dialog's key context; `Input` keeps the single-key shortcuts quiet, as in New project.
pub(super) const CONTEXT: &str = "NewWorkspace Input";

/// One workspace as the switchers list it.
pub(super) struct Space {
    pub(super) id: WorkspaceId,
    pub(super) name: SharedString,
    pub(super) current: bool,
    picture: Option<PictureId>,
    look: Option<u8>,
}

impl Space {
    pub(super) fn worn(&self) -> u8 {
        self.look.unwrap_or_else(|| usual_look(self.id))
    }

    /// Its picture, or the look it wears without one; `size` px wide with corners of `round` px.
    pub(super) fn mark(&self, size: f32, round: f32) -> Div {
        pictures::look(self.worn(), size, round).children(pictures::picture(
            self.picture,
            size,
            round,
        ))
    }
}

impl Workspace {
    /// This person's workspaces, the oldest first; the open one is always among them.
    pub(super) fn spaces(&self) -> Vec<Space> {
        let open = self.engine.workspace();
        let known = |space: &MyWorkspace| Space {
            id: space.id,
            name: space.name.clone().into(),
            current: false,
            picture: space.picture,
            look: space.look,
        };
        let row = {
            let model = self.engine.model();
            model.workspace().map(|row| (row.picture, row.look))
        };
        let (picture, look) = row.unwrap_or_default();
        let mut spaces: Vec<_> = (self.workspaces.iter())
            .filter(|space| space.id != open)
            .map(known)
            .collect();
        spaces.push(Space {
            id: open,
            name: self.title.clone(),
            current: true,
            picture,
            look,
        });
        // The ids carry the time they were made.
        spaces.sort_by_key(|space| space.id.as_uuid());
        spaces
    }

    /// The open workspace, as the switchers list it.
    pub(super) fn open_space(&self) -> Option<Space> {
        self.spaces().into_iter().find(|space| space.current)
    }

    /// Whether this person may make another; until the server listed theirs, it decides.
    pub(super) fn may_create_workspace(&self) -> bool {
        let roles: Vec<_> = self.workspaces.iter().map(|space| space.role).collect();
        roles.is_empty() || can_create_workspace(&roles)
    }

    pub(crate) const fn title(&self) -> &SharedString {
        &self.title
    }

    pub(crate) const fn prefs(&self) -> &Prefs {
        &self.prefs
    }

    pub(crate) fn workspaces(&self) -> &[MyWorkspace] {
        &self.workspaces
    }

    pub(crate) fn know_workspaces(&mut self, list: Vec<MyWorkspace>, cx: &mut Context<Self>) {
        if self.workspaces != list {
            self.workspaces = list;
            self.fetch_pictures(cx);
            cx.notify();
        }
    }

    /// Asks the server again. Without an answer the list stays as it was.
    pub(super) fn load_workspaces(&self, window: &mut Window, cx: &mut Context<Self>) {
        let asked = self
            .engine
            .ask(async move |auth, token, _| auth.me(&token).await);
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(me)) = asked.await {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.know_workspaces(me.workspaces, cx);
                    this.renew_workspace_menu(window, cx);
                    this.follow_link(window, cx);
                });
            }
        })
        .detach();
    }

    /// One more look for the place of the link that waits.
    pub(crate) fn look_for_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let loaded = {
            let model = self.engine.model();
            model.member(model.me()).is_some()
        };
        // Someone may only have asked for the window.
        if loaded && self.connection == Connection::Online && cx.has_global::<Waiting>() {
            let waiting = cx.global_mut::<Waiting>();
            waiting.looks = waiting.looks.saturating_add(1);
            let first = waiting.looks == 1;
            let to = waiting.link.as_ref().map(|link| link.workspace);
            let known = to.is_none_or(|to| {
                to == self.engine.workspace() || self.workspaces.iter().any(|w| w.id == to)
            });
            // Just joined, on the page of its invitation.
            if first && !known {
                self.load_workspaces(window, cx);
            }
        }
        self.follow_link(window, cx);
    }

    /// Goes where the link that waits leads, once this device knows the place.
    pub(super) fn follow_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let waiting = cx.try_global::<Waiting>();
        let waiting = waiting.and_then(|link| Some((link.link.clone()?, link.looks)));
        let Some((link, looks)) = waiting else {
            return;
        };
        let over = looks >= Waiting::LOOKS;
        if link.workspace != self.engine.workspace() {
            if self.workspaces.iter().any(|to| to.id == link.workspace) {
                return self.go_to_workspace(link.workspace, window, cx);
            }
            if over {
                cx.global_mut::<Waiting>().link = None;
                self.show_toast("That link is for a workspace you are not in.", cx);
            }
            return;
        }
        let monday = week_start(today());
        match link.to {
            To::Inbox => {
                self.open_inbox(window, cx);
                self.show_chat_tab(Tab::Activity, window, cx);
            }
            To::Chat => {
                self.open_inbox(window, cx);
                self.show_chat_tab(Tab::Messages, window, cx);
            }
            To::Timesheet => self.open_week(monday, false, window, cx),
            To::Approvals => self.open_week(monday, true, window, cx),
            To::File(id) => {
                if !self.follow_file_link(id, window, cx) {
                    if !over {
                        return;
                    }
                    self.show_toast("That file was deleted, or is not yours to see.", cx);
                }
            }
            To::Folder(id) => {
                if !self.follow_folder_link(id, window, cx) {
                    if !over {
                        return;
                    }
                    self.show_toast("That folder was deleted, or is not yours to see.", cx);
                }
            }
            To::Channel(id) => {
                let here = self.engine.model().channel(id).is_some();
                if here {
                    self.open_channel(id, window, cx);
                } else if over {
                    self.show_toast("That channel was archived, or is not yours to read.", cx);
                } else {
                    return;
                }
            }
            To::Task(key) => {
                let found = {
                    let model = self.engine.model();
                    let id = model.issue_by_key(&key);
                    id.and_then(|id| Some((id, model.issue(id)?.project)))
                };
                match found {
                    Some((issue, project)) => {
                        self.close_inbox(window, cx);
                        self.select_project(project, window, cx);
                        self.open_panel(issue, window, cx);
                    }
                    None if over => {
                        self.show_toast(format!("{key} is archived, or not yours to see."), cx);
                    }
                    None => return,
                }
            }
        }
        cx.global_mut::<Waiting>().link = None;
    }

    /// Opens another workspace in this window.
    pub(super) fn go_to_workspace(
        &mut self,
        id: WorkspaceId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_menus(window, cx);
        let to = self.workspaces.iter().find(|space| space.id == id);
        if let Some(to) = to.filter(|_| id != self.engine.workspace()) {
            self.leave_for(to.clone(), window, cx);
        }
    }

    /// Opens `to`, after a question when files are still being sent from here.
    fn leave_for(&self, to: MyWorkspace, window: &mut Window, cx: &mut Context<Self>) {
        let Some(files) = self.files_on_the_way() else {
            return cx.emit(WorkspaceEvent::Open(to));
        };
        self.load_workspaces(window, cx);
        // It is looked at again and again, and would ask as often.
        let has_link = cx.has_global::<Waiting>();
        let link = has_link.then(|| cx.global_mut::<Waiting>().link.take());
        let question = Question {
            title: format!("Open {}?", to.name),
            text: files,
            verb: "Open",
            icon: Icon::Upload,
        };
        let yes = move |_: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            if let Some(link) = link {
                cx.global_mut::<Waiting>().link = link;
            }
            cx.emit(WorkspaceEvent::Open(to));
        };
        confirm::ask(question, yes, window, cx);
    }

    pub(super) fn create_workspace(
        &mut self,
        _: &CreateWorkspace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.may_create_workspace() {
            self.show_toast(REFUSED, cx);
            return;
        }
        self.close_menus(window, cx);
        let dialog = cx.new(|cx| NewWorkspace::new(window, cx));
        cx.subscribe_in(&dialog, window, |this, dialog, new: &New, window, cx| {
            this.make_workspace(dialog, new.clone(), window, cx);
        })
        .detach();
        self.dialog = Some(dialog.into());
        cx.notify();
    }

    /// Makes the workspace and opens it, unless the dialog was closed meanwhile.
    fn make_workspace(
        &self,
        dialog: &Entity<NewWorkspace>,
        new: New,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let making = self.engine.ask(async move |auth, token, _| {
            let made = (auth.create_workspace(&token, &new.name, Some(new.look))).await?;
            if let Some(picture) = new.picture {
                // It is there and wears its shape: the picture can be chosen again in Settings.
                let _ = auth.set_workspace_picture(&token, made.id, picture).await;
            }
            Ok(made)
        });
        let dialog = dialog.clone();
        cx.spawn_in(window, async move |this, cx| {
            let Ok(made) = making.await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                let waiting = (this.dialog.as_ref())
                    .is_some_and(|open: &AnyView| open.entity_id() == dialog.entity_id());
                match made {
                    Ok(made) if waiting => {
                        this.dialog = None;
                        this.leave_for(made, window, cx);
                    }
                    Ok(_) => this.load_workspaces(window, cx),
                    Err(error) => dialog.update(cx, |dialog, cx| {
                        dialog.busy = false;
                        dialog.error = Some(refusal(&error));
                        cx.notify();
                    }),
                }
            });
        })
        .detach();
    }

    /// The name on screen follows the workspace's own, whoever changed it.
    pub(super) fn follow_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.engine.model().workspace().map(|row| row.name.clone());
        let Some(name) = name.filter(|name| *name != *self.title) else {
            return;
        };
        self.title = name.into();
        let field = self.people.as_ref().and_then(|people| people.name.as_ref());
        if let Some(field) = field.map(|field| field.input.clone())
            && !field.focus_handle(cx).is_focused(window)
        {
            let name = self.title.clone();
            field.update(cx, |field, cx| field.set_value(name, window, cx));
        }
    }

    /// Settings' field for the workspace's name; `None` for people who may not change it.
    pub(super) fn name_field(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<NameField> {
        let actor = self.engine.model().actor(None)?;
        if !can_run_workspace(&actor) {
            return None;
        }
        let name = self.title.clone();
        let input = cx.new(|cx| InputState::new(window, cx).default_value(name));
        let done = cx.subscribe_in(&input, window, |this, input, event, window, cx| {
            if let InputEvent::PressEnter { .. } | InputEvent::Blur = event {
                this.rename_workspace(input, window, cx);
            }
        });
        Some(NameField { input, _done: done })
    }

    fn rename_workspace(
        &mut self,
        input: &Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let typed = input.read(cx).value();
        match workspace_name(&typed) {
            Ok(name) if *name == *self.title => {}
            Ok(name) => {
                let ops = vec![Op::RenameWorkspace { name: name.into() }];
                if let Some(step) = self.edit(ops, cx) {
                    self.follow_name(window, cx);
                    self.show_undo("Workspace renamed", step, cx);
                }
            }
            Err(_) => self.show_toast("A workspace name is 1 to 100 characters.", cx),
        }
        let name = self.title.clone();
        input.update(cx, |input, cx| input.set_value(name, window, cx));
    }
}

const REFUSED: &str =
    "You cannot create a workspace. Guests only visit, and one person can own at most 10.";

fn refusal(error: &AuthError) -> SharedString {
    match error {
        AuthError::Server(403) => REFUSED.into(),
        AuthError::Server(401) => "Your session is being renewed. Try again.".into(),
        AuthError::Http(_) => {
            "Loomis cannot reach the server. Check your connection and try again.".into()
        }
        other => format!("Could not create it: {other}.").into(),
    }
}

/// The workspace's name in Settings. Enter or leaving the field saves it.
pub(super) struct NameField {
    input: Entity<InputState>,
    _done: Subscription,
}

impl NameField {
    pub(super) fn show(&self, page: &PageColors) -> Div {
        div()
            .debug_selector(|| "workspace-name".to_owned())
            .w(px(240.))
            .max_w_full()
            .h(px(34.))
            .px(px(11.))
            .rounded(px(9.))
            .border_1()
            .border_color(page.b2)
            .bg(page.card)
            .flex()
            .items_center()
            .child(
                Input::new(&self.input)
                    .aria_label("Workspace name")
                    .appearance(false)
                    .p_0()
                    .text_size(px(13.5)),
            )
    }
}

/// The workspace to make.
#[derive(Clone)]
struct New {
    name: String,
    look: u8,
    picture: Option<Vec<u8>>,
}

struct NewWorkspace {
    look: LookPick,
    /// A picture in place of the shape, as it is sent and as it is shown.
    picture: Option<(Vec<u8>, Arc<RenderImage>)>,
    /// The picture that is being cut, in front of the form.
    crop: Option<Entity<Crop>>,
    name: Entity<InputState>,
    create: FocusHandle,
    cancel: FocusHandle,
    /// The server is making it.
    busy: bool,
    error: Option<SharedString>,
    _typed: Subscription,
}

impl EventEmitter<New> for NewWorkspace {}

impl NewWorkspace {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Client portal"));
        let typed = cx.subscribe(&name, |this: &mut Self, name, event, cx| match event {
            // Enter in the empty field changes nothing: what is wrong stays on screen.
            InputEvent::Change if !name.read(cx).value().is_empty() => {
                this.error = None;
                cx.notify();
            }
            InputEvent::PressEnter { .. } => this.submit(cx),
            _ => {}
        });
        name.update(cx, |name, cx| name.focus(window, cx));
        Self {
            look: LookPick::random(cx),
            picture: None,
            crop: None,
            name,
            create: cx.focus_handle().tab_stop(true),
            cancel: cx.focus_handle().tab_stop(true),
            busy: false,
            error: None,
            _typed: typed,
        }
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let typed = self.name.read(cx).value();
        match workspace_name(&typed) {
            Ok(name) => {
                self.busy = true;
                self.error = None;
                cx.emit(New {
                    name: name.to_owned(),
                    look: self.look.look,
                    picture: self.picture.as_ref().map(|(file, _)| file.clone()),
                });
            }
            Err(_) => self.error = Some("Give it a name of 1 to 100 characters.".into()),
        }
        cx.notify();
    }

    fn choose_picture(window: &mut Window, cx: &mut Context<Self>) {
        let picked = crop::pick(cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some(opened) = picked.await else { return };
            let _ = this.update_in(cx, |this, window, cx| {
                match opened {
                    Ok(opened) => this.open_crop(opened, window, cx),
                    Err(why) => this.error = Some(why.into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn open_crop(&mut self, opened: Opened, window: &mut Window, cx: &mut Context<Self>) {
        self.error = None;
        let crop = cx.new(|cx| Crop::new(For::Workspace, opened, window, cx));
        cx.subscribe_in(&crop, window, |this, _, Cut(file): &Cut, window, cx| {
            let shown = image::load_from_memory(file).ok();
            this.picture = shown.map(|shown| (file.clone(), pictures::drawn(shown.into_rgba8())));
            this.close_crop(window, cx);
        })
        .detach();
        self.crop = Some(crop);
    }

    fn close_crop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.crop = None;
        self.name.update(cx, |name, cx| name.focus(window, cx));
        cx.notify();
    }

    /// What the workspace will wear, and what else it could.
    fn appearance(&self, page: &PageColors, cx: &mut Context<Self>) -> Div {
        let shown = match &self.picture {
            Some((_, picture)) => div().size(px(56.)).flex_none().child(
                img(ImageSource::Render(Arc::clone(picture)))
                    .size_full()
                    .rounded(px(16.)),
            ),
            None => pictures::look(self.look.look, 56., 16.),
        };
        let shuffle = |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            this.picture = None;
            this.look.shuffle();
            cx.notify();
        };
        let label = if self.picture.is_some() {
            "Change picture"
        } else {
            "Upload picture"
        };
        let choose = |_: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            Self::choose_picture(window, cx);
        };
        let upload = kit::button("new-workspace-picture", label, page, choose, cx);
        let shuffle = kit::button("new-workspace-shuffle", "Shuffle shape", page, shuffle, cx);
        let row = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(div().mr(px(6.)).child(shown))
            .child(
                shuffle
                    .child(ui::icon(Icon::Reset, 14., page.tx3))
                    .child("Shuffle"),
            )
            .child(
                upload
                    .child(ui::icon(Icon::Upload, 14., page.tx3))
                    .child(label),
            );
        let pick = self.look.draw(page, |this: &mut Self| &mut this.look, cx);
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(row)
            .when(self.picture.is_none(), |all| all.child(pick))
    }

    /// Tab stays inside the dialog, and goes round in it.
    fn cycle(&self, step: usize, window: &mut Window, cx: &mut Context<Self>) {
        let stops = [
            self.name.focus_handle(cx),
            self.look.shapes.clone(),
            self.look.colours.clone(),
            self.cancel.clone(),
            self.create.clone(),
        ];
        let at = (stops.iter().position(|stop| stop.is_focused(window))).unwrap_or_default();
        stops[(at + step) % stops.len()].focus(window, cx);
    }
}

impl Render for NewWorkspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(crop) = &self.crop {
            let back = cx.listener(|this, _: &Dismiss, window, cx| this.close_crop(window, cx));
            return div()
                .absolute()
                .inset_0()
                .on_action(back)
                .child(crop.clone())
                .into_any_element();
        }
        let p = theme::palette(cx);
        let page = tokens::page(p.mode);
        let line = "Its own projects, people and settings. You will be its owner, and can invite \
                    others from Settings.";
        let label = if self.busy {
            "Creating\u{2026}"
        } else {
            "Create workspace"
        };
        let footer = ui::dialog_footer(
            None,
            ui::cancel_button("cancel-workspace", &self.cancel),
            ui::main_button("make-workspace", label, &self.create)
                .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
        );
        ui::scrim(
            ui::dialog("new-workspace", "Create a workspace", 440., &p)
                .key_context(CONTEXT)
                .on_action(cx.listener(|this, _: &FocusNext, window, cx| this.cycle(1, window, cx)))
                .on_action(cx.listener(|this, _: &FocusPrevious, window, cx| {
                    this.cycle(2, window, cx);
                }))
                .on_action(cx.listener(|this, _: &SubmitWorkspace, _, cx| this.submit(cx)))
                // What is already typed is not thrown away by a stray press.
                .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                    if this.name.read(cx).value().is_empty() {
                        window.dispatch_action(Box::new(Dismiss), cx);
                    }
                }))
                .child(
                    div()
                        .id("new-workspace-line")
                        .role(Role::Label)
                        .aria_label(line)
                        .mt(px(-8.))
                        .text_size(px(13.))
                        .text_color(page.mu)
                        .child(line),
                )
                .child(ui::field(
                    "Workspace name",
                    Input::new(&self.name).aria_label("Workspace name"),
                    &p,
                ))
                .child(self.appearance(&page, cx))
                .when_some(self.error.clone(), |dialog, error| {
                    dialog.child(ui::field_error("workspace-error", error, &p))
                })
                .child(footer),
        )
        .into_any_element()
    }
}
