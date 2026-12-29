//! What `/` in an empty message opens: the dialogs the buttons and menus of the chat open too.
use domain::MessageId;
use gpui_kit::{Context, EntityId, Window};

use super::{Place, Workspace, compose::side_of, later::When, menus::task_projects};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::views) enum Slash {
    Task,
    Remind,
    Call,
    Poll,
}

impl Workspace {
    /// The conversation whose new message is written in `field`; not one that is being edited.
    fn place_of(&self, field: EntityId) -> Option<Place> {
        let mut composers = self.chat.as_ref()?.composers.iter();
        let (place, _) = composers.find(|(_, composer)| composer.input.entity_id() == field)?;
        Some(*place)
    }

    fn last_message(&self, (channel, thread): Place) -> Option<MessageId> {
        let model = self.engine.model();
        let messages = match thread {
            Some(first) => model.thread(first),
            None => model.messages(channel),
        };
        let mut sent = messages.iter().rev().filter(|message| message.number > 0);
        sent.find(|message| !message.deleted).map(|last| last.id)
    }

    /// Whether the project that is open takes tasks from this person.
    pub(super) fn can_make_task(&self) -> bool {
        let model = self.engine.model();
        let open = self.selected;
        (task_projects(&model).iter()).any(|(project, _)| Some(*project) == open)
    }

    pub(super) fn new_task_here(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.can_write(cx) && !self.open_new_issue("", None, window, cx) {
            let text = "This project is still being set up. Try again in a moment.";
            self.show_toast(text, cx);
        }
    }

    /// Whether `slash` means something where `field` writes.
    pub(in crate::views) fn can_slash(&self, field: EntityId, slash: Slash) -> bool {
        let Some(place) = self.place_of(field) else {
            return false;
        };
        match slash {
            Slash::Task => self.can_make_task(),
            Slash::Remind => self.last_message(place).is_some(),
            Slash::Call => {
                let model = self.engine.model();
                let here = model.channel(place.0).is_some_and(|channel| channel.voice)
                    || model.direct_with(place.0).is_some();
                place.1.is_none() && model.voice_offered() && here && !self.in_call()
            }
            Slash::Poll => true,
        }
    }

    /// Takes the command out of the message and does it.
    pub(in crate::views) fn run_slash(
        &mut self,
        field: EntityId,
        slash: Slash,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(place) = self.place_of(field) else {
            return;
        };
        let composers = self.chat.as_ref().map(|chat| &chat.composers);
        if let Some(composer) = composers.and_then(|composers| composers.get(&place)) {
            let input = composer.input.clone();
            input.update(cx, |input, cx| input.set_value("", window, cx));
        }
        match slash {
            Slash::Task => self.new_task_here(window, cx),
            Slash::Remind => {
                if let Some(last) = self.last_message(place) {
                    self.ask_when(When::Remind(last), window, cx);
                }
            }
            Slash::Call => self.toggle_call(window, cx),
            Slash::Poll => self.open_poll(side_of(place), window, cx),
        }
    }
}
