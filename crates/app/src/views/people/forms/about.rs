//! What a call is about, which its people say for whoever may join it.
use domain::{CALL_ABOUT_MAX, ChannelId, call_about};
use gpui_kit::{AnyElement, Window, prelude::*};

use super::{super::super::Workspace, Form, Frame, Kind, Name, Wrong, field, fields, frame};
use crate::ui::tokens::PageColors;

impl Workspace {
    pub(in crate::views) fn open_about(
        &mut self,
        channel: ChannelId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = {
            let model = self.engine.model();
            let call = model.call(channel);
            call.map_or_else(String::new, |call| call.about.clone())
        };
        let mut form = Form::new(Kind::About(channel), &[Name::About], window, cx);
        form.fill(Name::About, now, window, cx);
        self.show_form(form, Name::About, window, cx);
    }

    pub(super) fn save_about(
        &mut self,
        channel: ChannelId,
        cx: &mut Context<Self>,
    ) -> Result<bool, Wrong> {
        let Some(form) = &self.form else {
            return Ok(true);
        };
        let typed = form.text(Name::About, cx);
        let Ok(about) = call_about(&typed) else {
            return Err(vec![(Name::About, "Shorten this to 80 characters.")]);
        };
        self.engine.set_call_about(channel, about.to_owned());
        Ok(true)
    }
}

pub(super) fn render(
    form: &Form,
    page: &PageColors,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let help = format!("Up to {CALL_ABOUT_MAX} characters. Gone when the call ends.");
    let said = field(form, Name::About, None, Some(help.into()), page, window, cx);
    let said = fields(page).child(said);
    let about = Frame {
        id: "call-about-form",
        title: "This call".to_owned(),
        line: "Everyone who can see the channel reads it beside the call.".to_owned(),
        save: "Save",
    };
    frame(form, about, said, None, page, window, cx)
}
