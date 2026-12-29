//! The pictures of people and workspaces: fetching them, and changing one's own and the
//! workspace's in Settings.
use client::AuthError;
use gpui_kit::{Context, Div, Entity, SharedString, Window, div, prelude::*};
use protocol::MemberRow;

use super::{
    Workspace,
    confirm::{self, Question},
    crop::{self, Crop, Cut, For, Opened},
    people::kit,
    shapes::{Chosen, Shapes},
    workspaces::Space,
};
use crate::{
    icons::Icon,
    scale::px,
    ui::{self, pictures, tokens::PageColors},
};

impl Workspace {
    /// Fetches the pictures of everyone and every workspace that are not here yet.
    pub(super) fn fetch_pictures(&self, cx: &Context<Self>) {
        let mut ids: Vec<_> = (self.workspaces.iter())
            .filter_map(|space| space.picture)
            .collect();
        {
            let model = self.engine.model();
            ids.extend(model.members().filter_map(|member| member.picture));
            let workspace = model.workspace();
            ids.extend(workspace.and_then(|row| row.picture));
            let emoji = workspace.into_iter().flat_map(|row| &row.emoji);
            ids.extend(emoji.map(|emoji| emoji.picture));
        }
        for id in ids {
            if !pictures::wanted(id) {
                continue;
            }
            let coming = self.engine.picture(id);
            cx.spawn(async move |this, cx| {
                // One that did not come is asked for again at the next connection.
                let Ok(Ok(bytes)) = coming.await else { return };
                let unpacking = cx
                    .background_executor()
                    .spawn(async move { pictures::unpack(&bytes) });
                let Some(sizes) = unpacking.await else { return };
                pictures::put(id, sizes);
                let _ = this.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }
    }

    fn choose_picture(whose: For, window: &mut Window, cx: &mut Context<Self>) {
        let picked = crop::pick(cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some(opened) = picked.await else { return };
            let _ = this.update_in(cx, |this, window, cx| match opened {
                Ok(opened) => this.open_crop(whose, opened, window, cx),
                Err(why) => this.show_toast(why, cx),
            });
        })
        .detach();
    }

    fn open_crop(
        &mut self,
        whose: For,
        opened: Opened,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dialog = cx.new(|cx| Crop::new(whose, opened, window, cx));
        cx.subscribe(&dialog, move |this, dialog, Cut(file): &Cut, cx| {
            let file = file.clone();
            let sending = this
                .engine
                .ask(async move |auth, token, workspace| match whose {
                    For::Me => auth.set_my_picture(&token, file).await,
                    For::Workspace => auth.set_workspace_picture(&token, workspace, file).await,
                });
            cx.spawn(async move |this, cx| {
                let Ok(sent) = sending.await else { return };
                let _ = this.update(cx, |this, cx| match sent {
                    Ok(()) => this.pictured(&dialog, "Picture saved", cx),
                    Err(error) => dialog.update(cx, |dialog, cx| dialog.failed(why(&error), cx)),
                });
            })
            .detach();
        })
        .detach();
        self.dialog = Some(dialog.into());
        cx.notify();
    }

    fn open_shapes(&mut self, look: u8, window: &mut Window, cx: &mut Context<Self>) {
        let dialog = cx.new(|cx| Shapes::new(look, window, cx));
        cx.subscribe(&dialog, |this, dialog, &Chosen(look): &Chosen, cx| {
            let sending = this.engine.ask(async move |auth, token, workspace| {
                auth.set_workspace_look(&token, workspace, look).await
            });
            cx.spawn(async move |this, cx| {
                let Ok(sent) = sending.await else { return };
                let _ = this.update(cx, |this, cx| match sent {
                    Ok(()) => this.pictured(&dialog, "Shape saved", cx),
                    Err(error) => dialog.update(cx, |dialog, cx| dialog.failed(why(&error), cx)),
                });
            })
            .detach();
        })
        .detach();
        self.dialog = Some(dialog.into());
        cx.notify();
    }

    /// It is saved: `dialog` goes, unless another one is open by now.
    pub(super) fn pictured<V: 'static>(
        &mut self,
        dialog: &Entity<V>,
        done: &'static str,
        cx: &mut Context<Self>,
    ) {
        if (self.dialog.as_ref()).is_some_and(|open| open.entity_id() == dialog.entity_id()) {
            self.dialog = None;
        }
        self.show_toast(done, cx);
    }

    fn ask_to_remove_picture(window: &mut Window, cx: &mut Context<Self>) {
        let question = Question {
            title: "Remove your picture?".into(),
            text: "Your initials are shown in its place.".into(),
            verb: "Remove",
            icon: Icon::Trash,
        };
        let yes = |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            let removing =
                (this.engine).ask(async move |auth, token, _| auth.remove_my_picture(&token).await);
            cx.spawn(async move |this, cx| {
                let Ok(removed) = removing.await else { return };
                let text = removed.map_or_else(|error| why(&error), |()| "Picture removed".into());
                let _ = this.update(cx, |this, cx| this.show_toast(text, cx));
            })
            .detach();
        };
        confirm::ask(question, yes, window, cx);
    }
}

/// Why a picture was not saved.
pub(super) fn why(error: &AuthError) -> SharedString {
    match error {
        AuthError::Server(403) => "You may not change this any more.".into(),
        AuthError::Server(401) => "Your session is being renewed. Try again.".into(),
        AuthError::Server(404) => {
            "This server does not keep pictures yet. It has to be updated first.".into()
        }
        AuthError::Http(_) => {
            "Loomis cannot reach the server. Check your connection and try again.".into()
        }
        other => format!("Could not save it: {other}.").into(),
    }
}

/// One's own picture and what can be done with it.
pub(super) fn mine(me: &MemberRow, page: &PageColors, cx: &mut Context<Workspace>) -> Div {
    let face = ui::Face {
        picture: me.picture,
        ..ui::Face::default()
    };
    let p = crate::theme::palette(cx);
    let label = if me.picture.is_some() {
        "Change"
    } else {
        "Upload picture"
    };
    let choose = |_: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
        Workspace::choose_picture(For::Me, window, cx);
    };
    let upload = kit::button("my-picture", label, page, choose, cx)
        .child(ui::icon(Icon::Upload, 14., page.tx3))
        .child(label);
    let remove = me.picture.is_some().then(|| {
        let ask = |_: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
            Workspace::ask_to_remove_picture(window, cx);
        };
        kit::button("remove-my-picture", "Remove picture", page, ask, cx).child("Remove")
    });
    row()
        .child(ui::avatar_plain(&me.name, Some(face), 48., &p))
        .child(upload)
        .children(remove)
}

/// The workspace's picture or shape, and what may be done with it.
pub(super) fn theirs(
    space: &Space,
    may: bool,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let shown = row().child(space.mark(48., 14.));
    if !may {
        return shown;
    }
    let look = space.worn();
    let choose = |_: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
        Workspace::choose_picture(For::Workspace, window, cx);
    };
    let shapes = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
        this.open_shapes(look, window, cx);
    };
    let shapes =
        kit::button("workspace-shape", "Choose a shape", page, shapes, cx).child("Choose a shape");
    let upload = kit::button("workspace-picture", "Upload picture", page, choose, cx)
        .child(ui::icon(Icon::Upload, 14., page.tx3))
        .child("Upload picture");
    shown.child(shapes).child(upload)
}

fn row() -> Div {
    div().flex().flex_wrap().items_center().gap(px(8.))
}

#[cfg(test)]
mod tests;
