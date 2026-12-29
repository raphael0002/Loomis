//! Loomis in the Windows tray, where it stays while its window is closed, and your running timer
//! there or in a Mac's menu bar. Only `main` installs it, so tests and other platforms never touch
//! the shell.
use gpui_kit::{AnyWindowHandle, App, WeakEntity, Window};

use crate::{front, views::Workspace};

/// What the running timer says.
pub(crate) struct Running {
    /// The task's key and the time so far: all a menu bar has room for.
    #[cfg(target_os = "macos")]
    pub(crate) brief: String,
    /// The same with the task's title.
    pub(crate) full: String,
}

#[cfg(any(windows, target_os = "macos"))]
mod system {
    use std::sync::Arc;

    use gpui_kit::{AnyWindowHandle, App, Global, WeakEntity};
    #[cfg(windows)]
    use tray_icon::Icon;
    use tray_icon::{
        MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
        menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
    };

    use super::Running;
    use crate::{front, views::Workspace};

    const STOP: &str = "stop-timer";
    const OPEN: &str = "open-loomis";
    const QUIT: &str = "quit-loomis";
    /// Windows cuts tray tooltips at 127 characters.
    const TOOLTIP_MAX: usize = 120;
    /// `build.rs` embeds `assets/app.ico` as group icon 1.
    #[cfg(windows)]
    const ICON_RESOURCE: u16 = 1;

    enum Press {
        Open,
        Stop,
        Quit,
    }

    struct Shown {
        icon: TrayIcon,
        stop: MenuItem,
    }

    struct Tray {
        shown: Option<Shown>,
        /// The workspace and window the menu acts on.
        target: Option<(WeakEntity<Workspace>, AnyWindowHandle)>,
    }

    impl Global for Tray {}

    pub(super) fn install(cx: &mut App) {
        let (sender, mut presses) = tokio::sync::mpsc::unbounded_channel::<Press>();
        let clicks = sender.clone();
        // Both run inside the tray window's message handler on the UI thread: just hand it over.
        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            let press = match event.id.as_ref() {
                STOP => Press::Stop,
                OPEN => Press::Open,
                QUIT => Press::Quit,
                _ => return,
            };
            let _ = sender.send(press);
        })));
        if cfg!(windows) {
            TrayIconEvent::set_event_handler(Some(move |event| {
                if let TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } = event
                {
                    let _ = clicks.send(Press::Open);
                }
            }));
        }
        cx.set_global(Tray {
            shown: None,
            target: None,
        });
        cx.spawn(async move |cx| {
            while let Some(press) = presses.recv().await {
                cx.update(|cx| pressed(&press, cx));
            }
        })
        .detach();
    }

    fn pressed(press: &Press, cx: &mut App) {
        let Some((workspace, window)) = cx.try_global::<Tray>().and_then(|t| t.target.clone())
        else {
            return;
        };
        // The window may have closed meanwhile; nothing to act on then.
        match press {
            Press::Stop => {
                let _ = workspace.update(cx, Workspace::stop_running_timer);
            }
            Press::Open => {
                let _ = window.update(cx, |_, window, cx| front::bring(window, cx));
            }
            Press::Quit => cx.quit(),
        }
    }

    pub(super) fn show(
        running: Option<&Running>,
        workspace: WeakEntity<Workspace>,
        window: AnyWindowHandle,
        cx: &mut App,
    ) -> Result<(), String> {
        if !cx.has_global::<Tray>() {
            return Ok(());
        }
        let shown = change(cx.global_mut::<Tray>(), running, (workspace, window));
        // A shell that refuses once will refuse again: report it once, stop trying.
        if shown.is_err() {
            cx.remove_global::<Tray>();
        }
        shown
    }

    fn change(
        tray: &mut Tray,
        running: Option<&Running>,
        target: (WeakEntity<Workspace>, AnyWindowHandle),
    ) -> Result<(), String> {
        tray.target = Some(target);
        // A Mac keeps a closed app in its Dock: its menu bar is for the timer alone.
        if cfg!(target_os = "macos") && running.is_none() {
            tray.shown = None;
            return Ok(());
        }
        let new = tray.shown.is_none();
        if new {
            tray.shown = Some(build().map_err(|error| error.to_string())?);
        }
        let Some(shown) = &tray.shown else {
            return Ok(());
        };
        shown.stop.set_enabled(running.is_some());
        #[cfg(target_os = "macos")]
        shown
            .icon
            .set_title(running.map(|running| running.brief.as_str()));
        let text = running.map_or("Loomis", |running| &running.full);
        let tooltip: String = text.chars().take(TOOLTIP_MAX).collect();
        // A new icon that takes no text was refused. One that stands may meet a busy Explorer: it
        // stays, as the way back to a closed window, and the next minute sets the text again.
        match shown.icon.set_tooltip(Some(tooltip)) {
            Err(error) if new => Err(error.to_string()),
            _ => Ok(()),
        }
    }

    /// `workspace` is closed: someone signed out, or opened another one.
    pub(super) fn forget(workspace: &WeakEntity<Workspace>, cx: &mut App) {
        if cx.has_global::<Tray>() {
            let tray = cx.global_mut::<Tray>();
            if (tray.target.as_ref()).is_some_and(|(known, _)| known == workspace) {
                (tray.shown, tray.target) = (None, None);
            }
        }
    }

    /// The workspace that can go on without `window`, as the tray or the Dock leads back to it.
    pub(super) fn stands_for(window: AnyWindowHandle, cx: &App) -> Option<WeakEntity<Workspace>> {
        let tray = cx.try_global::<Tray>()?;
        let (workspace, its) = tray.target.as_ref()?;
        let leads_back = tray.shown.is_some() || cfg!(target_os = "macos");
        (leads_back && *its == window).then(|| workspace.clone())
    }

    fn build() -> Result<Shown, Box<dyn std::error::Error>> {
        let stop = MenuItem::with_id(STOP, "Stop timer", false, None);
        let menu = Menu::with_items(&[
            &MenuItem::with_id(OPEN, "Open Loomis", true, None),
            &stop,
            &PredefinedMenuItem::separator(),
            &MenuItem::with_id(QUIT, "Quit Loomis", true, None),
        ])?;
        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(cfg!(target_os = "macos"));
        #[cfg(windows)]
        let tray = tray.with_icon(Icon::from_resource(ICON_RESOURCE, None)?);
        let icon = tray.build()?;
        Ok(Shown { icon, stop })
    }
}

/// Sets up the tray for this run of the app; a no-op where there is none.
pub(crate) fn install(cx: &mut App) {
    #[cfg(any(windows, target_os = "macos"))]
    system::install(cx);
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = cx;
}

/// Shows Loomis there for `workspace`, with what the timer says while one runs. Does nothing
/// unless `install` ran.
pub(crate) fn show(
    running: Option<&Running>,
    workspace: WeakEntity<Workspace>,
    window: AnyWindowHandle,
    cx: &mut App,
) -> Result<(), String> {
    #[cfg(any(windows, target_os = "macos"))]
    return system::show(running, workspace, window, cx);
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = (running, workspace, window, cx);
        Ok(())
    }
}

pub(crate) fn forget(workspace: &WeakEntity<Workspace>, cx: &mut App) {
    #[cfg(any(windows, target_os = "macos"))]
    system::forget(workspace, cx);
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = (workspace, cx);
}

/// Someone closes `window`: puts it away if Loomis goes on without it, and says so.
pub(crate) fn takes(window: &mut Window, cx: &mut App) -> bool {
    #[cfg(any(windows, target_os = "macos"))]
    let workspace = system::stands_for(window.window_handle(), cx);
    #[cfg(not(any(windows, target_os = "macos")))]
    let workspace: Option<WeakEntity<Workspace>> = None;
    // The workspace may be closing at this moment.
    let stays = workspace.as_ref().is_some_and(|workspace| {
        workspace
            .update(cx, |this, cx| this.closed(window, cx))
            .unwrap_or(false)
    });
    if stays {
        let in_call = workspace.is_some_and(|this| {
            this.read_with(cx, |this, _| this.call_is_unseen())
                .unwrap_or(false)
        });
        front::put_away(window, in_call, cx);
    }
    stays
}
