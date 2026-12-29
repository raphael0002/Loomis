//! The dialog that makes a milestone or release, or changes one: its name, what it is for and its
//! date on a calendar.
use std::rc::Rc;

use domain::{
    Day, DomainError, MilestoneId, MilestoneKind, SortKey, milestone_about, milestone_name,
    parse_day,
};
use gpui_kit::{
    AnyElement, App, Div, Entity, FocusHandle, Focusable, FontWeight, Role, SharedString,
    Subscription, Window,
    component::input::{Input, InputEvent, InputState},
    div,
    prelude::*,
};
use protocol::{MilestonePatch, Op, Set};
use uuid::Uuid;

use super::{Workspace, words};
use crate::{
    scale::px,
    theme,
    ui::{
        self,
        tokens::{self, PageColors},
    },
    views::{
        people::kit,
        picker::field::{DayEvent, DayField},
        planning::{field_date, today},
    },
};

/// What can be wrong in it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Name,
    About,
    Date,
}

pub(super) struct Dialog {
    ends: kit::Ends,
    /// The one being changed; `None` makes a new one.
    editing: Option<MilestoneId>,
    kind: MilestoneKind,
    /// The name, the line and the date it opened with: only what differs from them is sent, so
    /// that it takes nothing back from anybody else.
    was: (String, String, Option<Day>),
    name: Entity<InputState>,
    about: Entity<InputState>,
    /// The date as text, and the field with its calendar around it.
    target: Entity<InputState>,
    day: Entity<DayField>,
    /// The part that was refused and why, until it is put right.
    wrong: Option<(Part, &'static str)>,
    back: Option<FocusHandle>,
    _events: [Subscription; 4],
}

impl Dialog {
    /// The name, the line and the date as typed.
    fn texts(&self, cx: &App) -> [SharedString; 3] {
        [&self.name, &self.about, &self.target].map(|text| text.read(cx).value())
    }
}

impl Workspace {
    pub(super) fn new_planned(
        &mut self,
        kind: MilestoneKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(project) = self.selected else {
            return self.show_toast(self.no_project_yet(), cx);
        };
        if !self.may_set_dates(project) {
            let words = words(kind);
            let text = format!("Only admins and the project lead make {}.", words.many);
            return self.show_toast(text, cx);
        }
        self.open_milestones(window, cx);
        if let Some(screen) = &mut self.milestones {
            screen.kind = kind;
        }
        self.show_planned_dialog(None, kind, window, cx);
    }

    pub(super) fn edit_planned(
        &mut self,
        id: MilestoneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(kind) = self.planned_row(id).map(|row| row.kind) {
            self.show_planned_dialog(Some(id), kind, window, cx);
        }
    }

    fn show_planned_dialog(
        &mut self,
        editing: Option<MilestoneId>,
        kind: MilestoneKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = editing.and_then(|id| self.planned_row(id));
        let was = now.map_or_else(
            || (String::new(), String::new(), None),
            |row| (row.name, row.description, row.target),
        );
        let (name, about, target) = was.clone();
        let mut field = |hint: &'static str, value: String| {
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(hint)
                    .default_value(value)
            })
        };
        let name = field(
            match kind {
                MilestoneKind::Goal => "for example, Beta ready",
                MilestoneKind::Release => "for example, 1.2",
            },
            name,
        );
        let about = field("What it is for, in a line", about);
        let target = field("Pick a date", target.map_or_else(String::new, field_date));
        let day = cx.new(|cx| {
            let label = ("planned-date", "Target date, optional");
            DayField::new(label, target.clone(), Rc::new(|_| true), window, cx).clearable()
        });
        let heard = |this: &mut Self,
                     _: &Entity<InputState>,
                     event: &InputEvent,
                     window: &mut Window,
                     cx: &mut Context<Self>| match event {
            InputEvent::PressEnter { .. } => this.save_planned(window, cx),
            InputEvent::Change => this.put_right(cx),
            _ => {}
        };
        let events = [
            cx.subscribe_in(&name, window, heard),
            cx.subscribe_in(&about, window, heard),
            cx.subscribe_in(&target, window, |this, _, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.put_right(cx);
                }
            }),
            cx.subscribe_in(&day, window, |this, _, event, window, cx| match event {
                DayEvent::Picked => this.put_right(cx),
                DayEvent::Enter => this.save_planned(window, cx),
            }),
        ];
        let ends = kit::Ends {
            first: name.focus_handle(cx),
            ..kit::Ends::new(cx)
        };
        let back = window.focused(cx);
        name.update(cx, |name, cx| name.focus(window, cx));
        if let Some(screen) = &mut self.milestones {
            screen.dialog = Some(Dialog {
                ends,
                editing,
                kind,
                was,
                name,
                about,
                target,
                day,
                wrong: None,
                back,
                _events: events,
            });
        }
        cx.notify();
    }

    fn planned_dialog(&mut self) -> Option<&mut Dialog> {
        self.milestones.as_mut()?.dialog.as_mut()
    }

    /// True if the dialog was open; the keyboard goes back where it was.
    pub(in crate::views) fn close_planned_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let open = self
            .milestones
            .as_mut()
            .and_then(|screen| screen.dialog.take());
        let Some(dialog) = open else {
            return false;
        };
        if let Some(back) = dialog.back {
            back.focus(window, cx);
        }
        cx.notify();
        true
    }

    /// Says what is wrong, with the keyboard on it.
    fn refuse_planned(
        &mut self,
        wrong: (Part, &'static str),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = self.planned_dialog() else {
            return;
        };
        dialog.wrong = Some(wrong);
        let field = match wrong.0 {
            Part::Name => dialog.name.clone(),
            Part::About => dialog.about.clone(),
            Part::Date => {
                let day = dialog.day.clone();
                day.update(cx, |day, cx| day.mark_wrong(true, cx));
                dialog.target.clone()
            }
        };
        field.update(cx, |field, cx| field.focus(window, cx));
        cx.notify();
    }

    /// What was wrong is said until it is put right.
    fn put_right(&mut self, cx: &mut Context<Self>) {
        if let Some(dialog) = self.planned_dialog() {
            let still = checked(&dialog.texts(cx).each_ref().map(AsRef::as_ref)).err();
            dialog.wrong = dialog.wrong.filter(|wrong| still == Some(*wrong));
        }
        cx.notify();
    }

    fn save_planned(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.selected else {
            return;
        };
        let Some(dialog) = self.planned_dialog() else {
            return;
        };
        let (editing, kind, was) = (dialog.editing, dialog.kind, dialog.was.clone());
        let texts = dialog.texts(cx);
        let (name, about, target) = match checked(&texts.each_ref().map(AsRef::as_ref)) {
            Ok(checked) => checked,
            Err(wrong) => return self.refuse_planned(wrong, window, cx),
        };
        let (id, op) = if let Some(id) = editing {
            if self.planned_row(id).is_none() {
                let gone = match kind {
                    MilestoneKind::Goal => "Somebody removed this milestone.",
                    MilestoneKind::Release => "Somebody removed this release.",
                };
                return self.refuse_planned((Part::Name, gone), window, cx);
            }
            let patch = MilestonePatch {
                name: (name != was.0).then_some(name),
                description: (about != was.1).then_some(about),
                target: (target != was.2).then_some(Set::from_option(target)),
                ..MilestonePatch::default()
            };
            if patch == MilestonePatch::default() {
                self.close_planned_dialog(window, cx);
                return;
            }
            (id, Op::UpdateMilestone { id, patch })
        } else {
            let last = {
                let model = self.engine.model();
                let last = model.planned(project, kind).last().copied();
                last.map(|row| row.sort_key.clone())
            };
            let Ok(sort_key) = SortKey::between(last.as_ref(), None) else {
                return;
            };
            let id = MilestoneId::from_uuid(Uuid::now_v7());
            let op = Op::CreateMilestone {
                id,
                project,
                name,
                target,
                sort_key,
                description: about,
                kind,
            };
            (id, op)
        };
        if !self.send(vec![op], cx) {
            return;
        }
        self.close_planned_dialog(window, cx);
        // Open, so that adding tasks to it is the next thing one sees. Others without tasks fold.
        let plan = self.milestone_plan(kind);
        if let Some(screen) = &mut self.milestones {
            if let Some(plan) = plan.filter(|_| editing.is_none()) {
                let full = |id| plan.all.iter().any(|one| one.row.id == id && one.total > 0);
                screen.open.retain(|open| full(*open));
            }
            screen.open.insert(id);
        }
    }
}

/// The name, the line and the date as typed, or which is wrong.
fn checked(
    [name, about, date]: &[&str; 3],
) -> Result<(String, String, Option<Day>), (Part, &'static str)> {
    let name = milestone_name(name).map_err(|error| {
        let why = if error == DomainError::NameTooLong {
            "Keep the name to 80 characters."
        } else {
            "Give it a name."
        };
        (Part::Name, why)
    })?;
    let about = milestone_about(about)
        .map_err(|_| (Part::About, "Keep the description to 280 characters."))?;
    let date = match date.trim() {
        "" => None,
        date => Some(
            parse_day(date, today())
                .map_err(|_| (Part::Date, "Pick a day, or type one such as Dec 31."))?,
        ),
    };
    Ok((name.to_owned(), about, date))
}

/// The open dialog over the whole window.
pub(in crate::views) fn layer(
    this: &Workspace,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let dialog = this.milestones.as_ref()?.dialog.as_ref()?;
    let p = theme::palette(cx);
    let page = tokens::page(p.mode);
    let words = words(dialog.kind);
    let (title, verb) = if dialog.editing.is_none() {
        (words.new.to_owned(), "Create")
    } else {
        (format!("Edit {}", words.one), "Save")
    };
    let wrong = |part: Part| {
        let wrong = dialog.wrong.filter(|(of, _)| *of == part);
        wrong.map(|(_, why)| ui::field_error("planned-wrong", why, &p))
    };
    let field = |state, label, part| {
        let wrong = dialog.wrong.is_some_and(|(of, _)| of == part);
        field(state, label, wrong, &page, window, cx)
    };
    let name = field(&dialog.name, "Name", Part::Name);
    let about = field(&dialog.about, "Description, optional", Part::About);
    let fields = div()
        .id("planned-dialog-body")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .p(px(20.))
        .flex()
        .flex_col()
        .gap(px(16.))
        .child(
            div()
                .id("planned-dialog-title")
                .role(Role::Heading)
                .aria_label(title.clone())
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .text_size(px(17.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title.clone()),
                )
                .when(dialog.editing.is_none(), |head| {
                    head.child(
                        div()
                            .text_size(px(12.5))
                            .text_color(page.mu)
                            .child(words.line),
                    )
                }),
        )
        .child(labelled("Name", name).children(wrong(Part::Name)))
        .child(labelled("Description, optional", about).children(wrong(Part::About)))
        .child(labelled("Target date, optional", dialog.day.clone()).children(wrong(Part::Date)));
    let close = |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
        this.close_planned_dialog(window, cx);
    };
    let foot = div()
        .flex()
        .justify_end()
        .gap(px(8.))
        .py(px(12.))
        .px(px(20.))
        .border_t_1()
        .border_color(page.b1)
        .child(kit::button("planned-cancel", "Cancel", &page, close, cx).child("Cancel"))
        .child(
            kit::primary("planned-save", verb, &page, Workspace::save_planned, cx)
                .track_focus(&dialog.ends.last)
                .child(verb),
        );
    let shown = kit::Dialog {
        id: "planned-dialog",
        label: title.into(),
        width: 440.,
        top: 0.12,
        stays: true,
    };
    let body = div().min_h_0().flex().flex_col().child(fields).child(foot);
    Some(shown.show(&dialog.ends, body, &page, window, cx))
}

/// A field under its name.
pub(in crate::views) fn labelled(name: &'static str, field: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(
            div()
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .child(name),
        )
        .child(field)
}

pub(in crate::views) fn field(
    state: &Entity<InputState>,
    label: &'static str,
    wrong: bool,
    page: &PageColors,
    window: &Window,
    cx: &App,
) -> Div {
    let edge = if wrong {
        page.bad_fg
    } else if state.focus_handle(cx).is_focused(window) {
        page.acc
    } else {
        page.b2
    };
    kit::field_box(page).h(px(38.)).border_color(edge).child(
        Input::new(state)
            .aria_label(label)
            .appearance(false)
            .p_0()
            .text_size(px(14.)),
    )
}
