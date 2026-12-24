//! Settings' Security (`Settings.dc.html:134`): which sign-ins open the workspace, when an unused
//! one ends, and the devices this person is signed in on.
use std::time::Duration;

use domain::{IDLE_DAYS, can_keep_only};
use gpui_kit::{ClickEvent, Div, FontWeight, Role, Stateful, Window, div, prelude::*};
use protocol::{Op, Provider, SessionRow, WorkspaceRow};

use super::{
    super::{
        Workspace,
        confirm::{self, Question},
        menu::{self, Side, Text},
        thread::ago,
    },
    Open, WALK, ask, kit, with_menu,
};
use crate::{
    icons::Icon,
    scale::px,
    theme::Palette,
    ui::tokens::{MARK_DONE, PageColors},
};

/// The ways to sign in, each with whose accounts it takes.
const METHODS: [(Provider, &str); 3] = [
    (Provider::Google, "For Google and Google Workspace accounts"),
    (Provider::Microsoft, "For Entra ID accounts"),
    (Provider::GitHub, "For GitHub accounts"),
];

/// When an unused sign-in may end, soonest first.
fn idle_choices() -> impl Iterator<Item = Option<u16>> {
    IDLE_DAYS.into_iter().map(Some).chain([None])
}

fn idle_text(days: Option<u16>) -> String {
    match days {
        None => "Never".to_owned(),
        Some(1) => "After 1 day".to_owned(),
        Some(days) => format!("After {days} days"),
    }
}

fn device_name(session: &SessionRow) -> String {
    if session.device.is_empty() {
        "Unnamed device".to_owned()
    } else {
        session.device.clone()
    }
}

impl Workspace {
    fn set_security(&mut self, row: WorkspaceRow, done: String, cx: &mut Context<Self>) {
        let op = Op::SetSecurity {
            idle_days: row.idle_days,
            providers: row.providers,
        };
        if let Some(step) = self.edit(vec![op], cx) {
            self.show_undo(done, step, cx);
        }
    }

    /// The settings with `method` turned on or off, if one way in is left.
    fn with_method(
        &mut self,
        method: Provider,
        on: bool,
        cx: &mut Context<Self>,
    ) -> Option<WorkspaceRow> {
        let mut row = self.engine.model().workspace().cloned()?;
        row.providers.retain(|kept| *kept != method);
        if on {
            row.providers.push(method);
        }
        // Which one opened this sign-in only the server knows; it refuses to turn that one off.
        if !can_keep_only(&row.providers, None) {
            self.show_toast("Keep at least one way to sign in", cx);
            return None;
        }
        Some(row)
    }

    fn toggle_method(&mut self, method: Provider, window: &mut Window, cx: &mut Context<Self>) {
        let model = self.engine.model();
        let on = !(model.workspace()).is_some_and(|row| row.providers.contains(&method));
        drop(model);
        let Some(row) = self.with_method(method, on, cx) else {
            return;
        };
        let name = method.name();
        if on {
            return self.set_security(row, format!("{name} sign-in is on"), cx);
        }
        let question = Question {
            title: format!("Turn off {name} sign-in?"),
            text: "People who only sign in this way can’t get in until it is on again.".to_owned(),
            verb: "Turn off",
            icon: Icon::DatesLocked,
        };
        let yes = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            // Read again: someone else may have changed the settings meanwhile.
            if let Some(row) = this.with_method(method, false, cx) {
                this.set_security(row, format!("{name} sign-in is off"), cx);
            }
        };
        confirm::ask(question, yes, window, cx);
    }

    fn set_idle(&mut self, days: Option<u16>, cx: &mut Context<Self>) {
        let row = self.engine.model().workspace().cloned();
        if let Some(mut row) = row.filter(|row| row.idle_days != days) {
            row.idle_days = days;
            let done = match days {
                None => "People stay signed in until they sign out".to_owned(),
                Some(1) => "People are signed out after 1 day without use".to_owned(),
                Some(days) => format!("People are signed out after {days} days without use"),
            };
            self.set_security(row, done, cx);
        }
    }

    pub(super) fn ask_devices(&mut self, cx: &mut Context<Self>) {
        self.fetch(
            |this| Some(&mut this.people.as_mut()?.devices),
            Duration::ZERO,
            async move |auth, token, _| auth.sessions(&token).await,
            cx,
        );
    }

    fn ask_end_device(session: SessionRow, window: &mut Window, cx: &mut Context<Self>) {
        let question = Question {
            title: format!("Sign out of {}?", device_name(&session)),
            text:
                "It has to sign in again. Changes on it that have not reached the server yet are sent after that."
                    .to_owned(),
            verb: "Sign out",
            icon: Icon::LogOut,
        };
        let yes = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            this.end_device(&session, cx);
        };
        confirm::ask(question, yes, window, cx);
    }

    /// Signs one of my other devices out.
    fn end_device(&mut self, session: &SessionRow, cx: &mut Context<Self>) {
        let (id, name) = (session.id, device_name(session));
        self.ask_once(
            "That device was not signed out.",
            async move |auth, token, _| auth.end_session(&token, id).await,
            move |this, ended: Option<()>, cx| {
                if ended.is_none() {
                    // It may have signed out by itself meanwhile.
                    return this.ask_devices(cx);
                }
                if let Some(devices) = (this.people.as_mut()).and_then(|p| p.devices.here_mut()) {
                    devices.retain(|device| device.id != id);
                }
                this.show_toast(format!("Signed out of {name}"), cx);
            },
            cx,
        )
        .detach();
    }
}

pub(super) fn render(
    this: &Workspace,
    p: &Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Div {
    let line = "Sign-in rules for everyone in the workspace.";
    let row = this.engine.model().workspace().cloned();
    let rules = row.map(|row| {
        kit::zone("settings-security", p, |_, page| {
            kit::part("Sign-in", rules(this, &row, page, window, cx))
        })
    });
    let devices = kit::zone("settings-devices", p, |_, page| {
        kit::part("Where you’re signed in", devices(this, page, cx))
    });
    kit::section("Security", line, None, p).child(kit::columns(rules, [devices]))
}

fn rules(
    this: &Workspace,
    row: &WorkspaceRow,
    page: &PageColors,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Div {
    let methods = METHODS.iter().enumerate().map(|(at, (method, line))| {
        let method = *method;
        let name = format!("{} sign-in", method.name());
        let on = row.providers.contains(&method);
        let press = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
            this.toggle_method(method, window, cx);
        };
        let id = format!("sign-in-{}", method.name().to_lowercase());
        let switch = kit::switch(id, name.clone(), on, page, press, cx);
        kit::setting(name, *line, at == 0, page).child(switch)
    });
    let methods: Vec<Div> = methods.collect();
    kit::card(page)
        .children(methods)
        .child(idle(this, row.idle_days, page, window, cx))
}

fn idle(
    this: &Workspace,
    now: Option<u16>,
    page: &PageColors,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Div {
    let title = "Sign out when idle";
    let kind = Open::Idle;
    let open = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
        let at = idle_choices().position(|days| days == now).unwrap_or(0);
        this.open_people_menu(kind, (idle_choices().count(), at), window, cx);
    };
    let button = kit::select("sign-out-idle", title, idle_text(now), page, open, cx);
    let menu = with_menu(this, (kind, Side::Right), button, window, cx, |rows, cx| {
        let items = idle_choices().zip(rows);
        let items: Vec<_> = items
            .map(|(days, focus)| {
                let text = Text {
                    name: idle_text(days),
                    ..Text::default()
                };
                let pick = cx.listener(move |this, _: &ClickEvent, window, cx| {
                    cx.stop_propagation();
                    this.close_people_popup(window, cx);
                    this.set_idle(days, cx);
                });
                let id = format!("idle-{}", days.unwrap_or(0));
                menu::item(id, Some(focus), text, days == now, page).on_click(pick)
            })
            .collect();
        menu::panel(title, 190., page, WALK, cx).children(items)
    });
    kit::setting(title, "Applies on every device", false, page).child(menu)
}

fn devices(this: &Workspace, page: &PageColors, cx: &mut Context<Workspace>) -> Div {
    let card = kit::card(page);
    let Some(people) = &this.people else {
        return card;
    };
    let retry = |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| this.ask_devices(cx);
    let about = ("devices-waiting", "your devices");
    let waiting = ask::waiting(&people.devices, about, page, retry, cx);
    let rows = people.devices.here().into_iter().flatten().enumerate();
    let rows: Vec<_> = rows
        .map(|(at, session)| device(at, session, page, cx))
        .collect();
    card.children(waiting).child(
        div()
            .id("devices")
            .role(Role::List)
            .aria_label("Your devices")
            .children(rows),
    )
}

fn device(
    at: usize,
    session: &SessionRow,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let name = device_name(session);
    let used = if session.current {
        "Active now".to_owned()
    } else {
        format!("Last used {}", ago(session.last_used_ms))
    };
    let label = if session.current {
        format!("{name}, this device")
    } else {
        format!("{name}, {used}")
    };
    let row = kit::setting(name.clone(), used, at == 0, page);
    let row = if session.current {
        row.child(here_pill(page))
    } else {
        let session = session.clone();
        let end = move |_: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
            Workspace::ask_end_device(session.clone(), window, cx);
        };
        let label = format!("Sign out of {name}");
        row.child(kit::button(format!("end-device-{at}"), label, page, end, cx).child("Sign out"))
    };
    div()
        .id(("device", at))
        .role(Role::ListItem)
        .aria_label(label)
        .child(row)
}

fn here_pill(page: &PageColors) -> Div {
    div()
        .h(px(24.))
        .px(px(9.))
        .rounded_full()
        .bg(page.ok_bg)
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(page.ok_fg)
        .child(div().size(px(6.)).rounded_full().bg(MARK_DONE))
        .child("This device")
}
