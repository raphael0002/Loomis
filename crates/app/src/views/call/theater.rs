//! A shared screen in a window of its own, for a second monitor.
use domain::Show;
use gpui_kit::{
    AnyWindowHandle, App, Context, Entity, FocusHandle, FontWeight, KeyDownEvent, Render, Role,
    SharedString, Subscription, TitlebarOptions, WeakEntity, Window, WindowBounds, WindowOptions,
    black, div, prelude::*, size, white,
};
use voice::Film;

use super::{super::Workspace, films::Shot, tile};
use crate::{icons::Icon, scale::px, theme, ui};

const ROOM: (f32, f32) = (1120., 660.);

/// The window as the call knows it.
pub(super) struct Theater {
    pub(super) film: Film,
    view: WeakEntity<View>,
    window: AnyWindowHandle,
}

impl Theater {
    pub(super) fn show(&self, shot: Shot, cx: &mut App) {
        // It may be closing.
        let _ = self.view.update(cx, |view, cx| {
            view.shot = Some(shot);
            cx.notify();
        });
    }

    pub(super) fn close(self, cx: &mut App) {
        // It may be closing.
        let _ = self
            .window
            .update(cx, |_, window, _| window.remove_window());
    }
}

struct View {
    title: SharedString,
    shot: Option<Shot>,
    focus: FocusHandle,
    _follows: [Subscription; 3],
}

impl View {
    fn new(
        workspace: &Entity<Workspace>,
        (film, title): (Film, SharedString),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let changed = cx.observe_in(workspace, window, move |_, workspace, window, cx| {
            let call = workspace.read(cx).calls.current.as_ref();
            if !call.is_some_and(|call| call.state.shown.contains(&film)) {
                window.remove_window();
            }
        });
        let gone = cx.observe_release_in(workspace, window, |_, _, window, _| {
            window.remove_window();
        });
        let back = workspace.downgrade();
        let closed = cx.on_release(move |_, cx| {
            // Loomis itself may be closing.
            let _ = back.update(cx, |this, cx| this.theater_closed(film, cx));
        });
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        Self {
            title,
            shot: workspace.read(cx).calls.films.shots.get(&film).cloned(),
            focus,
            _follows: [changed, gone, closed],
        }
    }
}

impl Render for View {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (label, icon) = if window.is_fullscreen() {
            ("Leave full screen", Icon::Shrink)
        } else {
            ("Full screen", Icon::Enlarge)
        };
        let press = |_: &mut Self, window: &mut Window, _: &mut Context<Self>| {
            window.toggle_fullscreen();
        };
        let whole = tile::on_stage("theater-full", label, press, cx)
            .child(ui::icon(icon, 14., white().into()))
            .child(label);
        let picture = self.shot.as_ref().map(tile::whole);
        let waits = picture.is_none().then(|| {
            div()
                .text_size(px(14.))
                .font_weight(FontWeight::MEDIUM)
                .child(format!("{}\u{2026}", self.title))
        });
        div()
            .id("theater")
            .role(Role::Image)
            .aria_label(self.title.clone())
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .bg(black())
            .text_color(white())
            .font_family(theme::FONT)
            .flex()
            .items_center()
            .justify_center()
            .on_click(|event, window, _| {
                if event.click_count() == 2 {
                    window.toggle_fullscreen();
                }
            })
            .on_key_down(|event: &KeyDownEvent, window, _| {
                let full = window.is_fullscreen();
                match event.keystroke.key.as_str() {
                    "f11" => window.toggle_fullscreen(),
                    "escape" if full => window.toggle_fullscreen(),
                    "escape" => window.remove_window(),
                    _ => {}
                }
            })
            .group("theater")
            .children(picture)
            .children(waits)
            .child(
                div()
                    .absolute()
                    .top(px(12.))
                    .right(px(12.))
                    .opacity(0.)
                    .group_hover("theater", |tools| tools.opacity(1.))
                    .child(whole),
            )
    }
}

impl Workspace {
    /// Opens `film` in a window of its own, or brings that to the front.
    pub(super) fn open_theater(&mut self, film: Film, cx: &mut Context<Self>) {
        if self.calls.theater_opens.is_some() {
            return;
        }
        if let Some(open) = self.calls.theater.take() {
            let same = open.film == film;
            // One at a time: the other one closes, and this opens in its place.
            let found = open.window.update(cx, |_, window, _| {
                if same {
                    window.activate_window();
                } else {
                    window.remove_window();
                }
            });
            if same && found.is_ok() {
                self.calls.theater = Some(open);
                return;
            }
        }
        let name = self.person_name(film.who);
        let title = SharedString::from(match film.show {
            Show::Screen => format!("{name}\u{2019}s screen"),
            Show::Camera => format!("{name}\u{2019}s camera"),
        });
        let room = size(px(ROOM.0), px(ROOM.1));
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, room, cx)),
            titlebar: Some(TitlebarOptions {
                title: Some(title.clone()),
                ..TitlebarOptions::default()
            }),
            ..WindowOptions::default()
        };
        let workspace = cx.entity();
        let opens = gpui_kit::open_window(options, cx, move |window, cx| {
            theme::follow(window, cx);
            cx.new(|cx| View::new(&workspace, (film, title), window, cx))
        });
        self.calls.theater_opens = Some(cx.spawn(async move |this, cx| {
            let opened = opens.await;
            // Loomis may be gone, and the window goes with it.
            let _ = this.update(cx, |this, cx| {
                this.calls.theater_opens = None;
                match opened {
                    Ok((window, view)) => {
                        this.calls.theater = Some(Theater {
                            film,
                            view: view.downgrade(),
                            window,
                        });
                        this.follow_films(cx);
                        cx.notify();
                    }
                    Err(error) => {
                        this.show_toast(format!("The window did not open: {error}"), cx);
                    }
                }
            });
        }));
    }

    /// Another one may be open by now.
    fn theater_closed(&mut self, film: Film, cx: &mut Context<Self>) {
        if (self.calls.theater.as_ref()).is_some_and(|open| open.film == film) {
            self.calls.theater = None;
            self.follow_films(cx);
            cx.notify();
        }
    }
}
