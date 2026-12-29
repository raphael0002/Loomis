//! Invite people: several addresses at once, the role they get and the projects they start in.
use crate::ui::Clickable as _;
use domain::{
    Held, InvitationId, Level, MembershipStatus, Permission, ProjectId, ProjectRole, RoleId,
    RoleKind, can_invite, can_invite_as, can_set_project_role, company_domain, invite_email,
};
use gpui_kit::{
    AnyElement, App, ClickEvent, Div, Entity, FocusHandle, Focusable as _, FontWeight, Role,
    SharedString, Stateful, Subscription, Toggled, Window,
    component::input::{Backspace, Input, InputEvent, InputState},
    div,
    prelude::*,
    transparent_black,
};
use protocol::{Op, RoleRow};
use uuid::Uuid;

use super::{super::Workspace, kit, members::Listed};
use crate::{
    components::scroller::Scroller,
    icons::Icon,
    scale::px,
    theme,
    ui::{
        self,
        tokens::{self, PageColors},
    },
};

const PLACEHOLDER: &str = "name@company.com, or paste a list";

/// The invitation being written.
pub(super) struct Invite {
    field: Entity<InputState>,
    /// The addresses so far, wrong ones too, so they can be put right.
    emails: Vec<String>,
    role: RoleId,
    roles: Vec<(RoleId, FocusHandle)>,
    projects: Vec<ProjectId>,
    /// Why it was not sent.
    error: Option<SharedString>,
    ends: kit::Ends,
    _typed: Subscription,
}

impl Invite {
    /// Whether closing it would lose an address.
    pub(super) fn typed(&self, cx: &App) -> bool {
        !self.emails.is_empty() || !self.field.read(cx).value().is_empty()
    }
}

/// A role an invitation can give.
struct Offer {
    id: RoleId,
    name: String,
    about: String,
    guest: bool,
    /// Sees every project, so none are picked.
    everywhere: bool,
}

/// Who an address belongs to already.
enum Known {
    No,
    Member(String),
    Suspended(String),
    Banned,
    Invited,
}

fn offer(role: &RoleRow) -> Offer {
    Offer {
        id: role.id,
        name: role.name.clone(),
        about: role.description.clone(),
        guest: role.kind.guest(),
        everywhere: role.rights.level(Permission::SeeProjects) == Level::All,
    }
}

/// The addresses in a typed or pasted text, and what is left to finish.
fn split_addresses(text: &str) -> (Vec<String>, &str) {
    let between = |c: char| c.is_whitespace() || matches!(c, ',' | ';' | '<' | '>');
    let Some((end, last)) = text.char_indices().rev().find(|(_, c)| between(*c)) else {
        return (Vec::new(), text);
    };
    let (done, rest) = text.split_at(end + last.len_utf8());
    let words = done.split(between).filter(|word| !word.is_empty());
    // "Mina Tamang <mina@acme.studio>" holds one address and a name.
    let named = done.contains('<');
    let found = words
        .filter(|word| !named || word.contains('@'))
        .map(str::to_lowercase)
        .collect();
    (found, rest)
}

impl Workspace {
    fn invite_offers(&self) -> Vec<Offer> {
        let model = self.engine.model();
        let Some(actor) = model.actor(None) else {
            return Vec::new();
        };
        let roles = model.roles().into_iter();
        roles
            .filter(|role| {
                let held = Held {
                    kind: role.kind,
                    rights: role.rights,
                };
                // A workspace is handed over in Roles, never by an invitation.
                role.kind != RoleKind::Owner && can_invite_as(&actor, &held)
            })
            .map(offer)
            .collect()
    }

    /// The projects I may put someone in, by name.
    fn invite_projects(&self) -> Vec<(ProjectId, String, String)> {
        let model = self.engine.model();
        let mut projects: Vec<_> = model
            .projects()
            .filter(|project| !project.archived)
            .filter(|project| {
                model.actor(Some(project.id)).is_some_and(|actor| {
                    can_set_project_role(&actor, RoleKind::Member, Some(ProjectRole::Member))
                })
            })
            .map(|project| (project.id, project.name.clone(), project.color.clone()))
            .collect();
        projects.sort_by_cached_key(|(_, name, _)| name.to_lowercase());
        projects
    }

    fn known_address(&self, email: &str) -> Known {
        let model = self.engine.model();
        if model.banned_email(email).is_some() {
            return Known::Banned;
        }
        if let Some(member) = model.members().find(|member| member.email == email) {
            return match member.status {
                MembershipStatus::Archived => Known::Suspended(member.name.clone()),
                MembershipStatus::Active => Known::Member(member.name.clone()),
            };
        }
        let now = jiff::Timestamp::now().as_millisecond();
        let waiting = model.invitations().into_iter();
        let mut open = waiting.filter(|row| row.expires_ms > now);
        if open.any(|row| row.email == email) {
            Known::Invited
        } else {
            Known::No
        }
    }

    /// Why `email` cannot be invited.
    fn address_error(&self, email: &str) -> Option<String> {
        if invite_email(email).is_err() {
            return Some(format!("{email} isn’t a complete email address."));
        }
        match self.known_address(email) {
            Known::No => None,
            Known::Member(name) => Some(format!("{name} is already here.")),
            Known::Suspended(name) => Some(format!(
                "{name} is suspended. Let them back in from Suspended."
            )),
            Known::Banned => Some(format!(
                "{email} is banned. Lift the ban from Suspended first."
            )),
            Known::Invited => Some(format!(
                "{email} already has an invitation. Send it again from Invited."
            )),
        }
    }

    /// I, and "Invite people".
    pub(in crate::views) fn start_invite(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let may = (self.engine.model().actor(None)).is_some_and(|actor| can_invite(&actor));
        let offers = self.invite_offers();
        // Most people who join are plain members; without that role, the last one offered.
        let first = {
            let model = self.engine.model();
            let plain = model.roles().into_iter();
            let mut plain = plain.filter(|role| role.kind == RoleKind::Member);
            plain
                .find(|role| offers.iter().any(|offer| offer.id == role.id))
                .map(|role| role.id)
        };
        let Some(role) = first
            .or_else(|| offers.last().map(|offer| offer.id))
            .filter(|_| may)
        else {
            return self.show_toast("Your role can't invite people.", cx);
        };
        if self.people.is_none() {
            self.open_people(window, cx);
        }
        self.close_people_popup(window, cx);
        self.leave_focus(window, cx);
        let field = cx.new(|cx| InputState::new(window, cx).placeholder(PLACEHOLDER));
        let typed =
            cx.subscribe_in(
                &field,
                window,
                |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => this.take_addresses(false, window, cx),
                    InputEvent::PressEnter { .. } | InputEvent::Blur => {
                        this.take_addresses(true, window, cx);
                    }
                    InputEvent::Focus => {}
                },
            );
        field.update(cx, |field, cx| field.focus(window, cx));
        if let Some(people) = &mut self.people {
            people.invite = Some(Invite {
                field,
                emails: Vec::new(),
                role,
                roles: offers
                    .iter()
                    .map(|offer| (offer.id, cx.focus_handle().tab_stop(true)))
                    .collect(),
                projects: Vec::new(),
                error: None,
                ends: kit::Ends::new(cx),
                _typed: typed,
            });
        }
        cx.notify();
    }

    fn invite_mut(&mut self) -> Option<&mut Invite> {
        self.people.as_mut()?.invite.as_mut()
    }

    /// Turns finished addresses in the field into chips: those followed by a comma or a space,
    /// or, when `all`, whatever is there.
    fn take_addresses(&mut self, all: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(invite) = self.invite_mut() else {
            return;
        };
        let text = invite.field.read(cx).value().to_string();
        let (mut found, rest) = split_addresses(&text);
        let mut rest = rest.to_owned();
        if all && !rest.is_empty() {
            found.push(std::mem::take(&mut rest).to_lowercase());
        }
        if !text.is_empty() {
            invite.error = None;
        }
        if text != rest {
            for email in found {
                if !invite.emails.contains(&email) {
                    invite.emails.push(email);
                }
            }
            let field = invite.field.clone();
            field.update(cx, |field, cx| field.set_value(rest, window, cx));
        }
        cx.notify();
    }

    fn drop_address(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(invite) = self.invite_mut() {
            invite.emails.remove(at);
            invite.error = None;
            let field = invite.field.focus_handle(cx);
            field.focus(window, cx);
        }
        cx.notify();
    }

    /// Why the invitation cannot be sent yet.
    fn invite_error(&self, offer: &Offer) -> Option<String> {
        let invite = self.people.as_ref()?.invite.as_ref()?;
        if invite.emails.is_empty() {
            return Some("Add at least one email address.".to_owned());
        }
        let wrong = invite.emails.iter().find_map(|at| self.address_error(at));
        wrong.or_else(|| {
            (offer.guest && invite.projects.is_empty())
                .then(|| "Choose at least one project for a guest.".to_owned())
        })
    }

    fn send_invite(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.take_addresses(true, window, cx);
        let Some(role) = self.invite_mut().map(|invite| invite.role) else {
            return;
        };
        let offers = self.invite_offers();
        let Some(offer) = offers.iter().find(|offer| offer.id == role) else {
            return self.show_toast("Your role can't invite people with that role.", cx);
        };
        if let Some(error) = self.invite_error(offer) {
            if let Some(invite) = self.invite_mut() {
                invite.error = Some(error.into());
                let field = invite.field.focus_handle(cx);
                field.focus(window, cx);
            }
            return cx.notify();
        }
        let Some(invite) = self.invite_mut() else {
            return;
        };
        let projects = if offer.everywhere {
            Vec::new()
        } else {
            invite.projects.clone()
        };
        let sent: Vec<(InvitationId, String)> = invite
            .emails
            .iter()
            .map(|email| (InvitationId::from_uuid(Uuid::now_v7()), email.clone()))
            .collect();
        let ops = sent
            .iter()
            .map(|(id, email)| Op::Invite {
                id: *id,
                email: email.clone(),
                role,
                projects: projects.clone(),
            })
            .collect();
        let Some(step) = self.edit(ops, cx) else {
            return;
        };
        self.close_people_popup(window, cx);
        let done = match sent.as_slice() {
            [(_, email)] => format!("Invited {email}"),
            several => format!("Invited {} people", several.len()),
        };
        if let Some((id, _)) = sent.first() {
            self.show_person(Listed::Invited, id.as_uuid(), window, cx);
        }
        self.show_undo(done, step, cx);
    }

    /// Whether an address is not of the company I am in.
    fn is_outside(&self, email: &str) -> bool {
        let model = self.engine.model();
        let me = model.me();
        let mine = model.member(me).map(|member| member.email.as_str());
        let company = mine.and_then(company_domain);
        company.is_some_and(|company| {
            let domain = email.rsplit_once('@').map(|(_, domain)| domain);
            domain.is_some_and(|domain| domain != company)
        })
    }
}

/// The dialog, while it is open.
pub(super) fn render(
    this: &Workspace,
    page: &PageColors,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let invite = this.people.as_ref()?.invite.as_ref()?;
    let offers = this.invite_offers();
    let offer = offers.iter().find(|offer| offer.id == invite.role);
    let title = div()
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
                .child("Invite people"),
        )
        .child(
            kit::button("invite-close", "Close", page, kit::close, cx)
                .track_focus(&invite.ends.first)
                .size(px(32.))
                .px_0()
                .border_color(transparent_black())
                .bg(transparent_black())
                .child(ui::icon(Icon::Cancel, 15., page.mu)),
        );
    let fields = Scroller::new("invite-fields", Role::Group, "Invitation", page.menu)
        .px(px(20.))
        .pt(px(16.))
        .pb(px(20.))
        .flex()
        .flex_col()
        .gap(px(18.))
        .child(addresses(this, invite, offer, page, cx))
        .child(roles(invite, &offers, page, cx))
        .child(projects(this, invite, offer, page, cx));
    let send = match invite.emails.len() {
        0 | 1 => "Send invitation".to_owned(),
        several => format!("Send {several} invitations"),
    };
    let foot = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(10.))
        .py(px(12.))
        .pl(px(20.))
        .pr(px(16.))
        .border_t_1()
        .border_color(page.b1)
        .child(
            div()
                .flex_1()
                .min_w(px(180.))
                .text_size(px(12.5))
                .text_color(page.mu)
                .child("Invitations expire after 7 days."),
        )
        .child(kit::button("invite-cancel", "Cancel", page, kit::close, cx).child("Cancel"))
        .child(
            kit::primary(
                "invite-send",
                send.clone(),
                page,
                Workspace::send_invite,
                cx,
            )
            .track_focus(&invite.ends.last)
            .child(send),
        );
    let body = div()
        .min_h_0()
        .flex()
        .flex_col()
        .child(title)
        .child(fields)
        .child(foot);
    let dialog = kit::Dialog {
        id: "invite",
        label: "Invite people".into(),
        width: 540.,
        top: 0.1,
        stays: invite.typed(cx),
    };
    Some(dialog.show(&invite.ends, body, page, window, cx))
}

fn label(text: &'static str) -> Div {
    div()
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .child(text)
}

/// One address, red when it cannot be invited, with a button that takes it out.
fn address(
    this: &Workspace,
    at: usize,
    email: &str,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let wrong = this.address_error(email).is_some();
    let (fill, ink) = if wrong {
        (page.bad_bg, page.bad_fg)
    } else {
        (page.seg, page.tx)
    };
    let remove = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
        this.drop_address(at, window, cx);
    };
    div()
        .h(px(28.))
        .max_w_full()
        .pl(px(10.))
        .pr(px(4.))
        .rounded(px(8.))
        .bg(fill)
        .text_color(ink)
        .text_size(px(13.))
        .flex()
        .items_center()
        .gap(px(4.))
        .child(div().min_w_0().truncate().child(email.to_owned()))
        .child(
            kit::button(
                format!("invite-drop-{at}"),
                format!("Remove {email}"),
                page,
                remove,
                cx,
            )
            .size(px(20.))
            .px_0()
            .rounded(px(6.))
            .border_color(transparent_black())
            .bg(transparent_black())
            .child(ui::icon(Icon::Cancel, 11., ink)),
        )
}

/// The addresses as chips, the field after them, and a line of help, warning or error.
fn addresses(
    this: &Workspace,
    invite: &Invite,
    offer: Option<&Offer>,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let outside = invite
        .emails
        .iter()
        .filter(|at| this.is_outside(at))
        .count();
    let guest = offer.is_some_and(|offer| offer.guest);
    let (role, text, ink): (_, SharedString, _) = if let Some(error) = &invite.error {
        (Role::Alert, error.clone(), page.bad_fg)
    } else if outside > 0 && !guest {
        let who = match outside {
            1 => "One address is".to_owned(),
            several => format!("{several} addresses are"),
        };
        let text = format!("{who} outside {}. Guest is safer for clients.", this.title);
        (Role::Status, text.into(), page.warn_fg)
    } else {
        let text = "Press Enter or comma after each one.";
        (Role::Label, text.into(), page.mu)
    };
    let chips = invite.emails.iter().enumerate();
    let chips = chips.map(|(at, email)| address(this, at, email, page, cx));
    let chips: Vec<Div> = chips.collect();
    let empty = invite.field.read(cx).value().is_empty();
    let last = invite.emails.len().checked_sub(1).filter(|_| empty);
    let edge = if invite.error.is_some() {
        page.bad_fg
    } else {
        page.b2
    };
    let field = div()
        .id("invite-field")
        .min_h(px(44.))
        .px(px(8.))
        .py(px(7.))
        .rounded(px(11.))
        .border_1()
        .border_color(edge)
        .bg(page.card)
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(6.))
        .capture_action(cx.listener(move |this, _: &Backspace, window, cx| {
            if let Some(last) = last {
                cx.stop_propagation();
                this.drop_address(last, window, cx);
            }
        }))
        .children(chips)
        .child(
            div()
                .flex_1()
                .min_w(px(180.))
                .h(px(28.))
                .flex()
                .items_center()
                .child(
                    Input::new(&invite.field)
                        .aria_label("Email addresses")
                        .appearance(false)
                        .px(px(4.))
                        .py_0()
                        .text_size(px(13.5)),
                ),
        );
    div()
        .flex()
        .flex_col()
        .gap(px(7.))
        .child(label("Email addresses"))
        .child(field)
        .child(
            div()
                .id("invite-note")
                .role(role)
                .aria_label(text.clone())
                .text_size(px(12.5))
                .text_color(ink)
                .child(text),
        )
}

/// The roles as radios, each with what it is for.
fn roles(invite: &Invite, offers: &[Offer], page: &PageColors, cx: &mut Context<Workspace>) -> Div {
    let rows = offers.iter().filter_map(|offer| {
        let (_, focus) = invite.roles.iter().find(|(role, _)| *role == offer.id)?;
        let (id, on, hov) = (offer.id, invite.role == offer.id, page.hov);
        let selector = format!("invite-as-{}", offer.name.to_lowercase());
        let dot = div()
            .size(px(16.))
            .flex_none()
            .rounded_full()
            .border_color(if on { page.acc_fill } else { page.b4 })
            .map(|dot| if on { dot.border_5() } else { dot.border_1() });
        Some(
            div()
                .id(SharedString::from(selector.clone()))
                .debug_selector(move || selector)
                .role(Role::RadioButton)
                .aria_label(offer.name.clone())
                .aria_toggled(Toggled::from(on))
                .track_focus(focus)
                .min_h(px(44.))
                .px(px(10.))
                .py(px(5.))
                .rounded(px(9.))
                .border_1()
                .border_color(transparent_black())
                .focus_visible(|row| row.border_color(tokens::FOCUS_RING))
                .when(on, |row| row.bg(hov))
                .hover(move |row| row.bg(hov))
                .clickable()
                .flex()
                .items_center()
                .gap(px(11.))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    if let Some(invite) = this.invite_mut() {
                        invite.role = id;
                        invite.error = None;
                    }
                    cx.notify();
                }))
                .child(dot)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(1.))
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_weight(FontWeight::MEDIUM)
                                .child(offer.name.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(page.mu)
                                .child(offer.about.clone()),
                        ),
                ),
        )
    });
    let rows: Vec<Stateful<Div>> = rows.collect();
    div()
        .flex()
        .flex_col()
        .gap(px(7.))
        .child(label("Role"))
        .child(
            div()
                .id("invite-role")
                .role(Role::RadioGroup)
                .aria_label("Role")
                .p(px(4.))
                .rounded(px(12.))
                .border_1()
                .border_color(page.b1)
                .children(rows),
        )
}

/// The projects as chips, or that the role sees all of them.
fn projects(
    this: &Workspace,
    invite: &Invite,
    offer: Option<&Offer>,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let everywhere = offer.is_some_and(|offer| offer.everywhere);
    let guest = offer.is_some_and(|offer| offer.guest);
    let note: SharedString = match offer {
        Some(offer) if offer.everywhere => {
            format!("The {} role sees every project", offer.name).into()
        }
        _ if guest => "Choose at least one".into(),
        _ => "You can change this later".into(),
    };
    let ink = if guest && invite.projects.is_empty() {
        page.warn_fg
    } else {
        page.mu
    };
    let chips = this.invite_projects().into_iter().enumerate();
    let chips = chips.map(|(at, (project, name, colour))| {
        let on = invite.projects.contains(&project);
        let toggle = move |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| {
            if let Some(invite) = this.invite_mut() {
                invite.error = None;
                let had = invite.projects.len();
                invite.projects.retain(|id| *id != project);
                if invite.projects.len() == had {
                    invite.projects.push(project);
                }
            }
            cx.notify();
        };
        kit::button(
            format!("invite-project-{at}"),
            name.clone(),
            page,
            toggle,
            cx,
        )
        .role(Role::CheckBox)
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
                .bg(theme::hex(&colour, page.mu)),
        )
        .child(name)
    });
    let chips: Vec<Stateful<Div>> = if everywhere {
        Vec::new()
    } else {
        chips.collect()
    };
    div()
        .flex()
        .flex_col()
        .gap(px(7.))
        .child(
            div()
                .flex()
                .items_baseline()
                .gap(px(8.))
                .child(label("Projects"))
                .child(div().text_size(px(13.)).text_color(ink).child(note)),
        )
        .children((!chips.is_empty()).then(|| div().flex().flex_wrap().gap(px(6.)).children(chips)))
}

#[cfg(test)]
mod tests;
