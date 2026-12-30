//! What tells this person that others see their screen: a line with Stop that stays over
//! every program. The others do not see it.
use gpui_kit::{
    Bounds, Context, Entity, FontWeight, Render, Role, SharedString, Subscription, WeakEntity,
    Window, WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, div, point,
    prelude::*, size, white,
};
use voice::{Kind, Share};

use super::{
    super::{Workspace, people::kit::pressable},
    beside::{self, Beside, tell},
};
use crate::{
    icons::Icon,
    motion,
    scale::px,
    theme,
    ui::{self, tokens},
    unseen,
};

const LINE: (f32, f32) = (340., 48.);
/// How far under the upper edge of the screen.
const DROP: f32 = 12.;

struct Sign {
    workspace: WeakEntity<Workspace>,
    text: SharedString,
    _follows: [Subscription; 3],
}

impl Beside for Sign {
    fn workspace(&self) -> &WeakEntity<Workspace> {
        &self.workspace
    }
}

impl Sign {
    /// It goes by itself once `share` is over: the window whose button was pressed cannot be
    /// closed from outside at that moment.
    fn new(
        workspace: &Entity<Workspace>,
        share: Share,
        text: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        unseen::hide(window, true);
        let changed = cx.observe_in(workspace, window, move |_, workspace, window, cx| {
            if workspace.read(cx).calls.share != Some(share) {
                window.remove_window();
            }
        });
        let gone = cx.observe_release_in(workspace, window, |_, _, window, _| {
            window.remove_window();
        });
        // The keyboard can close every window: nobody shares anything without the line with Stop.
        let back = workspace.downgrade();
        let closed = cx.on_release(move |_, cx| {
            // Loomis itself may be closing.
            let _ = back.update(cx, |this, cx| {
                if this.calls.share == Some(share) {
                    this.stop_sharing(cx);
                }
            });
        });
        Self {
            workspace: workspace.downgrade(),
            text,
            _follows: [changed, gone, closed],
        }
    }
}

impl Render for Sign {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme::palette(cx);
        let page = tokens::page(p.mode);
        let stop = |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
            this.stop_sharing(cx);
        };
        let label = SharedString::from("Stop sharing");
        let stop = pressable("share-stop".into(), label, tell::<Self>(stop), cx)
            .h(px(30.))
            .px(px(12.))
            .rounded_full()
            .border_1()
            .border_color(tokens::DANGER_FILL)
            .bg(tokens::DANGER_FILL)
            .text_color(white())
            .hover(|button| button.opacity(0.88))
            .occlude()
            .child("Stop");
        let text = div()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_size(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .child(self.text.clone());
        beside::floating(&p)
            .id("share-sign")
            .role(Role::Status)
            .aria_label("Others see what you share")
            .size_full()
            .rounded_full()
            .text_color(page.tx)
            .font_family(theme::FONT)
            .pl(px(16.))
            .pr(px(8.))
            .flex_row()
            .items_center()
            .gap(px(10.))
            .child(ui::icon(Icon::ScreenShare, 17., page.bad_fg))
            .child(motion::pulse(7., page.bad, page.bad_bg))
            .child(text)
            .child(stop)
    }
}

impl Workspace {
    /// Puts up the line for what is shared now, on the screen it is about.
    pub(super) fn open_signs(&mut self, title: &str, cx: &mut Context<Self>) {
        let Some(share) = self.calls.share else {
            return;
        };
        let whole = share.source.kind == Kind::Screen;
        let what = if whole { "your screen" } else { title };
        let sound = if share.sound { " with sound" } else { "" };
        let text = format!("You\u{2019}re sharing {what}{sound}");
        let mut screens = cx.displays().into_iter().filter(|_| whole);
        let shared = screens.find(|screen| unseen::is_screen(screen.id(), share.source.id));
        let Some(display) = shared.or_else(|| cx.primary_display()) else {
            return self.unsigned(cx);
        };
        let screen = display.bounds();
        let room = size(px(LINE.0), px(LINE.1));
        let left = screen.origin.x + (screen.size.width - room.width) / 2.;
        let at = Bounds::new(point(left, screen.origin.y + px(DROP)), room);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(at)),
            display_id: Some(display.id()),
            titlebar: None,
            kind: WindowKind::PopUp,
            focus: false,
            is_resizable: false,
            window_background: WindowBackgroundAppearance::Transparent,
            ..WindowOptions::default()
        };
        let workspace = cx.entity();
        let opens = beside::open(options, cx, move |window, cx| {
            cx.new(|cx| Sign::new(&workspace, share, text.into(), window, cx))
        });
        cx.spawn(async move |this, cx| {
            let opened = opens.await;
            // Loomis may be gone, and the line with it.
            let _ = this.update(cx, |this, cx| {
                if opened.is_err() && this.calls.share == Some(share) {
                    this.unsigned(cx);
                }
                // One that opened after the end sees now that it is over.
                cx.notify();
            });
        })
        .detach();
    }

    /// Nobody shares a screen without being told so all the time.
    fn unsigned(&mut self, cx: &mut Context<Self>) {
        self.stop_sharing(cx);
        self.show_toast(
            "You stopped sharing: the Stop button could not be shown.",
            cx,
        );
    }
}
