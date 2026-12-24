//! What Settings › Integrations connects besides GitHub: a project's task updates sent to Slack,
//! Teams or any address, and the tokens a person's own scripts sign in with. A signing secret or
//! a token shows once, in the dialog that made it.
use std::time::Duration;

use client::Connection;
use domain::{ProjectId, WebhookId, hook_url};
use gpui_kit::{
    AnyElement, ClipboardItem, Div, Entity, Focusable as _, FontWeight, Role, SharedString,
    Stateful, Subscription, Toggled, Window,
    component::input::{Input, InputEvent, InputState},
    div,
    prelude::*,
    transparent_black,
};
use protocol::{ApiTokenRow, MadeApiToken, Op, Secret, WebhookKind};
use uuid::Uuid;

use super::{
    super::{
        Workspace,
        planning::{date_text, day_at, today},
    },
    ask, kit,
};
use crate::{
    icons::Icon,
    scale::px,
    theme::{self, Palette},
    ui::{self, tokens::PageColors},
};

/// Longest name of a token the server keeps.
const TOKEN_NAME_MAX: usize = 60;

/// Where task updates can go: its id, name and what it gets.
const SERVICES: [(WebhookKind, &str, &str, &str); 3] = [
    (
        WebhookKind::Slack,
        "slack",
        "Slack",
        "Post task updates to channels",
    ),
    (
        WebhookKind::Teams,
        "teams",
        "Microsoft Teams",
        "Post task updates to channels",
    ),
    (
        WebhookKind::Generic,
        "address",
        "Other address",
        "Send task updates to a tool of your own, signed so it can trust them",
    ),
];

/// What a dialog makes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum New {
    Hook(WebhookKind),
    Token,
}

/// The open dialog: what is typed, then what it made.
pub(super) struct Connecting {
    new: New,
    /// The projects I may connect, by name, and the picked one.
    projects: Vec<(ProjectId, String, String)>,
    project: Option<ProjectId>,
    field: Entity<InputState>,
    /// What was wrong, and the text it was about.
    error: Option<(SharedString, SharedString)>,
    /// The server is making the token.
    busy: bool,
    /// The signing secret or token, which nobody sees again.
    made: Option<String>,
    ends: kit::Ends,
    _typed: Subscription,
}

impl New {
    fn title(self) -> &'static str {
        match self {
            Self::Token => "New API token",
            Self::Hook(WebhookKind::Slack) => "Connect Slack",
            Self::Hook(WebhookKind::Teams) => "Connect Microsoft Teams",
            Self::Hook(WebhookKind::Generic | WebhookKind::Unknown) => "Connect an address",
        }
    }

    /// The field's name, what it looks like filled in, and help under it.
    fn field(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Token => (
                "Name",
                "Invoice script",
                "Say where you will use it, so you know which one to revoke later.",
            ),
            Self::Hook(WebhookKind::Slack) => (
                "Webhook address",
                "https://hooks.slack.com/services/…",
                "In Slack, add an incoming webhook to the channel and paste its address here.",
            ),
            Self::Hook(WebhookKind::Teams) => (
                "Webhook address",
                "https://example.webhook.office.com/…",
                "In Teams, add an incoming webhook to the channel and paste its address here.",
            ),
            Self::Hook(WebhookKind::Generic | WebhookKind::Unknown) => (
                "Address",
                "https://example.com/loomis",
                "Loomis posts each task change there as JSON. It has to start with https://.",
            ),
        }
    }
}

fn service_name(kind: WebhookKind) -> &'static str {
    let mut services = SERVICES.iter();
    services
        .find(|(at, ..)| *at == kind)
        .map_or("Other address", |(_, _, name, _)| name)
}

/// The host of an address: the rest of it is what lets Loomis post there, so it stays unshown.
fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.split(['/', '?', '#']).next().unwrap_or(rest)
}

impl Workspace {
    /// The projects I may connect, by name.
    fn connectable(&self) -> Vec<(ProjectId, String, String)> {
        let mut projects: Vec<_> = {
            let model = self.engine.model();
            let live = model.projects().filter(|project| !project.archived);
            live.map(|project| (project.id, project.name.clone(), project.color.clone()))
                .collect()
        };
        projects.retain(|(id, ..)| self.may_connect(*id));
        projects.sort_by_cached_key(|(_, name, _)| name.to_lowercase());
        projects
    }

    pub(super) fn ask_tokens(&mut self, cx: &mut Context<Self>) {
        self.fetch(
            |this| Some(&mut this.people.as_mut()?.tokens),
            Duration::ZERO,
            async move |auth, token, workspace| auth.api_tokens(&token, workspace).await,
            cx,
        );
    }

    fn start_connecting(&mut self, new: New, window: &mut Window, cx: &mut Context<Self>) {
        let projects = match new {
            New::Hook(_) => self.connectable(),
            New::Token => Vec::new(),
        };
        self.close_people_popup(window, cx);
        self.leave_focus(window, cx);
        let (_, placeholder, _) = new.field();
        let field = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let typed = cx.subscribe_in(
            &field,
            window,
            |this, field, event: &InputEvent, window, cx| {
                match event {
                    InputEvent::PressEnter { .. } => this.finish_connecting(window, cx),
                    // Enter reports a change too, which must not wipe what it just said.
                    InputEvent::Change => {
                        let text = field.read(cx).value();
                        if let Some(open) = this.connecting_mut() {
                            open.error.take_if(|(_, about)| *about != text);
                        }
                        cx.notify();
                    }
                    _ => {}
                }
            },
        );
        field.update(cx, |field, cx| field.focus(window, cx));
        let project = match projects.as_slice() {
            [(only, ..)] => Some(*only),
            several => (self.selected).filter(|at| several.iter().any(|(id, ..)| id == at)),
        };
        if let Some(people) = &mut self.people {
            people.connecting = Some(Connecting {
                new,
                projects,
                project,
                field,
                error: None,
                busy: false,
                made: None,
                ends: kit::Ends::new(cx),
                _typed: typed,
            });
        }
        cx.notify();
    }

    fn connecting_mut(&mut self) -> Option<&mut Connecting> {
        self.people.as_mut()?.connecting.as_mut()
    }

    /// Says what is wrong under the field.
    fn refuse_connecting(
        &mut self,
        why: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(open) = self.connecting_mut() {
            open.busy = false;
            open.error = Some((why.into(), open.field.read(cx).value()));
            let field = open.field.focus_handle(cx);
            field.focus(window, cx);
        }
        cx.notify();
    }

    fn finish_connecting(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.connecting_mut() else {
            return;
        };
        if open.busy || open.made.is_some() {
            return;
        }
        let text = open.field.read(cx).value().trim().to_owned();
        let (new, project) = (open.new, open.project);
        match new {
            New::Hook(kind) => match project {
                Some(project) => self.connect_hook(kind, project, &text, window, cx),
                None => self.refuse_connecting("Choose a project.", window, cx),
            },
            New::Token => self.make_token(text, window, cx),
        }
    }

    fn connect_hook(
        &mut self,
        kind: WebhookKind,
        project: ProjectId,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Ok(url) = hook_url(text) else {
            let why = "Paste the full address. It has to start with https://, as task titles are \
                       sent to it.";
            return self.refuse_connecting(why, window, cx);
        };
        let (name, known) = {
            let model = self.engine.model();
            let name = model
                .project(project)
                .map_or_else(String::new, |project| project.name.clone());
            let known = model.webhooks(project).iter().any(|hook| hook.url == url);
            (name, known)
        };
        if known {
            let why = format!("{name} sends its updates to this address already.");
            return self.refuse_connecting(why, window, cx);
        }
        let Ok(secret) = client::random_secret() else {
            let why = "Loomis could not make a signing secret. Try again.";
            return self.refuse_connecting(why, window, cx);
        };
        let op = Op::ConnectWebhook {
            id: WebhookId::from_uuid(Uuid::now_v7()),
            project,
            kind,
            url: url.to_owned(),
            secret: Secret::new(secret.clone()),
        };
        let Some(step) = self.edit(vec![op], cx) else {
            return;
        };
        // Slack and Teams do not check who posts, so there is no secret to hand over.
        if kind == WebhookKind::Generic {
            return self.show_made(secret, window, cx);
        }
        self.close_people_popup(window, cx);
        let text = format!("{name} now posts to {}", service_name(kind));
        self.show_undo(text, step, cx);
    }

    fn make_token(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        if name.is_empty() {
            return self.refuse_connecting("Give the token a name.", window, cx);
        }
        if name.chars().count() > TOKEN_NAME_MAX {
            let why = format!("Use at most {TOKEN_NAME_MAX} characters.");
            return self.refuse_connecting(why, window, cx);
        }
        if let Some(open) = self.connecting_mut() {
            open.busy = true;
            open.error = None;
        }
        cx.notify();
        let making = self.engine.ask(async move |auth, token, workspace| {
            auth.create_api_token(&token, workspace, &name).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let made: Option<MadeApiToken> = making.await.ok().and_then(Result::ok);
            let _ = this.update_in(cx, |this, window, cx| {
                // Closed meanwhile: the list shows the token, so it can be revoked.
                this.ask_tokens(cx);
                let open = this.connecting_mut();
                if !open.is_some_and(|open| open.new == New::Token && open.busy) {
                    return;
                }
                let Some(made) = made else {
                    let online = this.engine.watch().borrow().connection == Connection::Online;
                    let why = if online {
                        "The server did not make the token. Try again."
                    } else {
                        "You’re offline. Try again once Loomis reconnects."
                    };
                    return this.refuse_connecting(why, window, cx);
                };
                this.show_made(made.token.expose().to_owned(), window, cx);
            });
        })
        .detach();
    }

    /// Turns the dialog to what it made.
    fn show_made(&mut self, secret: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(open) = self.connecting_mut() {
            open.busy = false;
            open.made = Some(secret);
            open.ends.last.focus(window, cx);
        }
        cx.notify();
    }

    fn copy_made(&mut self, cx: &mut Context<Self>) {
        let Some(made) = self.connecting_mut().and_then(|open| open.made.clone()) else {
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(made));
        self.show_toast("Copied", cx);
    }

    fn disconnect_hook(&mut self, id: WebhookId, text: String, cx: &mut Context<Self>) {
        let op = Op::ArchiveWebhook { id, archived: true };
        if let Some(step) = self.edit(vec![op], cx) {
            self.show_undo(text, step, cx);
        }
    }

    /// The first press asks, the second revokes: what uses the token stops at once, for good.
    fn revoke_token(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let Some(people) = &mut self.people else {
            return;
        };
        if people.revoking.replace(id) != Some(id) {
            return cx.notify();
        }
        people.revoking = None;
        self.ask_once(
            "The token was not revoked.",
            async move |auth, token, _| auth.revoke_api_token(&token, id).await,
            |this, done, cx| {
                this.ask_tokens(cx);
                if done.is_some() {
                    this.show_toast("Token revoked", cx);
                }
            },
            cx,
        )
        .detach();
    }
}

/// The two cards under GitHub.
pub(super) fn cards(this: &Workspace, p: &Palette, cx: &mut Context<Workspace>) -> Vec<Div> {
    let projects = this.connectable();
    let updates = (!projects.is_empty()).then(|| {
        let card = kit::zone("settings-updates", p, |_, page| {
            updates(this, &projects, page, cx)
        });
        kit::part("Task updates", card)
    });
    let tokens = kit::zone("settings-tokens", p, |_, page| tokens(this, page, cx));
    let tokens = kit::part("API tokens", tokens);
    updates.into_iter().chain([tokens]).collect()
}

/// Each service, and under it the projects that post there.
fn updates(
    this: &Workspace,
    projects: &[(ProjectId, String, String)],
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let mut card = kit::card(page);
    for (at, (kind, id, name, about)) in SERVICES.into_iter().enumerate() {
        let open = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
            this.start_connecting(New::Hook(kind), window, cx);
        };
        let label = New::Hook(kind).title();
        let connect = kit::button(format!("connect-{id}"), label, page, open, cx).child("Connect");
        card = card.child(kit::setting(name, about, at == 0, page).child(connect));
        for (project, project_name, colour) in projects {
            let hooks: Vec<_> = {
                let model = this.engine.model();
                let hooks = model.webhooks(*project).into_iter();
                hooks
                    .filter(|hook| hook.kind == kind)
                    .map(|hook| (hook.id, host(&hook.url).to_owned()))
                    .collect()
            };
            for (hook, host) in hooks {
                let dot = theme::hex(colour, page.mu);
                card = card.child(connected(
                    (hook, &host),
                    (project_name, dot),
                    (id, name),
                    page,
                    cx,
                ));
            }
        }
    }
    card
}

/// One project posting to a service.
fn connected(
    (hook, host): (WebhookId, &str),
    (project, dot): (&str, gpui_kit::Rgba),
    (id, service): (&str, &str),
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let said = format!("{project} no longer posts to {service}");
    let end = move |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| {
        this.disconnect_hook(hook, said.clone(), cx);
    };
    let label = format!("Disconnect {service} from {project}");
    let button = kit::button(format!("disconnect-{id}-{hook}"), label, page, end, cx)
        .h(px(30.))
        .text_color(page.tx3)
        .child("Disconnect");
    div()
        .id(SharedString::from(format!("hook-{hook}")))
        .role(Role::Label)
        .aria_label(format!("{project} posts to {service} at {host}"))
        .min_h(px(46.))
        .pl(px(28.))
        .pr(px(16.))
        .py(px(7.))
        .border_t_1()
        .border_color(page.b1)
        .flex()
        .items_center()
        .gap(px(9.))
        .text_size(px(13.5))
        .child(div().size(px(7.)).flex_none().rounded_full().bg(dot))
        .child(div().min_w_0().truncate().child(project.to_owned()))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(12.5))
                .text_color(page.mu)
                .child(host.to_owned()),
        )
        .child(button)
}

/// My tokens that still work, and the button that makes one.
fn tokens(this: &Workspace, page: &PageColors, cx: &mut Context<Workspace>) -> Div {
    let open = |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
        this.start_connecting(New::Token, window, cx);
    };
    let new = kit::button("new-token", "New API token", page, open, cx).child("New token");
    let about = "Let your scripts read and change what you can. Only you see yours.";
    let card = kit::card(page).child(kit::setting("Your tokens", about, true, page).child(new));
    let Some(people) = &this.people else {
        return card;
    };
    let retry = |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| this.ask_tokens(cx);
    let about = ("tokens-waiting", "your tokens");
    let waiting = ask::waiting(&people.tokens, about, page, retry, cx);
    let waiting = waiting.map(|line| line.border_t_1().border_color(page.b1));
    let live = people.tokens.here().into_iter().flatten();
    let rows: Vec<_> = live
        .filter(|token| !token.revoked)
        .enumerate()
        .map(|(at, token)| token_row(at, token, people.revoking == Some(token.id), page, cx))
        .collect();
    card.children(waiting).children(rows)
}

fn token_row(
    at: usize,
    token: &ApiTokenRow,
    sure: bool,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let used = token.last_used_ms.map_or_else(
        || "Never used".to_owned(),
        |ms| format!("Last used {}", date_text(day_at(ms), today())),
    );
    let used = if sure {
        "Whatever uses it stops working at once. This can’t be undone.".to_owned()
    } else {
        used
    };
    let (label, text) = if sure {
        (format!("Revoke {} for good", token.name), "Revoke for good")
    } else {
        (format!("Revoke {}", token.name), "Revoke")
    };
    let id = token.id;
    let revoke =
        move |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| this.revoke_token(id, cx);
    let revoke = kit::button(format!("revoke-token-{at}"), label, page, revoke, cx)
        .when(sure, |button| button.text_color(page.bad_fg))
        .child(text);
    div()
        .id(("token", at))
        .role(Role::Label)
        .aria_label(format!("{}, {used}", token.name))
        .child(kit::setting(token.name.clone(), used, false, page).child(revoke))
}

/// The dialog, while it is open.
pub(super) fn dialog(
    this: &Workspace,
    page: &PageColors,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let open = this.people.as_ref()?.connecting.as_ref()?;
    let title = match (&open.made, open.new) {
        (None, new) => new.title(),
        (Some(_), New::Token) => "Copy your token",
        (Some(_), New::Hook(_)) => "Copy the signing secret",
    };
    let head = div()
        .flex()
        .items_center()
        .pt(px(16.))
        .pl(px(20.))
        .pr(px(12.))
        .child(
            div()
                .flex_1()
                .text_size(px(17.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(
            kit::button("connect-close", "Close", page, kit::close, cx)
                .track_focus(&open.ends.first)
                .size(px(32.))
                .px_0()
                .border_color(transparent_black())
                .bg(transparent_black())
                .child(ui::icon(Icon::Cancel, 15., page.mu)),
        );
    let (fields, foot) = match &open.made {
        Some(made) => (made_once(open.new, made, page), done(open, page, cx)),
        None => (form(open, page, cx), send(open, page, cx)),
    };
    let body = div()
        .min_h_0()
        .flex()
        .flex_col()
        .child(head)
        .child(
            div()
                .id("connect-fields")
                .min_h_0()
                .overflow_y_scroll()
                .px(px(20.))
                .pt(px(14.))
                .pb(px(20.))
                .child(fields),
        )
        .child(
            foot.px(px(16.))
                .py(px(12.))
                .border_t_1()
                .border_color(page.b1)
                .flex()
                .justify_end()
                .gap(px(8.)),
        );
    let typed = !open.field.read(cx).value().is_empty();
    let dialog = kit::Dialog {
        id: "connect",
        label: title.into(),
        width: 480.,
        top: 0.16,
        stays: typed,
    };
    Some(dialog.show(&open.ends, body, page, window, cx))
}

fn label(text: &'static str) -> Div {
    div()
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .child(text)
}

fn form(open: &Connecting, page: &PageColors, cx: &mut Context<Workspace>) -> Div {
    let (name, _, help) = open.new.field();
    let picks = open.projects.iter().enumerate();
    let picks = picks.map(|(at, (id, name, colour))| {
        let (id, on) = (*id, open.project == Some(*id));
        let pick = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
            if let Some(open) = this.connecting_mut() {
                open.project = Some(id);
                open.error = None;
                // On to the address.
                let field = open.field.focus_handle(cx);
                field.focus(window, cx);
            }
            cx.notify();
        };
        kit::button(
            format!("connect-project-{at}"),
            name.clone(),
            page,
            pick,
            cx,
        )
        .role(Role::RadioButton)
        .aria_toggled(Toggled::from(on))
        .h(px(32.))
        .px(px(10.))
        .rounded(px(9.))
        .font_weight(FontWeight::NORMAL)
        .when(on, |chip| chip.border_color(page.acc_fill).bg(page.soft))
        .child(
            div()
                .size(px(7.))
                .rounded_full()
                .bg(theme::hex(colour, page.mu)),
        )
        .child(name.clone())
    });
    let picks: Vec<_> = picks.collect();
    let projects = (!picks.is_empty()).then(|| {
        div()
            .flex()
            .flex_col()
            .gap(px(7.))
            .child(label("Project"))
            .child(
                div()
                    .id("connect-projects")
                    .role(Role::RadioGroup)
                    .aria_label("Project")
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .children(picks),
            )
    });
    let (role, note, ink) = match &open.error {
        Some((error, _)) => (Role::Alert, error.clone(), page.bad_fg),
        None => (Role::Label, help.into(), page.mu),
    };
    let field = kit::field_box(page)
        .when(open.error.is_some(), |field| {
            field.border_color(page.bad_fg)
        })
        .child(
            Input::new(&open.field)
                .aria_label(name)
                .appearance(false)
                .p_0()
                .text_size(px(13.5)),
        );
    let field = div()
        .flex()
        .flex_col()
        .gap(px(7.))
        .child(label(name))
        .child(field)
        .child(
            div()
                .id("connect-note")
                .role(role)
                .aria_label(note.clone())
                .text_size(px(12.5))
                .line_height(px(18.))
                .text_color(ink)
                .child(note),
        );
    div()
        .flex()
        .flex_col()
        .gap(px(18.))
        .children(projects)
        .child(field)
}

fn send(open: &Connecting, page: &PageColors, cx: &mut Context<Workspace>) -> Div {
    let text = match open.new {
        New::Token if open.busy => "Creating…",
        New::Token => "Create token",
        New::Hook(_) => "Connect",
    };
    div()
        .child(kit::button("connect-cancel", "Cancel", page, kit::close, cx).child("Cancel"))
        .child(
            kit::primary("connect-send", text, page, Workspace::finish_connecting, cx)
                .track_focus(&open.ends.last)
                .child(text),
        )
}

/// The secret, once, and what it is for.
fn made_once(new: New, made: &str, page: &PageColors) -> Div {
    let about = match new {
        New::Token => {
            "Send it as “Authorization: Bearer …” with each request. Loomis does not show it again."
        }
        New::Hook(_) => {
            "Your tool checks the X-Loomis-Signature header with it. Loomis does not show it again."
        }
    };
    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(
            div()
                .id("connect-about")
                .role(Role::Label)
                .aria_label(about)
                .text_size(px(13.))
                .line_height(px(19.))
                .text_color(page.mu)
                .child(about),
        )
        .child(
            div()
                .id("connect-made")
                .role(Role::Label)
                .aria_label(made.to_owned())
                .px(px(12.))
                .py(px(10.))
                .rounded(px(10.))
                .bg(page.seg)
                .font_family(theme::MONO)
                .text_size(px(12.5))
                .text_color(page.tx)
                .child(made.to_owned()),
        )
}

fn done(open: &Connecting, page: &PageColors, cx: &mut Context<Workspace>) -> Div {
    let copy = |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| this.copy_made(cx);
    div()
        .child(kit::button("connect-done", "Done", page, kit::close, cx).child("Done"))
        .child(
            kit::primary("connect-copy", "Copy", page, copy, cx)
                .track_focus(&open.ends.last)
                .child(ui::icon(Icon::Copy, 15., page.onpri))
                .child("Copy"),
        )
}

#[cfg(test)]
mod tests;
