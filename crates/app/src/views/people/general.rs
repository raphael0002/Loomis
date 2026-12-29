//! Settings' General, the workspace's own defaults, and Preferences, which are this person's own.
use crate::keys::hint;
use crate::ui::Clickable as _;
use client::Prefs;
use domain::{Level, Permission, RoleKind, can_run_workspace, can_save_role};
use gpui_kit::{
    App, ClickEvent, Div, FontWeight, Role, Stateful, Toggled, Window, div, prelude::*,
};
use protocol::Op;

use super::{
    super::{
        ChangeCurrency, ChangeTimeZone, Workspace,
        menu::{self, Side, Text},
        portraits,
    },
    Open, WALK, calendar, email, kit, with_menu,
};
use crate::{
    scale::{ZOOMS, Zoom, px},
    theme::{self, Forced, Look, Mode, Palette},
    ui::tokens::{self, FOCUS_RING, PageColors},
};

/// The roles whose right to create projects General sets; admins always have it.
const PLAIN: [RoleKind; 2] = [RoleKind::TeamLead, RoleKind::Member];

/// Who can create projects, and which of [`PLAIN`] that is.
const MAKERS: [(&str, &[RoleKind]); 3] = [
    ("Admins only", &[]),
    ("Admins and team leads", &[RoleKind::TeamLead]),
    ("Everyone except guests", &PLAIN),
];

/// What is kept on this device.
impl Workspace {
    /// Puts the theme, zoom and motion picked on this device in place, and keeps the theme from
    /// now on however it is changed. A theme named when the app started wins.
    pub(in super::super) fn follow_prefs(prefs: &Prefs, cx: &mut Context<Self>) {
        if let Some(dark) = prefs.dark().filter(|_| !cx.has_global::<Forced>()) {
            cx.set_global(Forced(if dark { Mode::Dark } else { Mode::Light }));
        }
        #[expect(clippy::cast_possible_truncation, reason = "a zoom fits an f32")]
        cx.set_global(Zoom(prefs.zoom() as f32));
        if let Some(on) = prefs.reduce_motion() {
            cx.set_reduce_motion(on);
        }
        cx.observe_global::<Forced>(|this, cx| {
            let dark = match theme::look(cx) {
                Look::Light => Some(false),
                Look::Dark => Some(true),
                Look::Computer => None,
            };
            if this.prefs.dark() != dark
                && let Err(error) = this.prefs.set_dark(dark)
            {
                this.show_toast(format!("Loomis could not save that: {error}"), cx);
            }
        })
        .detach();
    }

    fn toggle_reduce_motion(&mut self, cx: &mut Context<Self>) {
        let on = !cx.reduce_motion();
        cx.set_reduce_motion(on);
        if let Err(error) = self.prefs.set_reduce_motion(on) {
            self.show_toast(format!("Loomis could not save that: {error}"), cx);
        }
    }
}

impl Workspace {
    /// Which of [`MAKERS`] the roles say now; `None` when Roles set it some other way.
    fn project_makers(&self) -> Option<usize> {
        let model = self.engine.model();
        let makes = |kind: RoleKind| {
            let mut roles = model.roles().into_iter();
            roles.any(|role| role.kind == kind && role.rights.has(Permission::CreateProjects))
        };
        MAKERS.iter().position(|(_, kinds)| {
            PLAIN
                .iter()
                .all(|kind| makes(*kind) == kinds.contains(kind))
        })
    }

    fn may_set_makers(&self) -> bool {
        let model = self.engine.model();
        model.actor(None).is_some_and(|actor| {
            let roles = model.roles().into_iter();
            let mut plain = roles.filter(|role| PLAIN.contains(&role.kind));
            plain.all(|role| {
                let new = role.rights.with(Permission::CreateProjects, Level::All);
                can_save_role(&actor.rights, role.kind, &role.rights, &new)
            })
        })
    }

    /// Makes `MAKERS[at]` true by changing the roles, with Undo.
    fn set_makers(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.close_people_popup(window, cx);
        let (name, kinds) = MAKERS[at];
        let ops: Vec<Op> = {
            let model = self.engine.model();
            let roles = model.roles().into_iter();
            let level = |kind| {
                if kinds.contains(&kind) {
                    Level::All
                } else {
                    Level::No
                }
            };
            roles
                .filter(|role| PLAIN.contains(&role.kind))
                .filter(|role| role.rights.level(Permission::CreateProjects) != level(role.kind))
                .map(|role| Op::SaveRole {
                    id: role.id,
                    copy_of: None,
                    name: role.name.clone(),
                    description: role.description.clone(),
                    rights: role
                        .rights
                        .with(Permission::CreateProjects, level(role.kind)),
                    known: Some(Permission::COUNT),
                })
                .collect()
        };
        if let Some(step) = self.edit(ops, cx) {
            self.show_undo(format!("{name} can create projects"), step, cx);
        }
    }
}

pub(super) fn general(
    this: &Workspace,
    p: &Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Div {
    let line = "The name, calendar and defaults for the whole workspace.";
    let about = kit::paged(p, |page| {
        kit::part("Workspace", workspace(this, page, window, cx))
    });
    let calendar = kit::paged(p, |page| calendar::section(this, page, cx));
    kit::section("General", line, None, p).child(kit::columns([about], [calendar]))
}

/// The workspace's name, time zone, currency and who starts projects. Each change is saved at
/// once, so there is no Save.
fn workspace(
    this: &Workspace,
    page: &PageColors,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Div {
    let (zone, currency, runs) = {
        let model = this.engine.model();
        let currency = model.finance().then(|| {
            let code = model.currency();
            code.map_or_else(|| "Not set".to_owned(), |code| code.to_string())
        });
        let actor = model.actor(None);
        let runs = actor.is_some_and(|actor| can_run_workspace(&actor));
        (model.time_zone().to_owned(), currency, runs)
    };
    let line = "A shape, or a picture of your own";
    let picture = this.open_space().map(|space| {
        kit::setting("Picture", line, true, page).child(portraits::theirs(&space, runs, page, cx))
    });
    let line = "Shown in the sidebar and on invitations";
    let name = kit::setting("Workspace name", line, false, page);
    let field = this.people.as_ref().and_then(|people| people.name.as_ref());
    let name = match field.filter(|_| runs) {
        Some(field) => name.child(field.show(page)),
        None => name.child(kit::plain(this.title.clone(), page)),
    };
    let line = "Days and weeks start by this clock";
    let zone_row = kit::setting("Time zone", line, false, page);
    let zone_row = if runs {
        let change = |_: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
            window.dispatch_action(Box::new(ChangeTimeZone), cx);
        };
        zone_row.child(kit::select(
            "settings-zone",
            "Time zone",
            zone,
            page,
            change,
            cx,
        ))
    } else {
        zone_row.child(kit::plain(zone, page))
    };
    let currency = currency.map(|code| {
        let row = kit::setting("Currency", "For budgets, rates and reports", false, page);
        if !this.may_rates() {
            return row.child(kit::plain(code, page));
        }
        let change = |_: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
            window.dispatch_action(Box::new(ChangeCurrency), cx);
        };
        let id = "settings-currency";
        row.child(kit::select(id, "Currency", code, page, change, cx))
    });
    kit::card(page)
        .children(picture)
        .child(name)
        .child(zone_row)
        .children(currency)
        .child(makers(this, page, window, cx))
}

fn makers(
    this: &Workspace,
    page: &PageColors,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Div {
    let title = "Who can create projects";
    let row = kit::setting(title, "Admins always can", false, page);
    let now = this.project_makers();
    let value = now.map_or("Set in Roles", |at| MAKERS[at].0);
    if !this.may_set_makers() {
        return row.child(kit::plain(value, page));
    }
    let kind = Open::ProjectMakers;
    let open = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
        this.open_people_menu(kind, (MAKERS.len(), now.unwrap_or(0)), window, cx);
    };
    let button = kit::select("project-makers", title, value, page, open, cx);
    row.child(with_menu(
        this,
        (kind, Side::Right),
        button,
        window,
        cx,
        |rows, cx| {
            let items = MAKERS.iter().zip(rows).enumerate();
            let items: Vec<_> = items
                .map(|(at, ((name, _), focus))| {
                    let text = Text {
                        name: (*name).to_owned(),
                        ..Text::default()
                    };
                    let pick = cx.listener(move |this, _: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        this.set_makers(at, window, cx);
                    });
                    menu::item(*name, Some(focus), text, now == Some(at), page).on_click(pick)
                })
                .collect();
            menu::panel(title, 230., page, WALK, cx).children(items)
        },
    ))
}

/// How the app looks and behaves on this computer, and what this person gets by email.
pub(super) fn preferences(
    this: &Workspace,
    p: &Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Div {
    let line = "How the app looks and behaves for you on this computer, and what you get by email.";
    let looks = kit::paged(p, |page| looks(page, cx));
    let behavior = kit::paged(p, |page| behavior(this, page, window, cx));
    let email = kit::paged(p, |page| email::part(this, page, cx));
    kit::section("Preferences", line, None, p).child(kit::columns([looks, email], [behavior]))
}

fn looks(page: &PageColors, cx: &App) -> Div {
    let now = theme::look(cx);
    let looks: Vec<_> = Look::ALL
        .into_iter()
        .map(|look| look_card(look, look == now, page))
        .collect();
    let looks = div()
        .id("looks")
        .role(Role::RadioGroup)
        .aria_label("Appearance")
        .flex()
        .flex_wrap()
        .gap(px(12.))
        .children(looks);
    kit::part("Appearance", looks)
}

fn behavior(
    this: &Workspace,
    page: &PageColors,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Div {
    let line = hint("Ctrl with + or \u{2212} changes it anywhere");
    let size = kit::setting("Interface size", line, true, page);
    let size = size.child(zoom(this, page, window, cx));
    let (name, line) = (
        "Timer follows your tasks",
        "Moving your task to In progress starts the timer; moving it on stops it",
    );
    let on = this.prefs.auto_timer();
    let press = |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| {
        this.toggle_auto_timer(cx);
    };
    let timer = kit::setting(name, line, false, page);
    let timer = timer.child(kit::switch("auto-timer", name, on, page, press, cx));
    let (name, line) = ("Reduce motion", "Pages and menus appear without moving");
    let on = cx.reduce_motion();
    let press = |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| {
        this.toggle_reduce_motion(cx);
    };
    let motion = kit::setting(name, line, false, page);
    let motion = motion.child(kit::switch("reduce-motion", name, on, page, press, cx));
    let (name, line) = (
        "Keep running when closed",
        if crate::keys::MAC {
            "Loomis stays in the Dock, so calls and messages still reach you"
        } else {
            "Loomis stays in the system tray, so calls and messages still reach you"
        },
    );
    let on = this.prefs.stays();
    let press = |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| {
        this.toggle_stays(cx);
    };
    let stays = kit::setting(name, line, false, page);
    let stays = stays.child(kit::switch("stays-open", name, on, page, press, cx));
    let card = kit::card(page).child(size).child(motion).child(timer);
    kit::part("Behavior", card.child(stays))
}

/// The app in small, in one mode.
/// `first` and `last` round its own corners: the frame's mask is square.
fn picture(mode: Mode, first: bool, last: bool) -> Div {
    let page = tokens::page(mode);
    let bar = |width: f32, colour| div().h(px(5.)).w(px(width)).rounded(px(3.)).bg(colour);
    let side = div()
        .w(px(34.))
        .h_full()
        .border_r_1()
        .border_color(page.b1)
        .bg(page.thead)
        .when(first, |side| side.rounded_l(px(7.)))
        .p(px(7.))
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(bar(18., page.acc_fill))
        .child(bar(14., page.b4))
        .child(bar(16., page.b4));
    let body = div()
        .flex_1()
        .p(px(10.))
        .flex()
        .flex_col()
        .gap(px(7.))
        .child(bar(34., page.tx2))
        .child(bar(46., page.b4))
        .child(bar(28., page.b4));
    div()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .h_full()
        .bg(page.bg)
        .when(first, |pane| pane.rounded_l(px(7.)))
        .when(last, |pane| pane.rounded_r(px(7.)))
        .flex()
        .child(side)
        .child(body)
}

/// A look with its picture; picking it changes the app at once.
fn look_card(look: Look, on: bool, page: &PageColors) -> Stateful<Div> {
    let name = look.name();
    let modes = look.modes();
    let pictures = modes.iter().enumerate();
    let pictures = pictures.map(|(at, mode)| picture(*mode, at == 0, at + 1 == modes.len()));
    div()
        .id(name)
        .debug_selector(move || format!("look-{}", name.to_lowercase().replace(' ', "-")))
        .role(Role::RadioButton)
        .aria_label(name)
        .aria_toggled(Toggled::from(on))
        .tab_index(0)
        .flex_1()
        .min_w(px(150.))
        .p(px(8.))
        .rounded(px(14.))
        .border_1()
        .border_color(if on { page.acc_fill } else { page.b2 })
        .bg(page.card)
        .focus_visible(|card| card.border_color(FOCUS_RING))
        .clickable()
        .on_click(move |_, window, cx| theme::choose(look, window, cx))
        .child(
            div()
                .h(px(92.))
                .rounded(px(8.))
                .border_1()
                .border_color(page.b1)
                .overflow_hidden()
                .flex()
                .children(pictures),
        )
        .child(
            div()
                .pt(px(9.))
                .pb(px(2.))
                .px(px(4.))
                .flex()
                .items_center()
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .child(div().flex_1().child(name))
                .child(menu::tick(on, page)),
        )
}

fn percent(zoom: f32) -> String {
    format!("{:.0}%", zoom * 100.)
}

fn zoom(this: &Workspace, page: &PageColors, window: &Window, cx: &mut Context<Workspace>) -> Div {
    #[expect(clippy::cast_possible_truncation, reason = "a zoom fits an f32")]
    let now = this.prefs.zoom() as f32;
    let is = move |zoom: f32| (zoom - now).abs() < 0.005;
    let kind = Open::Zoom;
    let open = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
        let at = ZOOMS.iter().position(|zoom| is(*zoom)).unwrap_or(2);
        this.open_people_menu(kind, (ZOOMS.len(), at), window, cx);
    };
    let button = kit::select("zoom", "Interface size", percent(now), page, open, cx);
    with_menu(this, (kind, Side::Right), button, window, cx, |rows, cx| {
        let items = ZOOMS.into_iter().zip(rows);
        let items: Vec<_> = items
            .map(|(zoom, focus)| {
                let text = Text {
                    name: percent(zoom),
                    ..Text::default()
                };
                let pick = cx.listener(move |this, _: &ClickEvent, window, cx| {
                    cx.stop_propagation();
                    this.close_people_popup(window, cx);
                    this.set_zoom(zoom, window, cx);
                });
                let id = format!("zoom-{}", percent(zoom));
                menu::item(id, Some(focus), text, is(zoom), page).on_click(pick)
            })
            .collect();
        menu::panel("Interface size", 150., page, WALK, cx).children(items)
    })
}
