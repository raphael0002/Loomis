//! The open issue's thread under its description: what happened and what people said, oldest
//! first, then a composer. Comments are list items: R replies, Shift+R reacts, E edits and
//! Shift+Delete deletes the focused one; M writes a new one from anywhere.
use std::{
    collections::HashMap,
    time::{SystemTime, UNIX_EPOCH},
};

use crate::scale::px;
use domain::{
    Action, CommentId, IssueId, IssueType, Priority, REACTIONS, Reaction, Target, can,
    can_delete_comment, can_edit_comment, comment_body,
};
use gpui_kit::{
    AnyElement, Div, ElementId, Entity, FocusHandle, Focusable, FontWeight, ImageSource, Resource,
    Role, SharedString, Stateful, Subscription, Window,
    component::{
        input::{InputEvent, Textarea, TextareaState},
        text::TextView,
    },
    div,
    prelude::*,
};
use protocol::{ActivityField, ActivityRow, CommentRow, IssueRow, Op};
use uuid::Uuid;

use super::{
    CommentOnIssue, DeleteComment, EditComment, ReactToComment, ReplyToComment, Workspace,
    panel::{Aim, priority_label, type_label},
    picker::{Choice, Picker, Value},
    planning,
    sidebar::control,
};
use crate::{motion, shell, theme, ui};

/// Key context of a focused comment.
pub(super) const CONTEXT: &str = "Comment";
const NOT_IN_PROJECT: &str = "Only people in this project can comment.";

pub(super) struct Thread {
    composer: Entity<TextareaState>,
    mode: Mode,
    /// Each comment's list item, kept so focus survives redraws.
    items: HashMap<CommentId, FocusHandle>,
    _events: Subscription,
}

/// What Ctrl+Enter in the composer does.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    New,
    /// Answers this top-level comment.
    Reply(CommentId),
    Edit(CommentId),
}

impl Thread {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let composer = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 10)
                .placeholder("Leave a comment… @name mentions someone")
        });
        let events = cx.subscribe_in(&composer, window, |this, _, event, window, cx| {
            if let InputEvent::PressEnter {
                secondary: true, ..
            } = event
            {
                this.send_comment(window, cx);
            }
        });
        Self {
            composer,
            mode: Mode::New,
            items: HashMap::new(),
            _events: events,
        }
    }
}

/// M, wherever focus is outside a text field.
pub(super) fn actions(root: Stateful<Div>, cx: &mut Context<Workspace>) -> Stateful<Div> {
    root.on_action(cx.listener(|this, _: &CommentOnIssue, window, cx| {
        this.comment_on_issue(window, cx);
    }))
}

impl Workspace {
    /// M: opens the target issue and puts the cursor in its composer.
    fn comment_on_issue(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(issue) = self.target() else {
            return self.show_toast("Pick an issue first: J and K move through the list.", cx);
        };
        self.open_panel(issue, window, cx);
        if self.may_comment(issue) {
            self.focus_composer(window, cx);
        } else {
            self.show_toast(NOT_IN_PROJECT, cx);
        }
    }

    fn may_comment(&self, issue: IssueId) -> bool {
        let model = self.engine.model();
        model
            .issue(issue)
            .is_some_and(|issue| may_comment(&model, issue))
    }

    fn focus_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(panel) = &self.panel {
            panel
                .thread
                .composer
                .update(cx, |composer, cx| composer.focus(window, cx));
        }
        cx.notify();
    }

    /// Ctrl+Enter: sends what the composer holds; it empties and stays focused for the next one.
    fn send_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = &self.panel else {
            return;
        };
        let (issue, mode) = (panel.issue, panel.thread.mode);
        let raw = panel.thread.composer.read(cx).value();
        let body = match comment_body(&raw) {
            Ok(body) => body.to_owned(),
            Err(domain::DomainError::EmptyComment) => return,
            Err(_) => return self.show_toast("A comment can be at most 10,000 characters.", cx),
        };
        if !self.can_write(cx) {
            return;
        }
        let op = match mode {
            Mode::New => Op::CreateComment {
                id: CommentId::from_uuid(Uuid::now_v7()),
                issue,
                parent: None,
                body_md: body,
            },
            Mode::Reply(parent) => Op::CreateComment {
                id: CommentId::from_uuid(Uuid::now_v7()),
                issue,
                parent: Some(parent),
                body_md: body,
            },
            Mode::Edit(id) => {
                let live = self
                    .engine
                    .model()
                    .comment(id)
                    .is_some_and(|comment| !comment.archived);
                if !live {
                    // Keep the text: Ctrl+Enter now posts it as a new comment.
                    if let Some(panel) = &mut self.panel {
                        panel.thread.mode = Mode::New;
                    }
                    cx.notify();
                    return self.show_toast(
                        "That comment was deleted. Ctrl+Enter posts your text as a new comment.",
                        cx,
                    );
                }
                Op::EditComment { id, body_md: body }
            }
        };
        if self.mutate(op, cx) {
            self.reset_composer(window, cx);
        }
    }

    fn reset_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(panel) = &mut self.panel {
            panel.thread.mode = Mode::New;
            panel
                .thread
                .composer
                .update(cx, |composer, cx| composer.set_value("", window, cx));
        }
        cx.notify();
    }

    /// Esc: stops a reply or an edit (focus goes back to its comment), else leaves the composer.
    pub(super) fn leave_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(panel) = &self.panel else {
            return false;
        };
        let thread = &panel.thread;
        if let Mode::Reply(id) | Mode::Edit(id) = thread.mode {
            let back = thread.items.get(&id).cloned();
            self.reset_composer(window, cx);
            if let Some(back) = back {
                back.focus(window, cx);
            }
            return true;
        }
        if !thread
            .composer
            .read(cx)
            .focus_handle(cx)
            .contains_focused(window, cx)
        {
            return false;
        }
        let issue = panel.issue;
        self.focus_issue(issue, window, cx);
        true
    }

    /// R: answers the comment's thread; replies nest one level, so a reply's reply joins it.
    fn reply_to(&mut self, id: CommentId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(issue) = self.panel.as_ref().map(|panel| panel.issue) else {
            return;
        };
        if !self.may_comment(issue) {
            return self.show_toast(NOT_IN_PROJECT, cx);
        }
        let Some(parent) = self
            .engine
            .model()
            .comment(id)
            .filter(|comment| !comment.archived)
            .map(|comment| comment.parent.unwrap_or(comment.id))
        else {
            return;
        };
        self.reset_composer(window, cx);
        if let Some(panel) = &mut self.panel {
            panel.thread.mode = Mode::Reply(parent);
        }
        self.focus_composer(window, cx);
    }

    /// E: puts the comment's text in the composer; only its author may.
    fn edit_comment(&mut self, id: CommentId, window: &mut Window, cx: &mut Context<Self>) {
        let (allowed, body) = {
            let model = self.engine.model();
            let Some(comment) = model.comment(id).filter(|comment| !comment.archived) else {
                return;
            };
            let allowed = model
                .actor(Some(comment.project))
                .is_some_and(|actor| can_edit_comment(&actor, comment.author));
            (allowed, comment.body_md.clone())
        };
        if !allowed {
            return self.show_toast("You can edit only your own comments.", cx);
        }
        if let Some(panel) = &mut self.panel {
            panel.thread.mode = Mode::Edit(id);
            panel
                .thread
                .composer
                .update(cx, |composer, cx| composer.set_value(body, window, cx));
        }
        self.focus_composer(window, cx);
    }

    /// Shift+Delete: deletes the comment, with Undo; its author or an admin may.
    fn delete_comment(&mut self, id: CommentId, cx: &mut Context<Self>) {
        let allowed = {
            let model = self.engine.model();
            let Some(comment) = model.comment(id).filter(|comment| !comment.archived) else {
                return;
            };
            model
                .actor(Some(comment.project))
                .is_some_and(|actor| can_delete_comment(&actor, comment.author))
        };
        if !allowed {
            return self.show_toast("You can delete only your own comments.", cx);
        }
        let op = Op::ArchiveComment { id, archived: true };
        if let Some(step) = self.edit(vec![op], cx) {
            self.show_undo("Comment deleted.", step, cx);
        }
    }

    /// Shift+R: a picker of reactions; picking one adds it, or removes it if it is yours.
    fn pick_reaction(&mut self, id: CommentId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(issue) = self.panel.as_ref().map(|panel| panel.issue) else {
            return;
        };
        if !self.may_comment(issue) {
            return self.show_toast(NOT_IN_PROJECT, cx);
        }
        let mine: Vec<Reaction> = self
            .engine
            .model()
            .reactions(id)
            .into_iter()
            .filter_map(|(reaction, _, mine)| mine.then_some(reaction))
            .collect();
        let choices = REACTIONS
            .iter()
            .map(|&reaction| Choice {
                label: format!("{} {}", reaction.emoji(), reaction.label()).into(),
                value: Value::Reaction(reaction),
                icon: None,
                detail: mine.contains(&reaction).then_some("yours"),
            })
            .collect();
        self.show_picker(Aim::Comment(id), window, cx, |window, cx| {
            Picker::new(
                "React",
                choices,
                Value::Reaction(Reaction::ThumbsUp),
                window,
                cx,
            )
        });
    }

    /// Adds `value`'s reaction to the comment, or takes it back if it is already this user's.
    pub(super) fn toggle_reaction(&mut self, id: CommentId, value: Value, cx: &mut Context<Self>) {
        let Value::Reaction(reaction) = value else {
            return;
        };
        let mine = self
            .engine
            .model()
            .reactions(id)
            .iter()
            .any(|&(kind, _, mine)| kind == reaction && mine);
        let op = Op::React {
            comment: id,
            reaction,
            on: !mine,
        };
        self.edit(vec![op], cx);
    }
}

fn may_comment(model: &client::Model, issue: &IssueRow) -> bool {
    let (Some(project), Some(actor)) = (
        model.project(issue.project),
        model.actor(Some(issue.project)),
    ) else {
        return false;
    };
    let target = Target {
        visibility: project.visibility,
        assignee: issue.assignee,
    };
    can(&actor, Action::Comment, &target)
}

/// The thread as one frame shows it.
pub(super) struct View {
    lines: Vec<Line>,
    load: Load,
    any_comment: bool,
    may_comment: bool,
    /// The composer's label, and what it is doing if not writing a new comment.
    composing: (SharedString, Option<String>),
}

/// How much of the issue's history has arrived.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Load {
    Loading,
    /// Older history did not fit in one reply.
    Partial,
    Complete,
}

enum Line {
    Activity(String),
    Comment(Shown),
}

/// What this user may do to a comment; the author may also delete, an admin only delete.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Rights {
    Nothing,
    Delete,
    EditAndDelete,
}

struct Shown {
    id: CommentId,
    reply: bool,
    label: String,
    author: String,
    when: String,
    /// `None` once deleted.
    body: Option<String>,
    edited: bool,
    reactions: Vec<(Reaction, usize, bool)>,
    rights: Rights,
}

fn member_name(model: &client::Model, user: domain::UserId) -> String {
    model
        .member(user)
        .map_or_else(|| "Former member".to_owned(), |m| m.name.clone())
}

fn shown(
    model: &client::Model,
    comment: &CommentRow,
    reactions: Vec<(Reaction, usize, bool)>,
) -> Shown {
    let actor = model.actor(Some(comment.project));
    let author = member_name(model, comment.author);
    let when = ago(comment.created_ms);
    let reply = comment.parent.is_some();
    let label = if comment.archived {
        "Comment deleted".to_owned()
    } else {
        let said = if reply { " replied" } else { "" };
        let edited = if comment.edited { " (edited)" } else { "" };
        format!("{author}{said}, {when}: {}{edited}", comment.body_md)
    };
    Shown {
        id: comment.id,
        reply,
        label,
        author,
        when,
        body: (!comment.archived).then(|| comment.body_md.clone()),
        edited: comment.edited,
        reactions,
        rights: match actor {
            Some(a) if can_edit_comment(&a, comment.author) => Rights::EditAndDelete,
            Some(a) if can_delete_comment(&a, comment.author) => Rights::Delete,
            _ => Rights::Nothing,
        },
    }
}

/// Reads what the thread shows from `model`: activity and top-level comments by time, each
/// comment followed by its replies. A reply whose comment is older than the loaded history stands
/// on its own.
pub(super) fn view(model: &client::Model, issue: &IssueRow, thread: &Thread) -> View {
    let comments = model.comments(issue.id);
    let mut reactions = model.reactions_on(issue.id);
    let mut shown = |comment: &CommentRow| {
        let reactions = reactions.remove(&comment.id).unwrap_or_default();
        shown(model, comment, reactions)
    };
    let mut replies: HashMap<CommentId, Vec<&CommentRow>> = HashMap::new();
    let mut tops = Vec::new();
    for &comment in &comments {
        match comment
            .parent
            .filter(|parent| model.comment(*parent).is_some())
        {
            Some(parent) => replies.entry(parent).or_default().push(comment),
            None => tops.push(comment),
        }
    }
    let history = model.history(issue.id);
    let mut timed: Vec<(i64, Line)> = history
        .map_or(&[][..], |history| history.activity.as_slice())
        .iter()
        .filter_map(|row| Some((row.at_ms, Line::Activity(activity_text(model, row)?))))
        .collect();
    timed.extend(
        tops.into_iter()
            .map(|comment| (comment.created_ms, Line::Comment(shown(comment)))),
    );
    timed.sort_by_key(|(at, _)| *at);
    let mut lines = Vec::with_capacity(timed.len());
    for (_, line) in timed {
        let parent = match &line {
            Line::Comment(top) => Some(top.id),
            Line::Activity(_) => None,
        };
        lines.push(line);
        if let Some(answers) = parent.and_then(|parent| replies.remove(&parent)) {
            lines.extend(answers.into_iter().map(|reply| Line::Comment(shown(reply))));
        }
    }
    let composing = match thread.mode {
        Mode::New => ("Comment".into(), None),
        Mode::Reply(parent) => {
            let to = model
                .comment(parent)
                .map_or_else(String::new, |c| member_name(model, c.author));
            (
                format!("Reply to {to}").into(),
                Some(format!("Replying to {to} · Esc to cancel")),
            )
        }
        Mode::Edit(_) => (
            "Edit comment".into(),
            Some("Editing your comment · Esc to cancel".to_owned()),
        ),
    };
    View {
        lines,
        load: match history {
            None => Load::Loading,
            Some(history) if !history.complete => Load::Partial,
            Some(_) => Load::Complete,
        },
        any_comment: !comments.is_empty(),
        may_comment: may_comment(model, issue),
        composing,
    }
}

/// Milliseconds since 1970, the clock the server stamps rows with.
pub(super) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        })
}

/// "3m ago"; a comment still being sent has no server time yet.
pub(super) fn ago(ms: i64) -> String {
    if ms == i64::MAX {
        return "sending".to_owned();
    }
    let now = now_ms();
    // A clock behind the server's would make it negative.
    let minutes = now.saturating_sub(ms).max(0) / 60_000;
    match minutes {
        0 => "just now".to_owned(),
        1..60 => format!("{minutes}m ago"),
        60..1_440 => format!("{}h ago", minutes / 60),
        _ => format!("{}d ago", minutes / 1_440),
    }
}

/// "Ada moved it from Todo to In progress, 2m ago"; `None` for fields from a newer server.
fn activity_text(model: &client::Model, row: &ActivityRow) -> Option<String> {
    let actor = row.actor.map_or_else(
        || "An integration".to_owned(),
        |user| member_name(model, user),
    );
    let (old, new) = (row.old.as_deref(), row.new.as_deref());
    let state = |id: Option<&str>| {
        model
            .states()
            .find(|state| Some(state.id.to_string().as_str()) == id)
            .map_or_else(|| "a removed status".to_owned(), |s| s.name.clone())
    };
    let priority = |value: Option<&str>| {
        value
            .and_then(|n| n.parse::<u8>().ok())
            .and_then(|n| Priority::try_from(n).ok())
            .map_or("No priority", priority_label)
    };
    let kind = |value: Option<&str>| {
        type_label(match value {
            Some("bug") => IssueType::Bug,
            Some("feature") => IssueType::Feature,
            Some("improvement") => IssueType::Improvement,
            _ => IssueType::Task,
        })
    };
    let person = |value: Option<&str>| {
        value
            .and_then(|id| id.parse().ok())
            .and_then(|user| model.member(user))
            .map_or_else(|| "a former member".to_owned(), |m| m.name.clone())
    };
    let did = match row.field {
        ActivityField::Created => "created the issue".to_owned(),
        ActivityField::Title => format!("renamed it to “{}”", new.unwrap_or_default()),
        ActivityField::Description => "edited the description".to_owned(),
        ActivityField::State => format!("moved it from {} to {}", state(old), state(new)),
        ActivityField::Priority => format!(
            "changed priority from {} to {}",
            priority(old),
            priority(new)
        ),
        ActivityField::Type => format!("changed the type from {} to {}", kind(old), kind(new)),
        ActivityField::Assignee if new.is_some() => format!("assigned {}", person(new)),
        ActivityField::Assignee => format!("unassigned {}", person(old)),
        ActivityField::Archived if new == Some("true") => "archived the issue".to_owned(),
        ActivityField::Archived => "restored the issue".to_owned(),
        ActivityField::Labels => {
            let names: Vec<_> = new
                .unwrap_or_default()
                .split(',')
                .filter_map(|id| id.parse().ok())
                .filter_map(|id| model.label(id))
                .map(|label| label.name.as_str())
                .collect();
            if names.is_empty() {
                "removed the labels".to_owned()
            } else {
                format!("set the labels to {}", names.join(", "))
            }
        }
        ActivityField::Parent => match new
            .and_then(|id| id.parse().ok())
            .and_then(|id| model.issue(id))
        {
            Some(parent) => format!(
                "made it a sub-issue of {}",
                planning::issue_key(model, parent)
            ),
            None => "removed the parent issue".to_owned(),
        },
        ActivityField::Milestone => match new
            .and_then(|id| id.parse().ok())
            .and_then(|id| model.milestone(id))
        {
            Some(milestone) => format!("moved it to the {} milestone", milestone.name),
            None => "removed the milestone".to_owned(),
        },
        ActivityField::Cycle => match new
            .and_then(|id| id.parse().ok())
            .and_then(|id| model.cycle(id))
        {
            Some(cycle) if cycle.number > 0 => format!("moved it to Cycle {}", cycle.number),
            Some(_) => "moved it to a new cycle".to_owned(),
            None => "took it out of the cycle".to_owned(),
        },
        ActivityField::Due => match new.and_then(|day| day.parse().ok()) {
            Some(day) => format!(
                "set the due date to {}",
                planning::date_text(day, planning::today())
            ),
            None => "removed the due date".to_owned(),
        },
        ActivityField::Estimate => match new.and_then(|points| points.parse().ok()) {
            Some(points) => format!("estimated it at {}", planning::points_text(points)),
            None => "removed the estimate".to_owned(),
        },
        ActivityField::Unknown => return None,
    };
    Some(format!("{actor} {did}, {}", ago(row.at_ms)))
}

fn note(id: &'static str, text: impl Into<SharedString>, p: &theme::Palette) -> Stateful<Div> {
    let text = text.into();
    div()
        .id(id)
        .role(Role::Label)
        .aria_label(text.clone())
        .text_size(px(12.))
        .text_color(p.text_faint)
        .child(text)
}

pub(super) fn render(
    thread: &mut Thread,
    view: View,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let mut list = div()
        .id("thread")
        .role(Role::List)
        .aria_label("Activity")
        .flex()
        .flex_col()
        .gap_2();
    match view.load {
        Load::Loading => list = list.child(note("thread-loading", "Loading activity…", p)),
        Load::Partial => {
            list = list.child(note("thread-partial", "Older activity is not shown.", p));
        }
        Load::Complete => {}
    }
    for (index, line) in view.lines.into_iter().enumerate() {
        list = list.child(match line {
            Line::Activity(text) => div()
                .id(("activity", index))
                .role(Role::ListItem)
                .aria_label(text.clone())
                .text_size(px(12.))
                .text_color(p.text_muted)
                .child(text)
                .into_any_element(),
            Line::Comment(shown) => {
                let focus = thread
                    .items
                    .entry(shown.id)
                    .or_insert_with(|| cx.focus_handle().tab_stop(true))
                    .clone();
                comment(shown, &focus, p, cx)
            }
        });
    }
    if view.load != Load::Loading && !view.any_comment {
        list = list.child(note("thread-empty", "No comments yet.", p));
    }
    let composer = if view.may_comment {
        let (label, hint) = view.composing;
        div()
            .flex()
            .flex_col()
            .gap_1()
            .when_some(hint, |composer, hint| {
                composer.child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.text_muted)
                        .child(hint),
                )
            })
            .child(Textarea::new(&thread.composer).aria_label(label))
            .child(
                ui::form_actions("Ctrl+Enter sends", p)
                    .when(thread.mode != Mode::New, |actions| {
                        actions.child(ui::form_button("comment-cancel", "Cancel", false).on_click(
                            cx.listener(|this, _, window, cx| {
                                this.leave_composer(window, cx);
                            }),
                        ))
                    })
                    .child(
                        ui::form_button(
                            "comment-send",
                            match thread.mode {
                                Mode::New => "Comment",
                                Mode::Reply(_) => "Reply",
                                Mode::Edit(_) => "Save",
                            },
                            true,
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.send_comment(window, cx);
                        })),
                    ),
            )
            .into_any_element()
    } else {
        note("thread-closed", NOT_IN_PROJECT, p).into_any_element()
    };
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(div().text_color(p.text_muted).child("Activity"))
        .child(list)
        .child(composer)
        .into_any_element()
}

fn comment(
    shown: Shown,
    focus: &FocusHandle,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let id = shown.id;
    let live = shown.body.is_some();
    let body = match shown.body {
        Some(text) => TextView::markdown(SharedString::from(format!("comment-text-{id}")), text)
            // As in descriptions: never fetch what a comment points at.
            .image_source(|_| ImageSource::Resource(Resource::Embedded(SharedString::default())))
            .selectable(true)
            .on_link_click(|url, _, _, cx| {
                if shell::browsable(url) {
                    cx.open_url(url);
                }
            })
            .into_any_element(),
        None => div()
            .italic()
            .text_color(p.text_faint)
            .child("Comment deleted")
            .into_any_element(),
    };
    let faint = |text: String| {
        div()
            .text_size(px(12.))
            .text_color(p.text_faint)
            .child(text)
    };
    let header = div()
        .flex()
        .gap_2()
        .items_baseline()
        .child(div().font_weight(FontWeight::SEMIBOLD).child(shown.author))
        .child(faint(shown.when))
        .when(shown.edited && live, |header| {
            header.child(faint("(edited)".to_owned()))
        });
    let chips = chips(id, &shown.reactions, p, cx);
    let actions = comment_actions(id, live, shown.rights, p, cx);
    let item = control(id.as_uuid(), Role::ListItem, shown.label, focus, p)
        .key_context(CONTEXT)
        .on_action(cx.listener(move |this, _: &ReplyToComment, window, cx| {
            this.reply_to(id, window, cx);
        }))
        .on_action(cx.listener(move |this, _: &ReactToComment, window, cx| {
            this.pick_reaction(id, window, cx);
        }))
        .on_action(cx.listener(move |this, _: &EditComment, window, cx| {
            this.edit_comment(id, window, cx);
        }))
        .on_action(cx.listener(move |this, _: &DeleteComment, _, cx| {
            this.delete_comment(id, cx);
        }))
        .p_2()
        .flex()
        .flex_col()
        .gap_1()
        .child(header)
        .child(body)
        .when(!chips.is_empty(), |item| {
            item.child(div().flex().flex_wrap().gap_1().children(chips))
        })
        .child(actions);
    if shown.reply {
        div()
            .ml(px(12.))
            .pl_2()
            .border_l_2()
            .border_color(p.border)
            .child(item)
            .into_any_element()
    } else {
        item.into_any_element()
    }
}

/// One button per reaction on the comment: "🎉 2", which adds yours or takes it back.
fn chips(
    id: CommentId,
    reactions: &[(Reaction, usize, bool)],
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Vec<Stateful<Div>> {
    reactions
        .iter()
        .enumerate()
        .map(|(index, &(reaction, count, mine))| {
            let yours = if mine { ", yours" } else { "" };
            div()
                .id(SharedString::from(format!("reaction-{index}")))
                .role(Role::Button)
                .aria_label(format!("{}, {count}{yours}", reaction.label()))
                .cursor_pointer()
                .px_2()
                .rounded_full()
                .border_1()
                .border_color(if mine { p.accent_text } else { p.border })
                .text_size(px(12.))
                .child(format!("{} {count}", reaction.emoji()))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.toggle_reaction(id, Value::Reaction(reaction), cx);
                }))
        })
        .collect()
}

/// Reply, React, Edit and Delete for the pointer; the focused comment's keys do the same.
fn comment_actions(
    id: CommentId,
    live: bool,
    rights: Rights,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let p = *p;
    let fill = |name: &'static str| (ElementId::from(name), id.as_uuid().to_string());
    let button = |name: &'static str, text: &'static str| {
        div()
            .id(name)
            .role(Role::Button)
            .aria_label(text)
            .cursor_pointer()
            .text_size(px(12.))
            .child(motion::hover(
                fill(name),
                div().text_color(p.text_faint).child(text),
                move |el, t| el.text_color(motion::lerp_color(p.text_faint, p.text, t)),
            ))
    };
    div()
        .flex()
        .gap_3()
        .when(live, |actions| {
            actions.child(
                button("reply", "Reply").on_click(
                    cx.listener(move |this, _, window, cx| this.reply_to(id, window, cx)),
                ),
            )
        })
        .when(live, |actions| {
            actions.child(button("react", "React").on_click(
                cx.listener(move |this, _, window, cx| this.pick_reaction(id, window, cx)),
            ))
        })
        .when(live && rights == Rights::EditAndDelete, |actions| {
            actions.child(button("edit", "Edit").on_click(
                cx.listener(move |this, _, window, cx| this.edit_comment(id, window, cx)),
            ))
        })
        .when(live && rights != Rights::Nothing, |actions| {
            actions.child(
                button("delete", "Delete")
                    .on_click(cx.listener(move |this, _, _, cx| this.delete_comment(id, cx))),
            )
        })
}
