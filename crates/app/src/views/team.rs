//! A project's people as overlapping faces, on every page that names them: a press on a face
//! narrows the page to that person's tasks, and the button after the faces lists everyone.
use std::collections::HashMap;

use domain::{Layout, MembershipStatus, ProjectId, ProjectRole, UserId, can_invite};
use gpui_kit::{
    ClickEvent, Div, ElementId, Role, SharedString, Stateful, Toggled, Window,
    component::tooltip::Tooltip, div, prelude::*,
};

use super::{
    Workspace,
    conversation::initials,
    panel::Aim,
    picker::{Choice, Picker, Value},
    project_header::avatar_slots,
    sprints::kit::Person,
    view_bar::toggle,
};
use crate::{
    icons::Icon,
    motion,
    scale::px,
    spots,
    theme::Palette,
    ui::{self, tokens},
};

/// Faces shown before "+N".
pub(super) const FACES: usize = 4;

pub(super) const fn role_name(role: ProjectRole) -> &'static str {
    match role {
        ProjectRole::Lead => "Lead",
        ProjectRole::Member => "Member",
        ProjectRole::Viewer => "Viewer",
    }
}

/// How a row of faces is drawn: each face's size and text, and the colour round it.
pub(super) struct Look {
    pub(super) size: f32,
    pub(super) text: f32,
    pub(super) ring: gpui_kit::Rgba,
}

/// The project's active people in join order, with their role in it.
pub(super) fn people(
    model: &client::Model,
    slots: &HashMap<UserId, usize>,
    project: ProjectId,
) -> Vec<(Person, ProjectRole)> {
    let mut team: Vec<_> = model
        .members()
        .filter(|m| m.status == MembershipStatus::Active)
        .filter_map(|m| {
            let person = Person {
                user: m.user,
                name: m.name.clone(),
                slot: slots.get(&m.user).copied(),
            };
            Some((person, model.project_role(project, m.user)?))
        })
        .collect();
    team.sort_unstable_by_key(|(person, _)| person.user);
    team
}

impl Workspace {
    /// Whom the open page shows the tasks of, when it keeps that itself: Sprints, Backlog and
    /// Timeline.
    fn page_people(&mut self) -> Option<&mut Vec<UserId>> {
        let sprints = self.sprints.as_mut().map(|screen| &mut screen.who);
        let backlog = self.backlog.as_mut().map(|screen| &mut screen.people);
        let timeline = self.timeline.as_mut().map(|screen| &mut screen.who);
        sprints.or(backlog).or(timeline)
    }

    /// Whom the open page is narrowed to; `None` on a page without tasks.
    fn chosen_people(&mut self) -> Option<Vec<UserId>> {
        if self.docs.is_some() || self.mine.is_some() {
            return None;
        }
        if let Some(people) = self.page_people() {
            return Some(people.clone());
        }
        let assignees = &self.view.filter.assignees;
        Some(assignees.iter().copied().flatten().collect())
    }

    /// Shows only `user`'s tasks too, or takes them out again. From a page without tasks it opens
    /// the board with theirs.
    pub(super) fn show_team_person(
        &mut self,
        project: ProjectId,
        user: UserId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.chosen_people().is_none() {
            self.select_project(project, window, cx);
            self.set_layout(Layout::Board, window, cx);
            self.change_view(cx, |view| view.filter.assignees = vec![Some(user)]);
        } else if let Some(people) = self.page_people() {
            toggle(people, user);
            cx.notify();
        } else {
            self.toggle_filter(Value::Assignee(Some(user)), cx);
        }
    }

    /// What a row of [`Self::open_team`]'s picker does; the people stay listed for the next one.
    pub(super) fn team_picked(
        &mut self,
        project: ProjectId,
        value: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let leaves = self.chosen_people().is_none();
        match value {
            Value::Assignee(Some(user)) => {
                if leaves {
                    self.close_picker(window, cx);
                }
                self.show_team_person(project, user, window, cx);
            }
            Value::Invite => {
                self.close_picker(window, cx);
                self.open_people(window, cx);
            }
            _ => {}
        }
    }

    /// Everyone in `project` with their role, and Invite for those who may.
    fn open_team(&mut self, project: ProjectId, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = self.chosen_people();
        let (team, slots) = {
            let model = self.engine.model();
            let slots = avatar_slots(&model);
            (people(&model, &slots, project), slots)
        };
        let mut choices: Vec<Choice> = team
            .into_iter()
            .map(|(person, role)| Choice {
                label: person.name.into(),
                value: Value::Assignee(Some(person.user)),
                icon: None,
                detail: Some(role_name(role)),
            })
            .collect();
        let may_add = self.may_manage(project)
            || (self.engine.model().actor(None)).is_some_and(|actor| can_invite(&actor));
        if may_add {
            choices.push(Choice {
                label: "Invite or add people…".into(),
                value: Value::Invite,
                icon: None,
                detail: None,
            });
        }
        self.show_picker(Aim::Team(project), window, cx, |window, cx| {
            let picker = Picker::new("Find someone", choices, None, window, cx).faces(slots);
            match chosen {
                Some(chosen) => {
                    let ticked = chosen.into_iter().map(|user| Value::Assignee(Some(user)));
                    picker.multi(ticked.collect())
                }
                None => picker,
            }
        });
    }
}

/// A person with their name and role in words, as their face's tooltip says it.
pub(super) fn named((person, role): (Person, ProjectRole)) -> (Person, SharedString) {
    let tip = format!("{}, {}", person.name, role_name(role));
    (person, tip.into())
}

/// `people` as overlapping faces that lift under the pointer. A face in `chosen` stands apart with
/// a ring round it. `press` makes the face at a place a control, or leaves it a picture.
pub(super) fn faces(
    id: &SharedString,
    people: &[(Person, SharedString)],
    chosen: &[UserId],
    look: &Look,
    press: impl Fn(&Person, Stateful<Div>) -> Stateful<Div>,
    p: &Palette,
) -> Div {
    let page = tokens::page(p.mode);
    let picked = |at: usize| (people.get(at)).is_some_and(|(who, _)| chosen.contains(&who.user));
    div()
        .flex()
        .children(people.iter().enumerate().map(|(at, (person, tip))| {
            let name = SharedString::from(format!("{id}-{at}"));
            let (selector, tip) = (name.to_string(), tip.clone());
            let ring = if picked(at) { page.acc } else { look.ring };
            let apart = at > 0 && (picked(at) || picked(at - 1));
            let face = div()
                .id(name.clone())
                .debug_selector(move || selector)
                .flex_none()
                .rounded_full()
                .border_2()
                .border_color(ring)
                .focus_visible(|face| face.border_color(tokens::FOCUS_RING))
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .child(initials(&person.name, person.slot, look.size, look.text, p));
            let face = press(person, face);
            div()
                .when(at > 0, |face| face.ml(px(if apart { 1. } else { -6. })))
                .child(motion::hover(
                    (ElementId::from(name), "lift"),
                    face,
                    |face, t| face.relative().top(px(-3. * t)),
                ))
        }))
}

/// The pill in a page's header: the first four faces, then a button that lists everyone.
pub(super) fn stack(
    this: &mut Workspace,
    project: ProjectId,
    id: &'static str,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let chosen = this.chosen_people();
    let (team, lead) = {
        let model = this.engine.model();
        let lead = (model.project(project).and_then(|row| row.lead))
            .and_then(|user| model.member(user))
            .map(|member| member.name.clone());
        (people(&model, &avatar_slots(&model), project), lead)
    };
    let count = team.len();
    let mut label = if count == 1 {
        "1 person".to_owned()
    } else {
        format!("{count} people")
    };
    if let Some(lead) = lead {
        label = format!("{label}, led by {lead}");
    }
    let handles: Vec<_> = (0..count.min(FACES))
        .map(|at| this.sidebar.keyed(&format!("{id}-{at}").into(), cx))
        .collect();
    let shown: Vec<_> = team.into_iter().take(FACES).map(named).collect();
    let look = Look {
        size: 22.,
        text: 9.,
        ring: page.seg,
    };
    let on = chosen.clone().unwrap_or_default();
    let faces = faces(
        &id.into(),
        &shown,
        &on,
        &look,
        |person, face| {
            let user = person.user;
            let at = shown.iter().position(|(shown, _)| shown.user == user);
            let named = at.and_then(|at| Some((handles.get(at)?, shown.get(at)?.1.clone())));
            face.when_some(named, |face, (focus, name)| {
                face.track_focus(focus).aria_label(name)
            })
            .role(Role::Button)
            .cursor_pointer()
            // Off the pages with tasks a face is a way to them, not a switch.
            .when(chosen.is_some(), |face| {
                face.aria_toggled(Toggled::from(on.contains(&user)))
            })
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.show_team_person(project, user, window, cx);
            }))
        },
        p,
    );
    let more = SharedString::from(format!("{id}-more"));
    let focus = this.sidebar.keyed(&more, cx);
    let selector = more.to_string();
    let hov = page.hov;
    let rest = count.saturating_sub(FACES);
    let everyone = div()
        .id(more)
        .debug_selector(move || selector)
        .role(Role::Button)
        .aria_label("Show everyone")
        .track_focus(&focus)
        .relative()
        .h(px(26.))
        .min_w(px(24.))
        .px(px(5.))
        .rounded_full()
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .flex()
        .items_center()
        .justify_center()
        .gap(px(3.))
        .text_size(px(12.5))
        .text_color(page.tx3)
        .cursor_pointer()
        .hover(move |button| button.bg(hov))
        .focus_visible(|button| button.border_color(tokens::FOCUS_RING))
        .tooltip(|window, cx| Tooltip::new("Show everyone").build(window, cx))
        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
            this.open_team(project, window, cx);
        }))
        .when(rest > 0, |button| button.child(format!("+{rest}")))
        .child(ui::icon(Icon::ChevronDown, 12., page.tx3))
        .child(spots::spot(Some(&focus)));
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .role(Role::Group)
        .aria_label(label)
        .flex_none()
        .h(px(34.))
        .px(px(4.))
        .rounded_full()
        .bg(page.seg)
        .flex()
        .items_center()
        .gap(px(2.))
        .child(faces)
        .child(everyone)
}
