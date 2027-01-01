//! Loomis desktop app (views and view state only).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(any(test, target_os = "macos"))]
mod app_menu;
mod busy;
mod chrome;
mod components;
mod export;
mod front;
mod glide;
mod icons;
mod idle;
mod keys;
#[cfg(windows)]
mod libraries;
mod links;
mod motion;
mod paths;
mod scale;
#[cfg(windows)]
mod sender;
#[cfg(windows)]
mod setup;
mod shell;
mod sound;
mod splash;
mod spots;
mod theme;
mod tray;
mod ui;
mod unseen;
mod updates;
mod views;

use std::{fs::File, sync::Arc};

use crate::scale::px;
use client::Auth;
use gpui_kit::{
    App, AppContext as _, Context, Global, IntoElement, ParentElement as _, Render, Role,
    SharedString, Styled as _, TaskExt as _, TitlebarOptions, Window, WindowBounds, WindowOptions,
    application, div, open_window, prelude::*, size,
};

use crate::{shell::Profile, splash::Start};

const DEFAULT_PROFILE: &str = "default";

/// Keeps the tokio runtime (sign-in, refresh) alive as long as the app.
struct Runtime(
    #[expect(dead_code, reason = "held only to keep the runtime alive")] tokio::runtime::Runtime,
);

impl Global for Runtime {}

struct Args {
    profile: String,
    server: Option<String>,
    theme: Option<theme::Mode>,
    /// A `loomis://` link the system hands over.
    open: Option<String>,
}

/// `--profile <name>` keeps a separate sign-in and cache (two windows side by side);
/// `--server <url>` picks the Loomis server, over the one saved on the sign-in screen; `--theme light|dark` overrides Windows' choice. `--open <link>`, alone, follows a `loomis://` link.
fn args() -> Result<Args, String> {
    let mut profile = DEFAULT_PROFILE.to_owned();
    let mut server = String::new();
    let mut theme = String::new();
    let mut args = std::env::args().skip(1).peekable();
    // The text of a link comes from outside: nothing after it may count as an option.
    if args.next_if(|arg| arg == "--open").is_some() {
        return Ok(Args {
            profile,
            server: None,
            theme: None,
            open: args.next(),
        });
    }
    while let Some(arg) = args.next() {
        let slot = match arg.as_str() {
            "--profile" => &mut profile,
            "--server" => &mut server,
            "--theme" => &mut theme,
            other => {
                return Err(format!(
                    "Loomis does not know the option \"{other}\". It takes --profile, --server \
                     and --theme."
                ));
            }
        };
        match args.next() {
            Some(value) if !value.starts_with("--") => *slot = value,
            _ => return Err(format!("{arg} needs a value.")),
        }
    }
    let theme = match theme.as_str() {
        "" => None,
        "light" => Some(theme::Mode::Light),
        "dark" => Some(theme::Mode::Dark),
        other => return Err(format!("--theme must be light or dark, not \"{other}\".")),
    };
    let server = server.trim_end_matches('/');
    let server = (!server.is_empty()).then(|| server.to_owned());
    Ok(Args {
        profile,
        server,
        theme,
        open: None,
    })
}

fn credential_store() -> Result<Arc<keyring_core::CredentialStore>, String> {
    // It holds the key of the offline copy too: without it that would be taken for unreadable.
    #[cfg(windows)]
    let store = windows_native_keyring_store::Store::new();
    #[cfg(target_os = "macos")]
    let store = apple_native_keyring_store::keychain::Store::new();
    // Without a store of the system's, the sign-in lasts one run.
    #[cfg(not(any(windows, target_os = "macos")))]
    let store = keyring_core::mock::Store::new();
    match store {
        Ok(store) => Ok(store),
        Err(error) => Err(format!(
            "Loomis could not open the place where sign-ins are kept: {error}"
        )),
    }
}

struct Ready {
    profile: Profile,
    lock: File,
    runtime: tokio::runtime::Runtime,
}

/// Everything checked before a window opens; an `Err` is shown to the user as is.
fn prepare(args: &Args) -> Result<Ready, String> {
    let (local, home) = (std::env::var_os("LOCALAPPDATA"), std::env::var_os("HOME"));
    let local = paths::local_data(keys::MAC, local, home)
        .ok_or("Loomis could not find a folder for its data (LOCALAPPDATA or HOME is not set).")?;
    let dir = paths::profile_dir(&local, &args.profile).map_err(|_| {
        format!(
            "\"{}\" cannot be a profile name. Use letters, digits, - or _.",
            args.profile
        )
    })?;
    std::fs::create_dir_all(&dir)
        .map_err(|error| format!("Loomis could not create {}: {error}", dir.display()))?;
    #[cfg(windows)]
    if let Some(data) = dir.parent() {
        sender::introduce(data);
    }
    // One window per profile: two would share a cache and rotate each other's refresh token.
    // Never truncate: the file may belong to the window that already holds the lock.
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(dir.join("lock"))
        .map_err(|error| format!("Loomis could not open its profile folder: {error}"))?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => {
            // It may be closed to the tray: whoever starts it again wants to see it.
            let url = args.open.as_deref().unwrap_or(links::FRONT);
            if links::leave(&dir, url).is_ok() {
                std::process::exit(0);
            }
            return Err(format!(
                "Loomis is already open with the \"{}\" profile. Switch to that window, or start \
                 another with --profile <name>.",
                args.profile
            ));
        }
        Err(std::fs::TryLockError::Error(error)) => {
            return Err(format!("Loomis could not lock its profile folder: {error}"));
        }
    }
    if let Some(url) = &args.open {
        links::leave(&dir, url)
            .map_err(|error| format!("Loomis could not write to its profile folder: {error}"))?;
    }
    // A saved address that no longer works gives way to the default: the sign-in screen, where
    // it can be changed, must always open.
    let saved = || paths::saved_server(&dir).filter(|server| Auth::new(server).is_ok());
    let server = args.server.clone().or_else(saved);
    let server = server.as_deref().unwrap_or(client::HOSTED_SERVER);
    let store = credential_store()?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .map_err(|error| format!("Loomis could not start: {error}"))?;
    let profile = Profile::new(
        args.profile.clone(),
        dir,
        server,
        store,
        runtime.handle().clone(),
    )?;
    Ok(Ready {
        profile,
        lock,
        runtime,
    })
}

/// Shown instead of the app when it cannot start.
struct Failure(SharedString);

impl Render for Failure {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme::palette(cx);
        let body = div()
            .flex_1()
            .flex()
            .flex_col()
            .gap_3()
            .p_6()
            .bg(p.canvas)
            .text_color(p.text)
            .text_size(px(13.))
            .font_family(theme::FONT)
            .child(theme::logo(px(32.)))
            .child(
                div()
                    .id("failure")
                    .role(Role::Alert)
                    .aria_label(self.0.clone())
                    .child(self.0.clone()),
            );
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(p.canvas)
            .text_color(p.text)
            .font_family(theme::FONT)
            .child(chrome::plain(window, &p))
            .child(body)
    }
}

/// Opens the one app window; `build` makes its root view.
fn open<V: Render>(
    cx: &mut gpui_kit::App,
    title: String,
    (width, height): (f32, f32),
    build: impl FnOnce(&mut Window, &mut gpui_kit::App) -> gpui_kit::Entity<V> + 'static,
) {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::centered(
            None,
            size(px(width), px(height)),
            cx,
        )),
        titlebar: Some(TitlebarOptions {
            title: Some(title.into()),
            appears_transparent: true,
            traffic_light_position: Some(chrome::lights()),
        }),
        // On a Mac the bar is ours to drag (chrome.rs), and its buttons answer at once.
        app_owns_titlebar_drag: true,
        // Below this the sidebar has no room left for the projects.
        window_min_size: Some(size(px(720.), px(520.))),
        ..WindowOptions::default()
    };
    open_window(options, cx, |window, cx| {
        window.on_window_should_close(cx, |window, cx| !tray::takes(window, cx));
        when_closed(window, cx, |cx| cx.quit());
        theme::follow(window, cx);
        build(window, cx)
    })
    .detach_and_log_err(cx);
}

/// Does `then` once `window` is closed. A call's card and its small window are windows too, and
/// Loomis goes on without them.
fn when_closed(window: &Window, cx: &App, then: impl Fn(&mut App) + 'static) {
    let id = window.window_handle().window_id();
    cx.on_window_closed(move |cx, closed| {
        if closed == id {
            then(cx);
        }
    })
    .detach();
}

#[expect(
    clippy::expect_used,
    reason = "startup: a bundled asset that fails to load is a broken build"
)]
fn main() {
    #[cfg(windows)]
    libraries::only_of_windows();
    // The uninstaller asks for this when a person also removes their data; no window opens.
    #[cfg(windows)]
    if std::env::args().nth(1).as_deref() == Some("--forget-sign-ins") {
        let forgotten = credential_store()
            .and_then(|store| client::forget_sign_ins(&store).map_err(|error| error.to_string()));
        std::process::exit(i32::from(forgotten.is_err()));
    }
    #[cfg(windows)]
    if let Some(asked) = setup::asked() {
        // The installer shows its own plain window when this one does not open.
        let Ok(asked) = asked else {
            std::process::exit(2);
        };
        application().with_assets(theme::Assets).run(|cx| {
            theme::init(cx);
            views::bind_keys(cx);
            theme::load_fonts(cx).expect("bundled font");
            setup::open(asked, cx);
        });
        return;
    }
    let ready = args().and_then(|args| prepare(&args).map(|ready| (args, ready)));
    // Held until the app quits: one window per profile.
    let (lock, ready) = match ready {
        Ok((args, ready)) => (Some(ready.lock), Ok((args, ready.profile, ready.runtime))),
        Err(message) => (None, Err(message)),
    };
    let app = application().with_assets(theme::Assets);
    #[cfg(target_os = "macos")]
    if let Ok((_, profile, _)) = &ready {
        let dir = profile.dir.clone();
        app.on_open_urls(move |urls| {
            // One that cannot be left is lost; the email still names its page.
            if let Some(url) = urls.first() {
                links::leave(&dir, url).ok();
            }
        });
    }
    app.run(move |cx| {
        theme::init(cx);
        views::bind_keys(cx);
        idle::start();
        tray::install(cx);
        #[cfg(windows)]
        front::quit_when_asked(cx);
        #[cfg(target_os = "macos")]
        app_menu::install(cx);
        theme::load_fonts(cx).expect("bundled font");
        match ready {
            Ok((args, profile, runtime)) => {
                if let Some(mode) = args.theme {
                    cx.set_global(theme::Forced(mode));
                }
                cx.set_global(Runtime(runtime));
                let title = if args.profile == DEFAULT_PROFILE {
                    "Loomis".to_owned()
                } else {
                    format!("Loomis ({})", args.profile)
                };
                open(cx, title, (1280., 800.), move |window, cx| {
                    cx.new(|cx| Start::new(profile, window, cx))
                });
            }
            Err(message) => open(cx, "Loomis".to_owned(), (520., 220.), move |_, cx| {
                cx.new(|_| Failure(message.into()))
            }),
        }
    });
    drop(lock);
}

#[cfg(test)]
mod tests;
