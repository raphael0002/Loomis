//! What is typed and not saved in the dialog on top. Esc, Cancel and the x ask before it is thrown
//! away; a press beside such a dialog leaves it open.
use gpui_kit::{App, Window, prelude::*};

use super::{
    Workspace,
    confirm::{self, Question},
    new_project::NewProject,
};
use crate::icons::Icon;

/// Asks before `what` is thrown away, then does `yes`.
pub(super) fn ask(
    what: &str,
    yes: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let question = Question {
        title: format!("Discard {what}?"),
        text: "It is not saved, and what you typed can\u{2019}t be brought back.".to_owned(),
        verb: "Discard",
        icon: Icon::Trash,
    };
    confirm::ask(question, yes, window, cx);
}

impl Workspace {
    /// What closing the dialog on top would lose, as the question about it names it.
    fn unsaved(&self, cx: &App) -> Option<&'static str> {
        if let Some(form) = &self.form {
            return form.unsaved(cx);
        }
        let settings = self.people.as_ref().and_then(|people| people.unsaved(cx));
        let chat = self.chat.as_ref().and_then(|chat| chat.unsaved(cx));
        let task = self.issue_dialog.as_ref();
        let task = task.filter(|task| task.read(cx).typed());
        // A new workspace has only a name, and an import a file that is still there.
        let project = self.dialog.clone();
        let project = project.and_then(|dialog| dialog.downcast::<NewProject>().ok());
        let project = project.filter(|project| project.read(cx).typed(cx));
        settings
            .or(chat)
            .or(task.map(|_| "this task"))
            .or(project.map(|_| "this project"))
    }

    /// Asks before the dialog on top closes with something typed in it. False when there is
    /// nothing to lose, and it may just close.
    pub(super) fn keep_unsaved(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(what) = self.unsaved(cx) else {
            return false;
        };
        ask(what, Self::close_top, window, cx);
        true
    }

    fn close_top(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let closed = self.close_form(window, cx)
            || self.close_people_popup(window, cx)
            || self.close_chat_popup(window, cx);
        if !closed {
            self.close_new(window, cx);
        }
    }

    /// Goes on with `then`, which leaves this place, after asking about what that would lose.
    pub(super) fn after_unsaved(
        &mut self,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(what) = self.unsaved(cx) else {
            return then(self, window, cx);
        };
        let leave = |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            this.close_top(window, cx);
            then(this, window, cx);
        };
        ask(what, leave, window, cx);
    }

    /// True if the New task or New project dialog was open.
    pub(super) fn close_new(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let open = self.dialog.take().is_some() || self.issue_dialog.take().is_some();
        if open {
            self.focus.focus(window, cx);
            cx.notify();
        }
        open
    }
}
