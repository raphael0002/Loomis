//! Settings' Members: the invite card, and everyone as a table with their role and finance access
//! (`design/v3/source/Settings.dc.html:47-94`).
use domain::{UserId, WorkspaceRole, can_manage_member, finance_denied};
use uuid::Uuid;

use gpui_kit::{
    BoxShadow, Div, FocusHandle, FontWeight, Role, SharedString, Stateful, Toggled, Window,
    component::input::Input, div, prelude::*, relative, transparent_black,
};

use super::{
    super::{
        NextIssue, PreviousIssue, Workspace, conversation::initials, mine::menu::place,
        project_header::avatar_slots,
    },
    Person, primary, role_label,
    sections::{head, heading_cell, table, table_head},
};
use crate::{
    components::segmented::{self, Size},
    icons::Icon,
    motion,
    scale::px,
    spots, theme, ui,
    ui::tokens,
};

/// The roles an invite or a role menu offers, and what each may do (`Settings.dc.html:218`).
/// Owners come from R's picker.
pub(super) const OFFERED: [(WorkspaceRole, &str, &str); 3] = [
    (
        WorkspaceRole::Admin,
        "Admin",
        "Members, projects and integrations",
    ),
    (
        WorkspaceRole::Member,
        "Member",
        "Full access to their projects",
    ),
    (
        WorkspaceRole::Guest,
        "Guest",
        "Comment, and edit their own tasks",
    ),
];

/// The table's columns, as parts of its width.
const COLUMNS: [(&str, f32); 4] = [
    ("Member", 0.4),
    ("Role", 0.2),
    ("Finance access", 0.18),
    ("Status", 0.22),
];

/// The open role menu: whose, what it offers, and its rows' focus.
pub(super) struct RoleMenu {
    user: UserId,
    rows: Vec<(WorkspaceRole, FocusHandle)>,
}

impl Workspace {
    /// The roles I may give `person`; none for an owner, whose button the design leaves dead.
    fn offered_roles(&self, person: UserId) -> Vec<WorkspaceRole> {
        let model = self.engine.model();
        let (Some(actor), Some(member)) = (model.actor(None), model.member(person)) else {
            return Vec::new();
        };
        if member.role == WorkspaceRole::Owner {
            return Vec::new();
        }
        OFFERED
            .iter()
            .map(|(role, ..)| *role)
            .filter(|role| can_manage_member(&actor, Some(member.role), *role, person))
            .collect()
    }

    fn toggle_role_menu(&mut self, user: UserId, window: &mut Window, cx: &mut Context<Self>) {
        let open = self
            .people
            .as_ref()
            .and_then(|people| people.menu.as_ref())
            .is_some_and(|menu| menu.user == user);
        if open {
            self.close_role_menu(window, cx);
            return;
        }
        let current = self.engine.model().member(user).map(|member| member.role);
        let rows: Vec<(WorkspaceRole, FocusHandle)> = self
            .offered_roles(user)
            .into_iter()
            .map(|role| (role, cx.focus_handle()))
            .collect();
        let at = rows
            .iter()
            .position(|(role, _)| Some(*role) == current)
            .unwrap_or(0);
        if let Some((_, row)) = rows.get(at) {
            row.focus(window, cx);
        }
        if let Some(people) = &mut self.people {
            people.menu = Some(RoleMenu { user, rows });
        }
        cx.notify();
    }

    /// True if a role menu was open; its member's row gets the keys back.
    pub(super) fn close_role_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(menu) = self.people.as_mut().and_then(|people| people.menu.take()) else {
            return false;
        };
        self.focus_person(menu.user, window, cx);
        cx.notify();
        true
    }

    fn step_role_menu(&self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.people.as_ref().and_then(|people| people.menu.as_ref()) else {
            return;
        };
        let count = menu.rows.len();
        let focused = |(_, row): &(WorkspaceRole, FocusHandle)| row.is_focused(window);
        let next = match menu.rows.iter().position(focused) {
            None => 0,
            Some(at) if forward => (at + 1) % count,
            Some(at) => (at + count - 1) % count,
        };
        if let Some((_, row)) = menu.rows.get(next) {
            row.focus(window, cx);
        }
    }
}

/// The Members section.
pub(super) fn render(
    this: &Workspace,
    shown: &[Person],
    p: &theme::Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    let page = tokens::page(p.mode);
    let people = this.people.as_ref()?;
    let count = |status: &str| {
        shown
            .iter()
            .filter(|person| person.status(&page).0 == status)
            .count()
    };
    let line = format!(
        "{} active, {} invited. Finance access shows rates, costs and budgets.",
        count("Active"),
        count("Invited")
    );
    let invite = this.may_invite().then(|| {
        primary("people-invite", "Invite people", 36., &page)
            .track_focus(&people.invite_button)
            .pl(px(9.))
            .pr(px(11.))
            .gap(px(6.))
            .on_click(cx.listener(|this, _, window, cx| {
                if this.close_invite() {
                    cx.notify();
                } else {
                    this.start_invite(window, cx);
                }
            }))
            .child(ui::icon(Icon::Plus, 15., page.onpri))
            .child(ui::words("Invite people"))
    });
    let slots = avatar_slots(&this.engine.model());
    let last = shown.len().saturating_sub(1);
    let rows: Vec<Div> = shown
        .iter()
        .enumerate()
        .filter_map(|(at, person)| {
            let focus = people.rows.get(&person.user)?;
            let slot = slots.get(&person.user).copied();
            Some(row(this, person, (focus, slot, at == last), p, window, cx))
        })
        .collect();
    let alone = shown.len() < 2;
    Some(
        div()
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(head("Members", line, &page).children(invite))
            .children(
                invite_card(this, p, cx)
                    .map(|card| motion::rise_over("settings-in-invite", card, 0, 350)),
            )
            .child(
                table("people-table", &page)
                    .child(
                        table_head(&page)
                            .children(COLUMNS.map(|(name, width)| heading_cell(name, width))),
                    )
                    .child(
                        div()
                            .id("people-rows")
                            .role(Role::List)
                            .aria_label("Members")
                            .children(rows),
                    ),
            )
            .when(alone, |section| {
                let text = "Only you so far.";
                section.child(
                    div()
                        .id("people-empty")
                        .role(Role::Label)
                        .aria_label(text)
                        .text_size(px(12.5))
                        .text_color(page.mu)
                        .child(text),
                )
            }),
    )
}

/// The email, an optional name, the starting role and Send invite (`Settings.dc.html:53-63`).
fn invite_card(this: &Workspace, p: &theme::Palette, cx: &mut Context<Workspace>) -> Option<Div> {
    let page = tokens::page(p.mode);
    let invite = this.people.as_ref()?.invite.as_ref()?;
    let field = |input: Input, width: f32, edge| {
        div()
            .flex_1()
            .min_w(px(width))
            .h(px(34.))
            .px(px(11.))
            .rounded(px(8.))
            .border_1()
            .border_color(edge)
            .bg(page.bg)
            .flex()
            .items_center()
            .child(input.appearance(false).p_0().text_size(px(14.)))
    };
    let edge = if invite.wrong { page.bad_fg } else { page.seg };
    let actor = this.engine.model().actor(None)?;
    // As the server asks it: of someone new, not of the one who invites.
    let newcomer = UserId::from_uuid(Uuid::now_v7());
    let roles = OFFERED
        .iter()
        .zip(&invite.roles)
        .filter(|((role, ..), _)| can_manage_member(&actor, None, *role, newcomer))
        .map(|(&(role, name, _), focus)| {
            let on = invite.role == role;
            let id = SharedString::from(format!("invite-as-{}", name.to_lowercase()));
            segmented::tab(id, name, on, focus, Size::Small, p.mode)
                .role(Role::RadioButton)
                .aria_toggled(Toggled::from(on))
                .h(px(26.))
                .px(px(9.))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set_invite_role(role);
                    cx.notify();
                }))
                .child(name)
        });
    let roles = segmented::track("invite-role", "Role", Size::Small, p.mode)
        .role(Role::RadioGroup)
        .children(roles);
    Some(
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(10.))
            .p(px(13.))
            .rounded(px(14.))
            .border_1()
            .border_color(page.b2)
            .bg(page.card)
            .child(field(
                Input::new(&invite.email).aria_label("Email"),
                220.,
                edge,
            ))
            .child(field(
                Input::new(&invite.name).aria_label("Name"),
                180.,
                page.seg,
            ))
            .child(roles)
            .child(
                primary("invite-send", "Send invite", 36., &page)
                    .tab_index(0)
                    .px(px(13.))
                    .on_click(cx.listener(|this, _, window, cx| this.send_invite(window, cx)))
                    .child(ui::words("Send invite")),
            )
            .when(invite.wrong, |card| {
                let text = "Enter a valid email address.";
                card.child(
                    div()
                        .id("invite-wrong")
                        .role(Role::Alert)
                        .aria_label(text)
                        .w_full()
                        .text_size(px(12.5))
                        .text_color(page.bad_fg)
                        .child(text),
                )
            }),
    )
}

/// One member: avatar, name and email, then role, finance access and status.
fn row(
    this: &Workspace,
    person: &Person,
    (focus, slot, last): (&FocusHandle, Option<usize>, bool),
    p: &theme::Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let (user, hov) = (person.user, page.thead);
    let (status, ink) = person.status(&page);
    let project = this
        .selected
        .and_then(|id| Some(this.engine.model().project(id)?.name.clone()));
    let cell = |at: usize| {
        div()
            .w(relative(COLUMNS[at].1))
            .flex_none()
            .px(px(16.))
            .flex()
            .items_center()
    };
    let disc = slot.map_or(page.tx3, |slot| tokens::disc(slot, &page));
    let inner = div()
        .id(SharedString::from(format!("member-{user}")))
        .role(Role::ListItem)
        .aria_label(person.label(project.as_deref()))
        .track_focus(focus)
        .child(spots::spot(Some(focus)))
        .size_full()
        .flex()
        .items_center()
        .border_1()
        .border_color(transparent_black())
        .when(last, |row| row.rounded_b(px(13.)))
        .hover(move |row| row.bg(hov))
        .focus_visible(|row| row.border_color(tokens::FOCUS_RING))
        .when(person.archived, |row| row.opacity(0.6))
        .on_click(cx.listener(move |this, _, window, cx| this.focus_person(user, window, cx)))
        .child(
            cell(0)
                .gap(px(12.))
                .child(
                    initials(&person.name, slot, 32., 11., p)
                        .bg(disc)
                        .text_color(tokens::ON_DISC)
                        .font_weight(FontWeight::BOLD),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .truncate()
                                .text_size(px(14.))
                                .font_weight(FontWeight::MEDIUM)
                                .child(person.name.clone()),
                        )
                        .child(
                            div()
                                .truncate()
                                .font_family(theme::MONO)
                                .text_size(px(11.5))
                                .text_color(page.mu)
                                .child(person.email.clone()),
                        ),
                ),
        )
        .child(cell(1).child(role_cell(this, person, p, window, cx)))
        .child(cell(2).child(finance_switch(this, person, &page, cx)))
        .child(
            cell(3)
                .gap(px(7.))
                .text_size(px(12.5))
                .text_color(ink)
                .child(div().flex_none().size(px(6.)).rounded_full().bg(ink))
                .child(status),
        );
    // The rule is its own box, as the row's border is its focus ring.
    div()
        .h(px(58.))
        .when(!last, |row| row.border_b_1().border_color(page.b1))
        .child(inner)
}

/// A member's role: a button with a menu under it, or plain when I may not change it. R opens
/// the full picker on the focused row.
fn role_cell(
    this: &Workspace,
    person: &Person,
    p: &theme::Palette,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let (user, hov, name) = (person.user, page.hov, role_label(person.role));
    let may = !this.offered_roles(user).is_empty();
    let open = this
        .people
        .as_ref()
        .and_then(|people| people.menu.as_ref())
        .filter(|menu| menu.user == user);
    let button = div()
        .id(SharedString::from(format!("role-{user}")))
        .debug_selector(move || format!("role-{user}"))
        .role(Role::Button)
        .aria_label(format!("Role, {name}"))
        .h(px(30.))
        .pl(px(9.))
        .pr(px(7.))
        .rounded(px(7.))
        .border_1()
        .border_color(page.b2)
        .flex()
        .items_center()
        .gap(px(6.))
        .text_size(px(12.5))
        .child(name)
        .when(may, |button| {
            button
                .aria_expanded(open.is_some())
                .cursor_pointer()
                .hover(move |button| button.bg(hov))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.toggle_role_menu(user, window, cx);
                }))
                .child(ui::icon(Icon::ChevronDown, 12., page.mu2))
        });
    div()
        .relative()
        .child(button)
        .children(open.map(|menu| role_menu(menu, person, &page, window, cx)))
}

/// The role menu, 220 px, 4 under its button (`Settings.dc.html:80-84`).
fn role_menu(
    menu: &RoleMenu,
    person: &Person,
    page: &tokens::PageColors,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Div {
    let (user, hov) = (menu.user, page.hov);
    let rows = menu.rows.iter().filter_map(|(role, focus)| {
        let (role, name, detail) = *OFFERED.iter().find(|(offered, ..)| offered == role)?;
        let current = person.role == role;
        let row = div()
            .id(name)
            .debug_selector(move || format!("role-menu-{name}"))
            .role(Role::MenuItemRadio)
            .aria_label(name)
            .aria_toggled(Toggled::from(current))
            .track_focus(focus)
            .px(px(10.))
            .py(px(8.))
            .rounded(px(7.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .cursor_pointer()
            .when(current, |row| row.bg(page.track))
            .hover(move |row| row.bg(hov))
            .focus(move |row| row.bg(hov))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.close_role_menu(window, cx);
                this.give_role(user, role, cx);
            }))
            .child(
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(name),
            )
            .child(div().text_size(px(11.5)).text_color(page.mu).child(detail));
        Some(row)
    });
    let panel = div()
        .id("role-menu")
        .role(Role::Menu)
        .aria_label(format!("Role of {}", person.name))
        .occlude()
        .w(px(220.))
        .p(px(5.))
        .rounded(px(10.))
        .bg(page.menu)
        .border_1()
        .border_color(page.b2)
        .shadow(vec![
            BoxShadow::new(px(0.), px(16.), page.pop_sh.into()).blur_radius(px(40.)),
        ])
        .text_color(page.tx)
        .flex()
        .flex_col()
        .on_action(cx.listener(|this, _: &NextIssue, window, cx| {
            this.step_role_menu(true, window, cx);
        }))
        .on_action(cx.listener(|this, _: &PreviousIssue, window, cx| {
            this.step_role_menu(false, window, cx);
        }))
        .children(rows);
    let close = cx.listener(|this, _: &gpui_kit::MouseDownEvent, window, cx| {
        this.close_role_menu(window, cx);
    });
    place(panel, false, 4., window, close)
}

/// The 34 × 20 switch: `acc_fill` when on, else `b4`.
pub(super) fn switch(on: bool, page: &tokens::PageColors) -> Div {
    div()
        .w(px(34.))
        .h(px(20.))
        .p(px(2.))
        .rounded(px(10.))
        .bg(if on { page.acc_fill } else { page.b4 })
        .flex()
        .when(on, Styled::justify_end)
        .child(div().size(px(16.)).rounded_full().bg(gpui_kit::white()))
}

/// Finance access; dim when I may not change it, yet still pressable, so that the refusal says
/// why. F does the same on the focused row.
fn finance_switch(
    this: &Workspace,
    person: &Person,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let user = person.user;
    let may =
        this.engine.model().actor(None).is_some_and(|actor| {
            finance_denied(&actor, person.role, user, !person.finance).is_none()
        });
    switch(person.finance, page)
        .id(SharedString::from(format!("finance-{user}")))
        .debug_selector(move || format!("finance-{user}"))
        .role(Role::Switch)
        .aria_label(format!("Finance access for {}", person.name))
        .aria_toggled(Toggled::from(person.finance))
        .cursor_pointer()
        .when(!may, |switch| switch.opacity(0.6))
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            this.focus_person(user, window, cx);
            this.toggle_finance(window, cx);
        }))
}

impl Person {
    /// "Active", "Invited" or "Archived", and its colour.
    pub(super) fn status(&self, page: &tokens::PageColors) -> (&'static str, gpui_kit::Rgba) {
        if self.archived {
            ("Archived", page.mu)
        } else if self.invited {
            ("Invited", page.warn_fg)
        } else {
            ("Active", page.ok_fg)
        }
    }
}
