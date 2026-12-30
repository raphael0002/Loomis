//! F2: a folder or file gets its new name where it stands. Enter or a press elsewhere keeps it, Esc
//! does not.
use gpui_kit::{
    Div, Entity, Focusable as _, MouseButton, Role, SharedString, Stateful, Subscription, Window,
    component::input::{Enter, Input, InputEvent, InputState},
    deferred, div,
    prelude::*,
};

use super::{
    super::{
        Workspace,
        files::{Item, On},
    },
    Thing,
};
use crate::{scale::px, ui::tokens::PageColors};

pub(super) struct Naming {
    thing: Thing,
    input: Entity<InputState>,
    /// Why what was typed cannot be its name.
    refused: Option<SharedString>,
    _typed: Subscription,
}

/// What `thing` is for the menus and dialogs of files.
pub(super) fn on(this: &Workspace, thing: Thing) -> Option<On> {
    match thing {
        Thing::Folder(id) => Some(On::Folder(id)),
        Thing::File(id) => {
            let model = this.engine.model();
            model.attachment(id).map(|row| On::File(Item::stored(row)))
        }
    }
}

impl Workspace {
    /// Opens the field on `thing`; false when the page does not list it now.
    pub(in crate::views) fn name_doc(
        &mut self,
        thing: Thing,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(project) = self.selected else {
            return false;
        };
        if self.files.over_page().is_some() || self.in_docs_trash() || !self.may_edit_docs(project)
        {
            return false;
        }
        let entries = self.entries(project);
        let Some(entry) = entries.iter().find(|entry| entry.thing == thing) else {
            return false;
        };
        let name = entry.name.clone();
        // The ending is left out, as in Explorer: one mostly means the name before it.
        let ending = name.rfind('.').filter(|at| *at > 0 && entry.item.is_some());
        let chosen = 0..ending.unwrap_or(name.len());
        let input = cx.new(|cx| {
            let mut input = InputState::new(window, cx).default_value(name);
            input.set_selected_range(chosen, cx);
            input
        });
        let typed =
            cx.subscribe_in(
                &input,
                window,
                |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::PressEnter { .. } => this.keep_doc_name(false, window, cx),
                    InputEvent::Blur => this.keep_doc_name(true, window, cx),
                    InputEvent::Change => {
                        let screen = this.docs.as_mut();
                        if let Some(naming) = screen.and_then(|screen| screen.naming.as_mut()) {
                            naming.refused = None;
                            cx.notify();
                        }
                    }
                    InputEvent::Focus => {}
                },
            );
        input.focus_handle(cx).focus(window, cx);
        if let Some(screen) = &mut self.docs {
            screen.walk.picked = vec![thing];
            screen.from = Some(thing);
            screen.naming = Some(Naming {
                thing,
                input,
                refused: None,
                _typed: typed,
            });
        }
        cx.notify();
        true
    }

    /// Keeps the typed name. One that cannot be stays in the field with the reason, or is dropped
    /// with a message when the field was `left`.
    fn keep_doc_name(&mut self, left: bool, window: &mut Window, cx: &mut Context<Self>) {
        let naming = self.docs.as_mut().and_then(|screen| screen.naming.take());
        let Some(mut naming) = naming else { return };
        cx.notify();
        let Some(on) = on(self, naming.thing) else {
            return;
        };
        let typed = naming.input.read(cx).value();
        match self.rename_to(&on, &typed, cx) {
            Ok(()) if left => {}
            Ok(()) => self.focus_doc(naming.thing, window, cx),
            Err(why) if left => self.show_toast(why, cx),
            Err(why) => {
                naming.refused = Some(why);
                if let Some(screen) = &mut self.docs {
                    screen.naming = Some(naming);
                }
            }
        }
    }

    /// Esc: true if a name was being typed; it stays as it was.
    pub(super) fn leave_doc_name(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let naming = self.docs.as_mut().and_then(|screen| screen.naming.take());
        let Some(naming) = naming else { return false };
        self.focus_doc(naming.thing, window, cx);
        true
    }

    pub(super) fn focus_doc(&mut self, thing: Thing, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(screen) = &mut self.docs {
            screen.walk.focus(thing, cx).focus(window, cx);
            cx.notify();
        }
    }
}

/// The field in place of the name of `thing`, while that is being renamed.
pub(super) fn field(this: &Workspace, thing: Thing, page: &PageColors) -> Option<Stateful<Div>> {
    let naming = this.docs.as_ref()?.naming.as_ref()?;
    if naming.thing != thing {
        return None;
    }
    let refused = naming.refused.clone();
    let edge = if refused.is_some() {
        page.bad
    } else {
        page.acc
    };
    let why = refused.map(|why| {
        let why = div()
            .id("doc-name-refused")
            .debug_selector(|| "doc-name-refused".to_owned())
            .role(Role::Alert)
            .aria_label(why.clone())
            .absolute()
            .top(px(30.))
            .left_0()
            .w(px(260.))
            .px(px(10.))
            .py(px(7.))
            .rounded(px(8.))
            .border_1()
            .border_color(page.bad)
            .bg(page.card)
            .text_size(px(12.))
            .text_color(page.bad_fg)
            .child(why);
        deferred(why)
    });
    let input = Input::new(&naming.input)
        .aria_label("New name")
        .appearance(false)
        .p_0()
        .text_size(px(13.));
    let field = div()
        .id("doc-name")
        .debug_selector(|| "doc-name".to_owned())
        .relative()
        .flex_1()
        .min_w_0()
        .h(px(26.))
        .px(px(6.))
        .flex()
        .items_center()
        .rounded(px(4.))
        .border_1()
        .border_color(edge)
        .bg(page.card)
        // Passed on, the key would reach the field once more as a typed character.
        .on_action(|_: &Enter, _, _| {})
        // A press in the field neither opens nor drags the row.
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(input)
        .children(why);
    Some(field)
}
