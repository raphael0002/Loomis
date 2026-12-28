//! Triage (per project): issues that are in but not accepted yet. Enter accepts one into the
//! project's Todo, Shift+Delete declines it (archived, with Undo), J/K move between rows. Below,
//! the repeating issues: R repeats a template, Shift+Delete stops a repeat.
use crate::scale::px;
use domain::{IssueId, ProjectId, RecurringId, SortKey, TemplateId};
use gpui_kit::{
    AnyElement, FocusHandle, FontWeight, Role, ScrollHandle, SharedString, Window, div, prelude::*,
};
use protocol::{Op, TriageAction};
use uuid::Uuid;

use super::{
    OpenRepeat, OpenTriage, SaveAsTemplate, SendToTriage, TriageAccept, TriageDecline, Workspace,
    confirm::{self, Question},
    panel::Aim,
    picker::{Picker, Typed, Value},
    planning::{date_text, today},
    sidebar::control,
};
use crate::{icons::Icon, theme, ui};

pub(super) struct Triage {
    /// The screen itself, focused while no row can be, so its keys still work.
    pub(super) focus: FocusHandle,
    pub(super) scroll: ScrollHandle,
    /// One per row, in order: waiting issues first, then repeats.
    rows: Vec<FocusHandle>,
}

/// One row of the page.
struct Row {
    what: RowWhat,
    label: String,
}

#[derive(Clone, Copy)]
enum RowWhat {
    Issue(IssueId),
    Repeat(RecurringId),
}

/// Everything the page reads from the model, taken in one go.
struct Screen {
    key: String,
    rows: Vec<Row>,
    waiting: usize,
    repeats: usize,
}

pub(super) fn actions(
    root: gpui_kit::Stateful<gpui_kit::Div>,
    cx: &mut Context<Workspace>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    root.on_action(cx.listener(|this, _: &OpenTriage, window, cx| this.open_triage(window, cx)))
        .on_action(cx.listener(|this, _: &TriageAccept, window, cx| {
            this.decide_triage(true, window, cx);
        }))
        .on_action(cx.listener(|this, _: &TriageDecline, window, cx| {
            this.decide_triage(false, window, cx);
        }))
        .on_action(cx.listener(|this, _: &OpenRepeat, window, cx| this.open_repeat(window, cx)))
        .on_action(cx.listener(|this, _: &SendToTriage, _, cx| this.send_triage(cx)))
        .on_action(cx.listener(|this, _: &SaveAsTemplate, _, cx| this.save_template(cx)))
}

impl Workspace {
    pub(super) fn open_triage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_none() {
            return self.show_toast(self.no_project_yet(), cx);
        }
        self.close_people(window, cx);
        self.close_work(window, cx);
        self.close_inbox(window, cx);
        self.close_budget(window, cx);
        self.close_insights(window, cx);
        self.close_mine(window, cx);
        self.close_timesheet(window, cx);
        self.close_reports(window, cx);
        self.close_github(window, cx);
        self.close_docs(window, cx);
        self.close_sprints(window, cx);
        self.close_milestones(window, cx);
        if self.triage.is_none() {
            self.close_picker(window, cx);
            let screen = Triage {
                focus: cx.focus_handle(),
                scroll: ScrollHandle::new(),
                rows: Vec::new(),
            };
            screen.focus.focus(window, cx);
            self.triage = Some(screen);
        }
        if let Some(screen) = &self.triage {
            screen.focus.focus(window, cx);
        }
        cx.notify();
    }

    /// True if the screen was open; the issues come back.
    pub(super) fn close_triage(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.triage.take().is_none() {
            return false;
        }
        self.focus.focus(window, cx);
        true
    }

    fn triage_shown(&self) -> Option<Screen> {
        let project = self.selected?;
        let model = self.engine.model();
        let key = model.project(project)?.key.clone();
        let mut rows = Vec::new();
        let mut waiting = 0;
        for issue in model.triaged().filter(|issue| issue.project == project) {
            let number = format!("{key}-{}", issue.number);
            rows.push(Row {
                what: RowWhat::Issue(issue.id),
                label: format!("{number} {}", issue.title),
            });
            waiting += 1;
        }
        let mut repeats = 0;
        for repeat in model.recurring(project) {
            let name = model
                .template(repeat.template)
                .map_or("A template", |template| template.name.as_str());
            rows.push(Row {
                what: RowWhat::Repeat(repeat.id),
                label: format!(
                    "{name} · every {} · next {}",
                    days_text(repeat.every_days),
                    date_text(repeat.next_on, today())
                ),
            });
            repeats += 1;
        }
        Some(Screen {
            key,
            rows,
            waiting,
            repeats,
        })
    }

    /// The id of the focused row, by its kind.
    fn focused_triage(&self, window: &Window) -> Option<(RowWhat, FocusHandle)> {
        let screen = self.triage.as_ref()?;
        let shown = self.triage_shown()?;
        screen
            .rows
            .iter()
            .enumerate()
            .find(|(_, focus)| focus.is_focused(window))
            .and_then(|(at, focus)| Some((shown.rows.get(at)?.what, focus.clone())))
    }

    /// J/K through the page's rows.
    pub(super) fn step_triage(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.triage_shown().map_or(0, |shown| shown.rows.len());
        if count == 0 {
            return;
        }
        let at = self
            .triage
            .as_ref()
            .and_then(|screen| {
                screen
                    .rows
                    .iter()
                    .position(|focus| focus.is_focused(window))
            })
            .unwrap_or(0);
        let next = at.saturating_add_signed(step).min(count.saturating_sub(1));
        if let Some(focus) = self
            .triage
            .as_ref()
            .and_then(|screen| screen.rows.get(next))
        {
            focus.focus(window, cx);
        }
    }

    /// Enter on a waiting issue accepts it, on a repeat opens its template; Shift+Delete on
    /// either declines the issue or stops the repeat.
    pub(super) fn decide_triage(
        &mut self,
        accept: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((what, focus)) = self.focused_triage(window) else {
            return;
        };
        match what {
            RowWhat::Issue(id) if accept => {
                let op = Op::TriageIssue {
                    id,
                    action: TriageAction::Accept,
                };
                if self.send(vec![op], cx) {
                    self.show_toast("Accepted into the project.", cx);
                }
            }
            RowWhat::Issue(id) => {
                let op = Op::TriageIssue {
                    id,
                    action: TriageAction::Decline,
                };
                if let Some(step) = self.edit(vec![op], cx) {
                    self.show_undo("Declined an issue.", step, cx);
                }
            }
            RowWhat::Repeat(id) => {
                let question = Question {
                    title: "Stop this repeat?".to_owned(),
                    text: "It makes no new tasks. Those it made stay.".to_owned(),
                    verb: "Stop repeat",
                    icon: Icon::Suspend,
                };
                let op = Op::ArchiveRecurring { id, archived: true };
                let yes = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                    if let Some(step) = this.edit(vec![op], cx) {
                        this.show_undo("Stopped a repeat.", step, cx);
                    }
                };
                focus.focus(window, cx);
                return confirm::ask(question, yes, window, cx);
            }
        }
        focus.focus(window, cx);
    }

    /// Makes an issue from `template` at the end of the project's first Todo state.
    pub(super) fn make_issue_from_template(
        &mut self,
        project: ProjectId,
        template: TemplateId,
        cx: &mut Context<Self>,
    ) {
        let target = {
            let model = self.engine.model();
            let state = model
                .states()
                .filter(|state| {
                    state.project == project && state.category == domain::StatusCategory::Todo
                })
                .min_by(|a, b| a.sort_key.cmp(&b.sort_key))
                .map(|state| state.id);
            state.and_then(|state| {
                let last = model
                    .issues()
                    .filter(|issue| issue.state == state && !issue.archived)
                    .map(|issue| &issue.sort_key)
                    .max();
                let sort_key = SortKey::between(last, None).ok()?;
                Some((state, sort_key))
            })
        };
        let Some((state, sort_key)) = target else {
            return self.show_toast("This project has no Todo state yet.", cx);
        };
        let op = Op::CreateIssueFromTemplate {
            id: IssueId::from_uuid(Uuid::now_v7()),
            template,
            state,
            sort_key,
        };
        if self.send(vec![op], cx) {
            self.show_toast("Made an issue from the template.", cx);
        }
    }

    /// Ctrl+Shift+T: sends the focused issue to Triage.
    fn send_triage(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.target() else {
            return;
        };
        let op = Op::TriageIssue {
            id,
            action: TriageAction::Send,
        };
        if let Some(step) = self.edit(vec![op], cx) {
            self.show_undo("Sent to Triage.", step, cx);
        }
    }

    /// Ctrl+Alt+T: saves the focused issue's shape as a template of its project.
    fn save_template(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.target() else {
            return;
        };
        let made = {
            let model = self.engine.model();
            let Some(issue) = model.issue(id) else {
                return;
            };
            let name: String = issue
                .title
                .chars()
                .take(domain::TEMPLATE_NAME_MAX)
                .collect::<String>()
                .trim()
                .to_owned();
            (!name.is_empty()).then(|| {
                (
                    name,
                    Op::CreateTemplate {
                        id: TemplateId::from_uuid(Uuid::now_v7()),
                        project: issue.project,
                        name: issue
                            .title
                            .chars()
                            .take(domain::TEMPLATE_NAME_MAX)
                            .collect(),
                        title: issue.title.clone(),
                        description_md: issue.description_md.clone(),
                        issue_type: issue.issue_type,
                        priority: issue.priority,
                        labels: issue.labels.clone(),
                        estimate: issue.estimate,
                    },
                )
            })
        };
        let Some((name, op)) = made else {
            return self.show_toast("Give the issue a title first.", cx);
        };
        if let Some(step) = self.edit(vec![op], cx) {
            self.show_undo(format!("Saved “{name}” as a template."), step, cx);
        }
    }

    /// R: repeats a template of the project.
    pub(super) fn open_repeat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.selected else {
            return;
        };
        let choices = {
            let model = self.engine.model();
            model
                .templates(project)
                .into_iter()
                .map(|template| {
                    super::planning::plain(template.name.clone(), Value::Template(template.id))
                })
                .collect()
        };
        self.open_triage(window, cx);
        self.show_picker(Aim::RepeatTemplate(project), window, cx, |window, cx| {
            Picker::new("Repeat which template", choices, None, window, cx)
        });
    }

    /// The interval picker, after a template was chosen.
    pub(super) fn open_repeat_days(
        &mut self,
        project: ProjectId,
        template: TemplateId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = project_short(self, project);
        self.show_picker(Aim::RepeatDays(template), window, cx, |window, cx| {
            Picker::new(
                format!("Every how many days, in {key}"),
                Vec::new(),
                None,
                window,
                cx,
            )
            .typed(Typed {
                offer: std::rc::Rc::new(|query: &str| {
                    let days: u32 = query.trim().parse().ok()?;
                    (1..=domain::RECURRENCE_EVERY_MAX)
                        .contains(&days)
                        .then(|| format!("Repeat every {} starting today", days_text(days)))
                }),
                hint: "Type a number of days, 1 to 365.",
            })
        });
    }

    pub(super) fn typed_repeat_days(
        &mut self,
        template: TemplateId,
        text: &str,
        cx: &mut Context<Self>,
    ) {
        let Ok(days) = text.trim().parse::<u32>() else {
            return self.show_toast("Type a number of days, 1 to 365.", cx);
        };
        let Some(project) = self.selected else {
            return;
        };
        if !(1..=domain::RECURRENCE_EVERY_MAX).contains(&days) {
            return self.show_toast("Type a number of days, 1 to 365.", cx);
        }
        let op = Op::CreateRecurring {
            id: RecurringId::from_uuid(Uuid::now_v7()),
            project,
            template,
            starts_on: today(),
            every_days: days,
        };
        if let Some(step) = self.edit(vec![op], cx) {
            self.show_undo(format!("Repeating every {}.", days_text(days)), step, cx);
        }
    }
}

fn project_short(this: &Workspace, project: ProjectId) -> String {
    this.engine
        .model()
        .project(project)
        .map_or_else(String::new, |row| row.key.clone())
}

fn days_text(days: u32) -> String {
    if days == 1 {
        "day".to_owned()
    } else {
        format!("{days} days")
    }
}

pub(super) fn render(
    this: &mut Workspace,
    _: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    this.triage.as_ref()?;
    let p = theme::palette(cx);
    let shown = this.triage_shown()?;
    let screen = this.triage.as_mut()?;
    while screen.rows.len() < shown.rows.len() {
        screen.rows.push(cx.focus_handle().tab_stop(true));
    }
    screen.rows.truncate(shown.rows.len());
    let screen_focus = screen.focus.clone();
    let scroll = screen.scroll.clone();
    let rows = row_elements(screen, &shown.rows, &p);
    let empty = shown.rows.is_empty();
    let hint = "Nothing waits here. Issues sent to Triage and repeating templates show here.";
    Some(
        div()
            .id("triage")
            .key_context("Triage")
            .track_focus(&screen_focus)
            .role(Role::Region)
            .aria_label("Triage")
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .bg(p.surface)
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap_2()
                    .child(
                        div()
                            .id("triage-title")
                            .role(Role::Heading)
                            .aria_label("Triage")
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Triage"),
                    )
                    .child(div().text_color(p.text_muted).child(shown.key))
                    .child(div().flex_1())
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(p.text_faint)
                            .child(format!(
                                "{} waiting · {} repeating",
                                shown.waiting, shown.repeats
                            )),
                    )
                    .child(ui::action_button(
                        "repeat-template",
                        "Repeat a template",
                        "R",
                        OpenRepeat,
                    )),
            )
            .child(
                div()
                    .id("triage-rows")
                    .role(Role::List)
                    .aria_label("Triage rows")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .children(rows)
                    .when(empty, |list| {
                        list.child(
                            div()
                                .id("triage-empty")
                                .role(Role::Label)
                                .aria_label(hint)
                                .py_2()
                                .text_color(p.text_muted)
                                .child(hint),
                        )
                    }),
            )
            .into_any_element(),
    )
}

/// One focusable row per entry, keeping each row's focus handle.
fn row_elements(screen: &Triage, shown: &[Row], p: &theme::Palette) -> Vec<AnyElement> {
    shown
        .iter()
        .enumerate()
        .map(|(at, row)| {
            let focus = screen.rows[at].clone();
            control(
                SharedString::from(format!("triage-{at}")),
                Role::ListItem,
                row.label.clone(),
                &focus,
                p,
            )
            .h(px(34.))
            .px_2()
            .flex()
            .items_center()
            .child(div().flex_1().truncate().child(row.label.clone()))
            .map(|line| match row.what {
                RowWhat::Issue(_) => line
                    .child(ui::row_action_button(
                        SharedString::from(format!("triage-accept-{at}")),
                        "triage-accept",
                        "Accept",
                        &focus,
                        TriageAccept,
                    ))
                    .child(ui::row_action_button(
                        SharedString::from(format!("triage-decline-{at}")),
                        "triage-decline",
                        "Decline",
                        &focus,
                        TriageDecline,
                    )),
                RowWhat::Repeat(_) => line.child(ui::row_action_button(
                    SharedString::from(format!("triage-stop-{at}")),
                    "triage-stop",
                    "Stop repeating",
                    &focus,
                    TriageDecline,
                )),
            })
            .into_any_element()
        })
        .collect()
}
