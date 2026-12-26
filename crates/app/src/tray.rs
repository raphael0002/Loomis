//! Your running timer in the Windows tray, where the tooltip names the task and the time so far,
//! or in a Mac's menu bar, which shows both. Its menu stops the timer or brings Loomis to the
//! front. Only `main` installs it, so tests and other platforms never touch the shell.
use gpui_kit::{AnyWindowHandle, App, WeakEntity};

use crate::views::Workspace;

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
        TrayIcon, TrayIconBuilder,
        menu::{Menu, MenuEvent, MenuId, MenuItem},
    };

    use super::Running;
    use crate::views::Workspace;

    const STOP: &str = "stop-timer";
    const OPEN: &str = "open-loomis";
    /// Windows cuts tray tooltips at 127 characters.
    const TOOLTIP_MAX: usize = 120;
    /// `build.rs` embeds `assets/app.ico` as group icon 1, and the tray's white-ink and
    /// near-black icons as 2 and 3: a dark taskbar needs light ink, and the other way round.
    #[cfg(windows)]
    const ICON_RESOURCE: u16 = 1;
    #[cfg(windows)]
    const TRAY_LIGHT: u16 = 2;
    #[cfg(windows)]
    const TRAY_DARK: u16 = 3;

    struct Tray {
        icon: Option<TrayIcon>,
        /// Which icon resource the tray holds now, to swap it with the theme.
        #[cfg(windows)]
        icon_id: u16,
        /// The workspace and window the menu acts on.
        target: Option<(WeakEntity<Workspace>, AnyWindowHandle)>,
    }

    impl Global for Tray {}

    pub(super) fn install(cx: &mut App) {
        let (sender, mut clicks) = tokio::sync::mpsc::unbounded_channel::<MenuId>();
        // Runs inside the tray window's message handler on the UI thread: just hand it over.
        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            let _ = sender.send(event.id);
        })));
        cx.set_global(Tray {
            icon: None,
            #[cfg(windows)]
            icon_id: ICON_RESOURCE,
            target: None,
        });
        cx.spawn(async move |cx| {
            while let Some(id) = clicks.recv().await {
                cx.update(|cx| clicked(&id, cx));
            }
        })
        .detach();
    }

    fn clicked(id: &MenuId, cx: &mut App) {
        let Some((workspace, window)) = cx.try_global::<Tray>().and_then(|t| t.target.clone())
        else {
            return;
        };
        // The window may have closed meanwhile; nothing to act on then.
        if id == STOP {
            let _ = workspace.update(cx, Workspace::stop_running_timer);
        } else if id == OPEN {
            let _ = window.update(cx, |_, window, _| window.activate_window());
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
        #[cfg(windows)]
        let wanted = wanted_icon(cx);
        let tray = cx.global_mut::<Tray>();
        let Some(running) = running else {
            tray.icon = None;
            tray.target = None;
            return Ok(());
        };
        tray.target = Some((workspace, window));
        if tray.icon.is_none() {
            match build() {
                Ok(icon) => {
                    tray.icon = Some(icon);
                    // As built: a second timer's icon must get the theme's ink again.
                    #[cfg(windows)]
                    {
                        tray.icon_id = ICON_RESOURCE;
                    }
                }
                // A shell that refuses the icon once will refuse it again: report it once, stop
                // trying.
                Err(error) => {
                    cx.remove_global::<Tray>();
                    return Err(error);
                }
            }
        }
        let Some(icon) = &tray.icon else {
            return Ok(());
        };
        #[cfg(windows)]
        if tray.icon_id != wanted
            && let Ok(image) = Icon::from_resource(wanted, None)
            && icon.set_icon(Some(image)).is_ok()
        {
            // A theme change swaps the icon; a shell that refuses keeps the old one.
            tray.icon_id = wanted;
        }
        #[cfg(target_os = "macos")]
        icon.set_title(Some(&running.brief));
        let tooltip: String = running.full.chars().take(TOOLTIP_MAX).collect();
        let shown = icon.set_tooltip(Some(tooltip)).map_err(|e| e.to_string());
        if shown.is_err() {
            cx.remove_global::<Tray>();
        }
        shown
    }

    /// The taskbar's theme is the app's: light taskbar, dark ink, and the other way round.
    #[cfg(windows)]
    fn wanted_icon(cx: &App) -> u16 {
        if crate::theme::palette(cx).mode == crate::theme::Mode::Light {
            TRAY_DARK
        } else {
            TRAY_LIGHT
        }
    }

    fn build() -> Result<TrayIcon, String> {
        let menu = Menu::with_items(&[
            &MenuItem::with_id(STOP, "Stop timer", true, None),
            &MenuItem::with_id(OPEN, "Open Loomis", true, None),
        ])
        .map_err(|e| e.to_string())?;
        let tray = TrayIconBuilder::new().with_menu(Box::new(menu));
        #[cfg(windows)]
        let tray =
            tray.with_icon(Icon::from_resource(ICON_RESOURCE, None).map_err(|e| e.to_string())?);
        tray.build().map_err(|e| e.to_string())
    }
}

/// Sets up the tray for this run of the app; a no-op where there is none.
pub(crate) fn install(cx: &mut App) {
    #[cfg(any(windows, target_os = "macos"))]
    system::install(cx);
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = cx;
}

/// Shows what the timer says while one runs, and removes it with `None`. Does
/// nothing unless `install` ran.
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
