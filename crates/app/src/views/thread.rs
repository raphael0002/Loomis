//! The open issue's thread under its description: what happened and what people said, oldest
//! first, then a composer. Comments are list items: R replies, Shift+R reacts, E edits and
//! Shift+Delete deletes the focused one; M writes a new one from anywhere.
use crate::keys;
use crate::ui::Clickable as _;
use std::collections::HashMap;

use crate::scale::px;
use client::{Connection, now_ms};
use domain::{
    Action, CommentId, IssueId, IssueType, Priority, REACTIONS, Reaction, Target, UserId, can,
    can_delete_comment, can_edit_comment, comment_body,
};
use gpui_kit::{
    AnyElement, Bounds, Div, ElementId, Entity, FocusHandle, Focusable, FontWeight, HighlightStyle,
    ImageSource, Pixels, Point, Resource, Role, SharedString, Stateful, StyledText, Subscription,
    Window,
    component::{
        Sizable as _,
        button::ButtonVariants as _,
        input::{InputEvent, Textarea, TextareaState},
        text::TextView,
    },
    div,
    prelude::*,
    relative,
};
use protocol::{ActivityField, ActivityRow, CommentRow, IssueRow, Op};
use uuid::Uuid;

use super::{
    CommentOnIssue, DeleteComment, EditComment, ReactToComment, ReplyToComment, Workspace, chat,
    confirm::{self, Question},
    emoji::{self, Closed, EmojiPicker, Picked, ToneSet},
    mention,
    panel::{Aim, priority_label, type_label},
    picker::{Choice, Picker, Value},
    planning,
    sidebar::control,
    unsaved,
};
use crate::{
    components::segmented::{self, Size},
    icons::Icon,
    motion, shell, spots, theme,
    ui::{self, tokens},
};

/// Key context of a focused comment.
pub(super) const CONTEXT: &str = "Comment";
pub(super) const NOT_IN_PROJECT: &str = "Only people in this project can comment.";

pub(super) struct Thread {
    composer: Entity<TextareaState>,
    mode: Mode,
    /// Whether the composer held only spaces when it last changed.
    blank: bool,
    tab: Tab,
    /// The comments have been drawn; opening the task shows them loading first.
    loaded: bool,
    /// Where the sheet was scrolled when R or E left a comment for the composer.
    left: Option<Point<Pixels>>,
    /// The Comments and Activity tabs.
    tabs: [FocusHandle; 2],
    /// Each comment's list item, kept so focus survives redraws.
    items: HashMap<CommentId, FocusHandle>,
    emoji: Option<Emoji>,
    _events: Subscription,
}

/// The emoji for the comment being written, at the button that opened them.
struct Emoji {
    picker: Entity<EmojiPicker>,
    at: Bounds<Pixels>,
    _events: [Subscription; 3],
}

/// What Ctrl+Enter in the composer does.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    New,
    /// Answers this top-level comment.
    Reply(CommentId),
    Edit(CommentId),
}

/// What is written for a task and not sent. It waits while the task is closed.
#[derive(Clone, Default)]
pub(super) struct Written {
    /// A new comment, which also waits while a reply or an edit takes its place.
    comment: SharedString,
    /// The reply or the edit.
    over: Option<(Mode, SharedString)>,
}

/// Which half of the conversation shows; Comments first (`Main.dc.html:339`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Tab {
    Comments,
    Activity,
}

impl Tab {
    const fn name(self) -> &'static str {
        match self {
            Self::Comments => "Comments",
            Self::Activity => "Activity",
        }
    }
}

impl Thread {
    /// The thread of a task for which `written` waits.
    pub(super) fn new(written: Written, window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let (mode, draft) = written.over.unwrap_or((Mode::New, written.comment));
        let blank = draft.trim().is_empty();
        let composer = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 10)
                .placeholder("Write a comment. Use @ to mention someone.")
                .default_value(draft)
        });
        let events =
            cx.subscribe_in(
                &composer,
                window,
                |this, composer, event, window, cx| match event {
                    InputEvent::PressEnter {
                        secondary: true, ..
                    } => this.send_comment(window, cx),
                    // The card's border follows focus and the Comment button's fade the text.
                    InputEvent::Focus | InputEvent::Blur => cx.notify(),
                    InputEvent::Change => {
                        this.mention_typed(composer.entity_id(), cx);
                        this.comment_typed(composer.read(cx).value(), cx);
                    }
                    InputEvent::PressEnter { .. } => {}
                },
            );
        Self {
            composer,
            mode,
            tab: Tab::Comments,
            loaded: false,
            left: None,
            blank,
            tabs: [
                cx.focus_handle().tab_stop(true),
                cx.focus_handle().tab_stop(true),
            ],
            items: HashMap::new(),
            emoji: None,
            _events: events,
        }
    }

    /// True once, when the comments have loaded over a composer in use, which they push down.
    pub(super) fn pushed(&mut self, view: &View, window: &Window, cx: &gpui_kit::App) -> bool {
        let first = view.load != Load::Loading && !std::mem::replace(&mut self.loaded, true);
        first && self.composer.focus_handle(cx).is_focused(window)
    }

    pub(super) fn composer(&self) -> Entity<TextareaState> {
        self.composer.clone()
    }
}

impl Workspace {
    /// Loads `issue`'s comments and history, and keeps them current.
    pub(super) fn watch_thread(&mut self, issue: IssueId) {
        self.engine.open_thread(Some(issue));
    }

    /// No thread is loaded any more; an open Inbox loads its chosen one again.
    pub(super) fn release_thread(&mut self) {
        self.engine.open_thread(None);
        if let Some(inbox) = &mut self.inbox {
            inbox.forget_thread();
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

    pub(super) fn may_comment(&self, issue: IssueId) -> bool {
        let model = self.engine.model();
        model
            .issue(issue)
            .is_some_and(|issue| may_comment(&model, issue))
    }

    fn focus_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(panel) = &mut self.panel {
            panel.thread.tab = Tab::Comments;
            panel.scroll.scroll_to_bottom();
            panel
                .thread
                .composer
                .update(cx, |composer, cx| composer.focus(window, cx));
        }
        cx.notify();
    }

    fn open_comment_emoji(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let at = spots::pressed(window)
            .or_else(|| spots::held(&window.focused(cx)?))
            .unwrap_or_default();
        let (often, tone) = (self.engine.often_used(), self.engine.tone());
        let picker = cx.new(|cx| EmojiPicker::new(&often, tone, window, cx));
        let events = [
            cx.subscribe_in(&picker, window, |this, _, picked: &Picked, window, cx| {
                this.write_emoji(picked, window, cx);
            }),
            cx.subscribe_in(&picker, window, |this, _, _: &Closed, window, cx| {
                this.close_comment_emoji(window, cx);
            }),
            cx.subscribe(&picker, |this, _, tone: &ToneSet, _| {
                this.engine.set_tone(tone.0);
            }),
        ];
        if let Some(panel) = &mut self.panel {
            panel.thread.emoji = Some(Emoji {
                picker,
                at,
                _events: events,
            });
        }
        cx.notify();
    }

    /// Puts `picked` where the cursor is in the comment.
    fn write_emoji(&mut self, picked: &Picked, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = &self.panel else {
            return;
        };
        let glyph = picked.glyph.clone();
        self.engine.used_emoji(&glyph);
        panel
            .thread
            .composer
            .update(cx, |composer, cx| composer.replace(glyph, window, cx));
        if !picked.more {
            self.close_comment_emoji(window, cx);
        }
    }

    /// True if the comment's emoji picker was open; the comment gets the keyboard back.
    pub(super) fn close_comment_emoji(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let panel = self.panel.as_mut();
        let open = panel.is_some_and(|panel| panel.thread.emoji.take().is_some());
        if open {
            self.focus_composer(window, cx);
        }
        open
    }

    /// Shows the conversation's Comments or Activity.
    fn show_thread_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if let Some(panel) = &mut self.panel {
            panel.thread.tab = tab;
        }
        cx.notify();
    }

    /// Loads the comments before the oldest one shown.
    fn show_older_comments(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = &self.panel else {
            return;
        };
        if self.engine.watch().borrow().connection != Connection::Online {
            return self.show_toast("Older comments load once Loomis is back online.", cx);
        }
        self.engine.load_older(panel.issue);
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
            Err(domain::DomainError::EmptyComment) => return self.focus_composer(window, cx),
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
                let (loading, live) = {
                    let model = self.engine.model();
                    let comment = model.comment(id);
                    (
                        model.history(issue).is_none(),
                        comment.is_some_and(|comment| !comment.archived),
                    )
                };
                if loading && !live {
                    // Kept from before, the edit is open sooner than its comment.
                    return self.show_toast("Comments are still loading. Try again shortly.", cx);
                }
                if !live {
                    // Keep the text: Ctrl+Enter now posts it as a new comment.
                    if let Some(panel) = &mut self.panel {
                        panel.thread.mode = Mode::New;
                    }
                    cx.notify();
                    return self.show_toast(
                        keys::hint("That comment was deleted. Ctrl+Enter posts your text as a new comment."),
                        cx,
                    );
                }
                Op::EditComment { id, body_md: body }
            }
        };
        if self.mutate(op, cx) {
            if mode == Mode::New {
                self.comments.remove(&issue);
            }
            self.reset_composer(window, cx);
            // A new comment joins the list over the composer, which stays in view.
            if mode == Mode::New
                && let Some(panel) = &self.panel
            {
                panel.scroll.scroll_to_bottom();
            }
        }
    }

    /// Keeps what is written, for when its task is opened again.
    fn comment_typed(&mut self, text: SharedString, cx: &mut Context<Self>) {
        let Some(panel) = &mut self.panel else {
            return;
        };
        let blank = text.trim().is_empty();
        if panel.thread.blank != blank {
            panel.thread.blank = blank;
            cx.notify();
        }
        let written = self.comments.entry(panel.issue).or_default();
        match panel.thread.mode {
            Mode::New => written.comment = text,
            mode => written.over = (!blank).then_some((mode, text)),
        }
    }

    /// Back to a new comment, as far as it was written.
    fn reset_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.mention = None;
        if let Some(panel) = &mut self.panel {
            let written = self.comments.entry(panel.issue).or_default();
            written.over = None;
            let draft = written.comment.clone();
            panel.thread.mode = Mode::New;
            panel.thread.blank = draft.trim().is_empty();
            (panel.thread.composer)
                .update(cx, |composer, cx| composer.set_value(draft, window, cx));
        }
        cx.notify();
    }

    /// Whether the reply or the edit in the composer says something that is not sent.
    fn comment_unsaved(&self, cx: &gpui_kit::App) -> Option<&'static str> {
        let thread = &self.panel.as_ref()?.thread;
        let text = thread.composer.read(cx).value();
        match thread.mode {
            Mode::New => None,
            Mode::Reply(_) => (!text.trim().is_empty()).then_some("this reply"),
            Mode::Edit(id) => {
                let model = self.engine.model();
                let same = model.comment(id).is_some_and(|c| *c.body_md == *text);
                (!same).then_some("your changes to this comment")
            }
        }
    }

    /// Stops the reply or the edit; the focus goes back to its comment.
    fn drop_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let thread = self.panel.as_ref().map(|panel| &panel.thread);
        let back = thread.and_then(|thread| match thread.mode {
            Mode::New => None,
            Mode::Reply(id) | Mode::Edit(id) => thread.items.get(&id).cloned(),
        });
        self.reset_composer(window, cx);
        if let Some(back) = back {
            back.focus(window, cx);
        }
        if let Some(panel) = &mut self.panel
            && let Some(left) = panel.thread.left.take()
        {
            panel.scroll.set_offset(left);
        }
    }

    /// Esc: stops a reply or an edit (focus goes back to its comment), else leaves the composer.
    pub(super) fn leave_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(panel) = &self.panel else {
            return false;
        };
        let thread = &panel.thread;
        if thread.mode != Mode::New {
            match self.comment_unsaved(cx) {
                Some(what) => unsaved::ask(what, Self::drop_comment, window, cx),
                None => self.drop_comment(window, cx),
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
        self.mention = None;
        if let Some(panel) = &mut self.panel {
            let composer = panel.thread.composer.clone();
            panel.thread.mode = Mode::Reply(parent);
            panel.thread.blank = true;
            composer.update(cx, |composer, cx| composer.set_value("", window, cx));
            panel.thread.left = Some(panel.scroll.offset());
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
            self.mention = None;
            panel.thread.mode = Mode::Edit(id);
            panel.thread.blank = false;
            panel.thread.left = Some(panel.scroll.offset());
            panel
                .thread
                .composer
                .update(cx, |composer, cx| composer.set_value(body, window, cx));
        }
        self.focus_composer(window, cx);
    }

    /// Shift+Delete: deletes the comment, with Undo; its author or an admin may.
    fn delete_comment(&mut self, id: CommentId, window: &mut Window, cx: &mut Context<Self>) {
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
        let question = Question {
            title: "Delete this comment?".to_owned(),
            text: "Nobody can read it any more.".to_owned(),
            verb: "Delete",
            icon: Icon::Trash,
        };
        let op = Op::ArchiveComment { id, archived: true };
        let yes = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            if let Some(step) = this.edit(vec![op], cx) {
                this.show_undo("Comment deleted.", step, cx);
            }
        };
        confirm::ask(question, yes, window, cx);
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
    /// Top-level comments by time, each followed by its replies.
    comments: Vec<Shown>,
    activity: Vec<Activity>,
    load: Load,
    older: Older,
    may_comment: bool,
    /// The composer's label, and what it is doing if not writing a new comment.
    composing: (SharedString, Option<String>),
}

/// How much of the issue's history has arrived.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Load {
    Loading,
    /// Older activity did not fit in one reply.
    Partial,
    Complete,
}

/// The comments before the oldest one shown.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Older {
    None,
    OnServer,
    Loading,
}

/// "Ada" "moved it from Todo to In progress" "2m ago".
struct Activity {
    who: String,
    did: String,
    when: String,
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
    /// The author's avatar colours, by join order (UX-06 D10).
    slot: ui::Face,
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
    slots: &HashMap<UserId, ui::Face>,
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
        slot: slots.get(&comment.author).copied().unwrap_or_default(),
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

/// Reads what the conversation shows from `model`: top-level comments by time, each followed by
/// its replies, and the activity by time. A reply whose comment is older than the loaded history
/// stands on its own.
pub(super) fn view(
    model: &client::Model,
    issue: &IssueRow,
    thread: &Thread,
    said: Option<&mention::Said>,
) -> View {
    let comments = model.comments(issue.id);
    let mut reactions = model.reactions_on(issue.id);
    let slots = super::project_header::avatar_slots(model);
    let mut shown = |comment: &CommentRow| {
        let reactions = reactions.remove(&comment.id).unwrap_or_default();
        shown(model, comment, reactions, &slots)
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
    tops.sort_by_key(|comment| comment.created_ms);
    let mut listed = Vec::with_capacity(comments.len());
    for top in tops {
        listed.push(shown(top));
        if let Some(answers) = replies.remove(&top.id) {
            listed.extend(answers.into_iter().map(&mut shown));
        }
    }
    let mut strays: Vec<&CommentRow> = replies.into_values().flatten().collect();
    strays.sort_by_key(|comment| comment.created_ms);
    listed.extend(strays.into_iter().map(&mut shown));
    let history = model.history(issue.id);
    let mut rows: Vec<_> = history
        .map_or(&[][..], |history| history.activity.as_slice())
        .iter()
        .collect();
    rows.sort_by_key(|row| row.at_ms);
    let activity = rows
        .into_iter()
        .filter_map(|row| {
            let (who, did) = activity_text(model, row)?;
            Some(Activity {
                who,
                did,
                when: ago(row.at_ms),
            })
        })
        .collect();
    let (name, hint): (SharedString, _) = match thread.mode {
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
    let composing = (
        mention::label(name, thread.composer.entity_id(), said),
        hint,
    );
    View {
        comments: listed,
        activity,
        load: match history {
            None => Load::Loading,
            Some(history) if !history.complete => Load::Partial,
            Some(_) => Load::Complete,
        },
        older: match history {
            Some(history) if history.asked => Older::Loading,
            Some(history) if history.has_older() => Older::OnServer,
            _ => Older::None,
        },
        may_comment: may_comment(model, issue),
        composing,
    }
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

/// The same day twice says that only its time changed.
fn due_change(old: Option<&str>, new: Option<&str>) -> String {
    match new.and_then(|day| day.parse().ok()) {
        Some(_) if new == old => "changed the time it is due".to_owned(),
        Some(day) => format!(
            "set the due date to {}",
            planning::date_text(day, planning::today())
        ),
        None => "removed the due date".to_owned(),
    }
}

/// ("Ada", "moved it from Todo to In progress"); `None` for fields from a newer server.
fn activity_text(model: &client::Model, row: &ActivityRow) -> Option<(String, String)> {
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
    let planned = |value: Option<&str>| {
        value
            .and_then(|id| id.parse().ok())
            .and_then(|id| model.milestone(id))
    };
    let did = match row.field {
        ActivityField::Created => "created this task".to_owned(),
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
        ActivityField::Archived if new == Some("true") => "archived this task".to_owned(),
        ActivityField::Archived => "restored this task".to_owned(),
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
        ActivityField::Milestone => match planned(new) {
            Some(milestone) => format!("moved it to the {} milestone", milestone.name),
            None => "removed the milestone".to_owned(),
        },
        ActivityField::Release => match planned(new) {
            Some(release) => format!("put it in the {} release", release.name),
            None => "took it out of its release".to_owned(),
        },
        ActivityField::Cycle => match new
            .and_then(|id| id.parse().ok())
            .and_then(|id| model.cycle(id))
        {
            Some(cycle) if !cycle.name.is_empty() => format!("moved it to {}", cycle.name),
            Some(cycle) if cycle.number > 0 => format!("moved it to Cycle {}", cycle.number),
            Some(_) => "moved it to a new cycle".to_owned(),
            None => "took it out of the cycle".to_owned(),
        },
        ActivityField::Due => due_change(old, new),
        ActivityField::Estimate => match new.and_then(|points| points.parse().ok()) {
            Some(points) => format!("estimated it at {}", planning::points_text(points)),
            None => "removed the estimate".to_owned(),
        },
        ActivityField::Unknown => return None,
    };
    Some((actor, did))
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

/// The conversation: Comments and Activity as segmented tabs with their counts, then the chosen
/// one (`Main.dc.html:271-292`).
pub(super) fn render(
    thread: &mut Thread,
    view: View,
    window: &Window,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let loading = view.load == Load::Loading;
    let more = if view.older == Older::None { "" } else { "+" };
    let counts = [
        format!("{}{more}", view.comments.len()),
        view.activity.len().to_string(),
    ];
    let tabs: Vec<_> = [Tab::Comments, Tab::Activity]
        .into_iter()
        .zip(counts)
        .map(|(tab, count)| {
            let name = tab.name();
            let count = if loading { "…".to_owned() } else { count };
            let label = if loading {
                format!("{name}, loading")
            } else {
                format!("{name}, {count}")
            };
            segmented::tab(
                SharedString::from(format!("sheet-tab-{}", name.to_lowercase())),
                label,
                thread.tab == tab,
                &thread.tabs[tab as usize],
                Size::Small,
                p.mode,
            )
            .on_click(cx.listener(move |this, _, _, cx| this.show_thread_tab(tab, cx)))
            .child(name)
            .child(
                div()
                    .font_family(theme::MONO)
                    .font_features(theme::tabular())
                    .text_size(px(11.))
                    .opacity(0.7)
                    .child(count),
            )
        })
        .collect();
    let tab = thread.tab;
    let body = match tab {
        Tab::Comments => comments_tab(thread, view, window, p, cx),
        Tab::Activity => activity_tab(view.activity, view.load, p),
    };
    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(div().flex().child(
            segmented::track("sheet-tabs", "Conversation", Size::Small, p.mode).children(tabs),
        ))
        .child(
            div()
                .id("sheet-tab-panel")
                .role(Role::TabPanel)
                .aria_label(tab.name())
                .child(body),
        )
        .into_any_element()
}

/// The comments, 14 px apart, then the composer.
fn comments_tab(
    thread: &mut Thread,
    view: View,
    window: &Window,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let mut list = div()
        .id("thread")
        .role(Role::List)
        .aria_label("Comments")
        .flex()
        .flex_col()
        .gap(px(14.));
    if view.load == Load::Loading {
        list = list.child(note("thread-loading", "Loading comments…", p));
    }
    if view.older != Older::None {
        let loading = view.older == Older::Loading;
        let label = if loading {
            "Loading older comments…"
        } else {
            "Show older comments"
        };
        list = list.child(
            ui::text_button("older-comments", label)
                .debug_selector(|| "older-comments".to_owned())
                .ghost()
                .small()
                .on_click(cx.listener(|this, _, _, cx| this.show_older_comments(cx))),
        );
    }
    if view.load != Load::Loading && view.comments.is_empty() {
        list = list.child(note("thread-empty", "No comments yet.", p));
    }
    for shown in view.comments {
        let focus = thread
            .items
            .entry(shown.id)
            .or_insert_with(|| cx.focus_handle().tab_stop(true))
            .clone();
        list = list.child(comment(shown, &focus, p, cx));
    }
    let composer = if view.may_comment {
        composer(thread, view.composing, window, p, cx)
    } else {
        note("thread-closed", NOT_IN_PROJECT, p).into_any_element()
    };
    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(list)
        .child(composer)
        .into_any_element()
}

/// The composer: a bordered card that turns the focus colour while typing, the field, then
/// The emoji picker of the comment, over the page.
pub(super) fn layer(this: &Workspace, window: &Window) -> Option<AnyElement> {
    let emoji = this.panel.as_ref()?.thread.emoji.as_ref()?;
    let popup = spots::popup(emoji.at, emoji::WIDTH, emoji.picker.clone(), window);
    let popup = gpui_kit::deferred(popup).with_priority(1);
    Some(popup.into_any_element())
}

/// "Ctrl Enter to send" and the button, faded until there is something to send.
fn composer(
    thread: &Thread,
    (label, hint): (SharedString, Option<String>),
    window: &Window,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(p.mode);
    let state = thread.composer.read(cx);
    let typing = state.focus_handle(cx).is_focused(window);
    let empty = state.value().trim().is_empty();
    let send = match thread.mode {
        Mode::New => "Comment",
        Mode::Reply(_) => "Reply",
        Mode::Edit(_) => "Save",
    };
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .when_some(hint, |composer, hint| {
            composer.child(div().text_size(px(12.)).text_color(page.mu).child(hint))
        })
        .child(
            div()
                .rounded(px(12.))
                .border_1()
                .border_color(if typing { tokens::FOCUS_RING } else { page.b2 })
                .bg(page.card)
                .child(
                    // The kit pads an extra-small field 4 px across and 0 down.
                    div().pt(px(10.)).px(px(8.)).pb(px(4.)).child(
                        Textarea::new(&thread.composer)
                            .aria_label(label)
                            .appearance(false)
                            .xsmall()
                            .text_size(px(13.5))
                            .line_height(relative(1.5))
                            .text_color(page.tx),
                    ),
                )
                .child(
                    div()
                        .pl(px(12.))
                        .pr(px(8.))
                        .pb(px(8.))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            div()
                                .flex_1()
                                .text_size(px(11.5))
                                .text_color(page.mu)
                                .child(keys::hint("Ctrl Enter to send")),
                        )
                        .child(chat::tool(
                            "comment-emoji",
                            "Emoji",
                            (Icon::Emoji, 16.),
                            p,
                            Workspace::open_comment_emoji,
                            cx,
                        ))
                        .when(thread.mode != Mode::New, |footer| {
                            footer.child(
                                ui::sheet_button("comment-cancel", "Cancel", false, p)
                                    .h(px(30.))
                                    .rounded(px(8.))
                                    .text_size(px(12.5))
                                    .child(ui::words("Cancel"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.leave_composer(window, cx);
                                    })),
                            )
                        })
                        .child(
                            ui::sheet_button("comment-send", send, true, p)
                                .h(px(30.))
                                .rounded(px(8.))
                                .text_size(px(12.5))
                                .opacity(if empty { 0.4 } else { 1. })
                                .child(ui::words(send))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.send_comment(window, cx);
                                })),
                        ),
                ),
        )
        .into_any_element()
}

/// What happened, oldest first: a ring, who in the body colour, what, and when on the right
/// (`Main.dc.html:288`).
fn activity_tab(lines: Vec<Activity>, load: Load, p: &theme::Palette) -> AnyElement {
    let page = tokens::page(p.mode);
    let mut list = div()
        .id("activity")
        .role(Role::List)
        .aria_label("Activity")
        .pl(px(4.))
        .flex()
        .flex_col();
    match load {
        Load::Loading => list = list.child(note("thread-loading", "Loading activity…", p)),
        Load::Partial => {
            list = list.child(note("thread-partial", "Older activity is not shown.", p));
        }
        Load::Complete => {}
    }
    for (index, line) in lines.into_iter().enumerate() {
        let text = format!("{} {}", line.who, line.did);
        let who = HighlightStyle {
            color: Some(page.tx.into()),
            font_weight: Some(FontWeight::MEDIUM),
            ..HighlightStyle::default()
        };
        list = list.child(
            div()
                .id(("activity", index))
                .role(Role::ListItem)
                .aria_label(format!("{text}, {}", line.when))
                .py(px(8.))
                .flex()
                .items_center()
                .gap(px(10.))
                .text_size(px(13.))
                .text_color(page.tx3)
                .child(
                    div()
                        .flex_none()
                        .size(px(8.))
                        .rounded_full()
                        .border_2()
                        .border_color(page.b4),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(StyledText::new(text).with_highlights([(0..line.who.len(), who)])),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(page.mu)
                        .child(line.when),
                ),
        );
    }
    list.into_any_element()
}

fn comment(
    shown: Shown,
    focus: &FocusHandle,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(p.mode);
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
            .text_color(page.mu)
            .child("Comment deleted")
            .into_any_element(),
    };
    let edited = if shown.edited && live {
        " (edited)"
    } else {
        ""
    };
    let header = format!("{} · {}{edited}", shown.author, shown.when);
    let name = HighlightStyle {
        color: Some(page.tx.into()),
        font_weight: Some(FontWeight::SEMIBOLD),
        ..HighlightStyle::default()
    };
    let author = shown.author.len();
    let chips = chips(id, &shown.reactions, p, cx);
    let actions = comment_actions(id, live, shown.rights, p, cx);
    let face = ui::avatar(&shown.author, Some(shown.slot), 28., p);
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
        .on_action(cx.listener(move |this, _: &DeleteComment, window, cx| {
            this.delete_comment(id, window, cx);
        }))
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(3.))
        .child(
            div()
                .text_size(px(12.5))
                .text_color(page.mu)
                .child(StyledText::new(header).with_highlights([(0..author, name)])),
        )
        .child(
            div()
                .text_size(px(13.5))
                .line_height(relative(1.55))
                .text_color(page.tx2)
                .child(body),
        )
        .when(!chips.is_empty(), |item| {
            item.child(div().flex().flex_wrap().gap_1().children(chips))
        })
        .child(actions);
    div()
        .flex()
        .gap(px(10.))
        // A reply sits under its comment's text.
        .when(shown.reply, |row| row.ml(px(38.)))
        .child(face)
        .child(item)
        .into_any_element()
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
                .clickable()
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
            .clickable()
            .text_size(px(12.))
            .child(motion::hover(
                fill(name),
                div().text_color(p.text_faint).child(text),
                move |el, t| el.text_color(motion::lerp_color(p.text_faint, p.text, t)),
            ))
            .child(spots::spot(None))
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
            actions.child(button("delete", "Delete").on_click(cx.listener(
                move |this, _, window, cx| {
                    this.delete_comment(id, window, cx);
                },
            )))
        })
}
