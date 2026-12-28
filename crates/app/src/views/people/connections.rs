//! What Settings › Integrations connects besides GitHub: a project's task updates, posted to a
//! Slack or Microsoft Teams channel.
use domain::{ProjectId, WebhookId, hook_url};
use gpui_kit::{
    AnyElement, App, Div, Entity, Focusable as _, FontWeight, Role, SharedString, Stateful,
    Subscription, Toggled, Window,
    component::input::{Input, InputEvent, InputState},
    div,
    prelude::*,
    transparent_black,
};
use protocol::{Op, Secret, WebhookKind};
use uuid::Uuid;

use super::{
    super::{
        Workspace,
        confirm::{self, Question},
    },
    kit,
};
use crate::{
    components::scroller::Scroller,
    icons::Icon,
    scale::px,
    theme::{self, Palette},
    ui::{self, tokens::PageColors},
};

/// Where task updates can go.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Service {
    Slack,
    Teams,
}

impl Service {
    const ALL: [Self; 2] = [Self::Slack, Self::Teams];

    const fn id(self) -> &'static str {
        match self {
            Self::Slack => "slack",
            Self::Teams => "teams",
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Slack => "Slack",
            Self::Teams => "Microsoft Teams",
        }
    }

    const fn kind(self) -> WebhookKind {
        match self {
            Self::Slack => WebhookKind::Slack,
            Self::Teams => WebhookKind::Teams,
        }
    }

    /// How to get the channel's address, and the page that explains it.
    const fn help(self) -> (&'static str, &'static str) {
        match self {
            Self::Slack => (
                "In Slack, add an incoming webhook to the channel and copy its address.",
                "https://api.slack.com/messaging/webhooks",
            ),
            Self::Teams => (
                "In Teams, open the channel’s menu, choose Workflows, then the webhook that posts \
                 to a channel, and copy its address.",
                "https://learn.microsoft.com/en-us/microsoftteams/platform/webhooks-and-connectors/how-to/add-incoming-webhook",
            ),
        }
    }

    /// What its addresses look like.
    const fn example(self) -> &'static str {
        match self {
            Self::Slack => "https://hooks.slack.com/services/…",
            Self::Teams => "https://…",
        }
    }
}

/// The open dialog.
pub(super) struct Connecting {
    service: Service,
    /// The projects I may connect, by name, and the picked one.
    projects: Vec<(ProjectId, String, String)>,
    project: Option<ProjectId>,
    field: Entity<InputState>,
    /// What was wrong, and the text it was about.
    error: Option<(SharedString, SharedString)>,
    ends: kit::Ends,
    _typed: Subscription,
}

impl Connecting {
    /// Whether closing it would lose an address.
    pub(super) fn typed(&self, cx: &App) -> bool {
        !self.field.read(cx).value().is_empty()
    }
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

    fn start_connecting(&mut self, service: Service, window: &mut Window, cx: &mut Context<Self>) {
        let projects = self.connectable();
        self.close_people_popup(window, cx);
        self.leave_focus(window, cx);
        let field = cx.new(|cx| InputState::new(window, cx).placeholder(service.example()));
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
                service,
                projects,
                project,
                field,
                error: None,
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
        let text = open.field.read(cx).value().trim().to_owned();
        let (service, project) = (open.service, open.project);
        match project {
            Some(project) => self.connect_hook(service, project, &text, window, cx),
            None => self.refuse_connecting("Choose a project.", window, cx),
        }
    }

    fn connect_hook(
        &mut self,
        service: Service,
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
            kind: service.kind(),
            url: url.to_owned(),
            secret: Secret::new(secret),
        };
        let Some(step) = self.edit(vec![op], cx) else {
            return;
        };
        self.close_people_popup(window, cx);
        let text = format!("{name} now posts to {}", service.name());
        self.show_undo(text, step, cx);
    }

    /// Asks before `project` stops posting to `service`.
    fn disconnect_hook(
        id: WebhookId,
        project: &str,
        service: Service,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = service.name();
        let done = format!("{project} no longer posts to {name}");
        let question = Question {
            title: format!("Disconnect {project} from {name}?"),
            text: "New task updates no longer reach the channel. Messages already there stay."
                .to_owned(),
            verb: "Disconnect",
            icon: Icon::Chat,
        };
        let op = Op::ArchiveWebhook { id, archived: true };
        let yes = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            if let Some(step) = this.edit(vec![op], cx) {
                this.show_undo(done, step, cx);
            }
        };
        confirm::ask(question, yes, window, cx);
    }
}

/// A card for each service: what it does or which projects post there, and the way to add one.
pub(super) fn cards(this: &Workspace, p: &Palette, cx: &mut Context<Workspace>) -> Option<Div> {
    let projects = this.connectable();
    if projects.is_empty() {
        return None;
    }
    let card =
        |service: Service| kit::paged(p, |page| service_card(this, service, &projects, page, cx));
    let cards = div().flex().flex_col().gap(px(12.));
    Some(kit::part(
        "Chat apps",
        cards.children(Service::ALL.map(card)),
    ))
}

fn service_card(
    this: &Workspace,
    service: Service,
    projects: &[(ProjectId, String, String)],
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let (id, name) = (service.id(), service.name());
    let mut rows = Vec::new();
    for (project, title, colour) in projects {
        let model = this.engine.model();
        let hooks = model.webhooks(*project).into_iter();
        let hooks: Vec<_> = hooks
            .filter(|hook| hook.kind == service.kind())
            .map(|hook| (hook.id, host(&hook.url).to_owned()))
            .collect();
        drop(model);
        for (hook, host) in hooks {
            let dot = theme::hex(colour, page.mu);
            rows.push(connected(
                rows.len(),
                (hook, &host),
                (title, dot),
                service,
                page,
                cx,
            ));
        }
    }
    let about = match rows.len() {
        0 => format!("Post a project’s task updates to a {name} channel."),
        1 => "1 channel gets task updates".to_owned(),
        several => format!("{several} channels get task updates"),
    };
    let open = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
        this.start_connecting(service, window, cx);
    };
    let verb = if rows.is_empty() {
        "Connect"
    } else {
        "Add channel"
    };
    let label = format!("Connect {name}");
    let connect = kit::button(format!("connect-{id}"), label, page, open, cx).child(verb);
    let head = div()
        .p(px(16.))
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(14.))
        .child(
            div()
                .size(px(38.))
                .flex_none()
                .rounded(px(10.))
                .border_1()
                .border_color(page.b1)
                .flex()
                .items_center()
                .justify_center()
                .child(ui::icon(Icon::Chat, 19., page.tx2)),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(200.))
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(name),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .line_height(px(18.))
                        .text_color(page.mu)
                        .child(about),
                ),
        )
        .child(connect);
    kit::card(page).child(head).children(rows)
}

/// One project posting to a service.
fn connected(
    at: usize,
    (hook, host): (WebhookId, &str),
    (project, dot): (&str, gpui_kit::Rgba),
    service: Service,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let (id, name) = (service.id(), service.name());
    let title = project.to_owned();
    let end = move |_: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
        Workspace::disconnect_hook(hook, &title, service, window, cx);
    };
    let label = format!("Disconnect {project} from {name}");
    let button = kit::button(format!("disconnect-{id}-{at}"), label, page, end, cx)
        .h(px(30.))
        .text_color(page.tx3)
        .child("Disconnect");
    div()
        .id(SharedString::from(format!("hook-{hook}")))
        .role(Role::Label)
        .aria_label(format!("{project} posts to {name} at {host}"))
        .min_h(px(46.))
        .px(px(16.))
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

/// The dialog, while it is open.
pub(super) fn dialog(
    this: &Workspace,
    page: &PageColors,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let open = this.people.as_ref()?.connecting.as_ref()?;
    let title: SharedString = format!("Connect {}", open.service.name()).into();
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
                .child(title.clone()),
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
    let (fields, foot) = (form(open, page, cx), send(open, page, cx));
    let body = div()
        .min_h_0()
        .flex()
        .flex_col()
        .child(head)
        .child(
            Scroller::new("connect-fields", Role::Group, "Connection", page.menu)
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
    let dialog = kit::Dialog {
        id: "connect",
        label: title,
        width: 480.,
        top: 0.16,
        stays: open.typed(cx),
    };
    Some(dialog.show(&open.ends, body, page, window, cx))
}

fn label(text: &'static str) -> Div {
    div()
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .child(text)
}

/// Where the address comes from, and the page that shows it step by step.
fn guide(service: Service, page: &PageColors, cx: &mut Context<Workspace>) -> Div {
    let (help, url) = service.help();
    let read = move |_: &mut Workspace, _: &mut Window, cx: &mut Context<_>| cx.open_url(url);
    div()
        .flex()
        .flex_col()
        .items_start()
        .gap(px(4.))
        .text_size(px(12.5))
        .line_height(px(18.))
        .text_color(page.mu)
        .child(div().w_full().child(help))
        .child(
            kit::cell_button(
                "connect-guide",
                "Show me how, opens the browser",
                page,
                read,
                cx,
            )
            .text_size(px(12.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(page.acc)
            .child("Show me how")
            .child(ui::icon(Icon::OpenTask, 12., page.acc)),
        )
}

fn form(open: &Connecting, page: &PageColors, cx: &mut Context<Workspace>) -> Div {
    let name = "Webhook address";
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
    let help = guide(open.service, page, cx);
    let error = open.error.as_ref().map(|(error, _)| {
        div()
            .id("connect-note")
            .role(Role::Alert)
            .aria_label(error.clone())
            .text_size(px(12.5))
            .line_height(px(18.))
            .text_color(page.bad_fg)
            .child(error.clone())
    });
    let field = div()
        .flex()
        .flex_col()
        .gap(px(7.))
        .child(label(name))
        .child(field)
        .children(error)
        .child(help);
    div()
        .flex()
        .flex_col()
        .gap(px(18.))
        .children(projects)
        .child(field)
}

fn send(open: &Connecting, page: &PageColors, cx: &mut Context<Workspace>) -> Div {
    div()
        .child(kit::button("connect-cancel", "Cancel", page, kit::close, cx).child("Cancel"))
        .child(
            kit::primary(
                "connect-send",
                "Connect",
                page,
                Workspace::finish_connecting,
                cx,
            )
            .track_focus(&open.ends.last)
            .child("Connect"),
        )
}

#[cfg(test)]
mod tests;
