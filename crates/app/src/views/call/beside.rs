//! Windows of their own beside Loomis: the call kept small, and who calls.
//!
//! gpui takes the window that drew something last for the window it is in. Such a window therefore
//! never touches the workspace while it draws, or what the workspace does next would happen in it;
//! it draws a picture that it takes whenever the workspace changes.
use gpui_kit::{Context, WeakEntity, Window};

use super::super::{Workspace, people::kit::Press};

pub(super) trait Beside: 'static {
    fn workspace(&self) -> &WeakEntity<Workspace>;
}

/// A press in the window `V` that the workspace carries out.
pub(super) fn tell<V: Beside>(press: impl Press) -> impl Press<V> {
    move |this: &mut V, window: &mut Window, cx: &mut Context<V>| {
        let workspace = this.workspace().clone();
        // Loomis may be closing, and this window with it.
        let _ = workspace.update(cx, |this, cx| press(this, window, cx));
    }
}
