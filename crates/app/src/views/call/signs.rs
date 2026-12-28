//! What tells this person that others see their screen: a red frame around it, and a line with Stop
//! that stays over every program. The others see neither.
use gpui_kit::{
    AnyWindowHandle, App, Bounds, Context, Entity, FontWeight, MouseButton, Pixels, Render, Role,
    SharedString, Subscription, WeakEntity, Window, WindowBackgroundAppearance, WindowBounds,
    WindowKind, WindowOptions, div, point, prelude::*, size,
};
use voice::{Kind, Share};

use super::{
    super::{Workspace, people::kit::pressable},
    beside::{Beside, tell},
};
use crate::{
    icons::Icon,
    motion,
    scale::px,
    theme,
    ui::{self, tokens},
    unseen,
};

const LINE: (f32, f32) = (360., 48.);
/// How far under the upper edge of the screen.
const DROP: f32 = 12.;
/// How thick the frame is; the scale of Loomis does not count.
const THICK: f32 = 4.;

struct Sign {
    workspace: WeakEntity<Workspace>,
    /// `None` is a side of the frame.
    text: Option<SharedString>,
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
        text: Option<SharedString>,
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
        let (back, says) = (workspace.downgrade(), text.is_some());
        let closed = cx.on_release(move |_, cx| {
            // Loomis itself may be closing.
            let _ = back.update(cx, |this, cx| {
                if says && this.calls.share == Some(share) {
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
        let Some(text) = self.text.clone() else {
            return div().size_full().bg(tokens::DANGER_FILL).into_any_element();
        };
        let stop = |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
            this.stop_sharing(cx);
        };
        let label = SharedString::from("Stop sharing");
        let stop = pressable("share-stop".into(), label, tell::<Self>(stop), cx)
            .h(px(30.))
            .px(px(12.))
            .rounded(px(8.))
            .border_1()
            .border_color(tokens::DANGER_FILL)
            .bg(tokens::DANGER_FILL)
            .text_color(gpui_kit::white())
            .hover(|button| button.opacity(0.9))
            // The line behind it moves the window when it is pressed.
            .occlude()
            .child("Stop");
        let text = div()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_size(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .child(text);
        div()
            .id("share-sign")
            .role(Role::Status)
            .aria_label("Others see what you share")
            .size_full()
            .bg(page.card)
            .text_color(page.tx)
            .font_family(theme::FONT)
            .border_1()
            .border_color(page.b2)
            .pl(px(14.))
            .pr(px(9.))
            .flex()
            .items_center()
            .gap(px(10.))
            // It has no title bar: it is moved by all of it that is not a button.
            .on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move())
            .child(ui::icon(Icon::ScreenShare, 17., page.bad_fg))
            .child(motion::pulse(7., page.bad, page.bad_bg))
            .child(text)
            .child(stop)
            .into_any_element()
    }
}

/// The four sides of a frame inside `screen`: above, below, left and right.
fn sides(screen: Bounds<Pixels>) -> [Bounds<Pixels>; 4] {
    let thick = gpui_kit::px(THICK);
    let (at, all) = (screen.origin, screen.size);
    let along = size(all.width, thick);
    let up = size(thick, all.height - thick * 2.);
    let below = point(at.x, at.y + all.height - thick);
    let right = point(at.x + all.width - thick, at.y + thick);
    [
        Bounds::new(at, along),
        Bounds::new(below, along),
        Bounds::new(point(at.x, at.y + thick), up),
        Bounds::new(right, up),
    ]
}

impl Workspace {
    /// Puts up the signs for what is shared now. A window has no frame of ours: it can be moved
    /// under others, and Windows draws its own around it.
    pub(super) fn open_signs(&mut self, title: &str, cx: &mut Context<Self>) {
        let Some(share) = self.calls.share else {
            return;
        };
        let whole = share.source.kind == Kind::Screen;
        let text = if whole {
            "You\u{2019}re sharing your screen".to_owned()
        } else {
            format!("You\u{2019}re sharing {title}")
        };
        let mut screens = cx.displays().into_iter().filter(|_| whole);
        let shared = screens.find(|screen| unseen::is_screen(screen.id(), share.source.id));
        // A frame around a wrong screen would be worse than none.
        let framed = shared.is_some();
        let Some(display) = shared.or_else(|| cx.primary_display()) else {
            return self.unsigned(cx);
        };
        let screen = display.bounds();
        let room = size(px(LINE.0), px(LINE.1));
        let left = screen.origin.x + (screen.size.width - room.width) / 2.;
        let line = Bounds::new(point(left, screen.origin.y + px(DROP)), room);
        let mut signs = vec![(line, Some(SharedString::from(text)))];
        if framed {
            signs.extend(sides(screen).map(|side| (side, None)));
        }
        for (at, text) in signs {
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(at)),
                display_id: Some(display.id()),
                titlebar: None,
                kind: WindowKind::PopUp,
                focus: false,
                is_resizable: false,
                is_movable: text.is_some(),
                window_background: WindowBackgroundAppearance::Opaque,
                ..WindowOptions::default()
            };
            open(options, share, text, cx);
        }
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

fn open(
    options: WindowOptions,
    share: Share,
    text: Option<SharedString>,
    cx: &mut Context<Workspace>,
) {
    let workspace = cx.entity();
    let says = text.is_some();
    let opens = gpui_kit::open_window(options, cx, move |window, cx: &mut App| {
        theme::follow(window, cx);
        cx.new(|cx| Sign::new(&workspace, share, text, window, cx))
    });
    cx.spawn(async move |this, cx| {
        let opened: Result<(AnyWindowHandle, _), _> = opens.await;
        // Loomis may be gone, and the signs with it.
        let _ = this.update(cx, |this, cx| {
            if opened.is_err() && says && this.calls.share == Some(share) {
                this.unsigned(cx);
            }
            // A sign that opened after the end sees now that it is over.
            cx.notify();
        });
    })
    .detach();
}

#[cfg(test)]
mod tests;
