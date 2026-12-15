//! The Windows tray icon while your timer runs: its tooltip names the issue and the time so
//! far, and its menu stops the timer or brings Loomis to the front. Only `main` installs it,
//! so tests and other platforms never touch the shell.
use gpui_kit::{AnyWindowHandle, App, WeakEntity};

use crate::views::Workspace;

#[cfg(windows)]
mod windows {
    use std::sync::Arc;

    use gpui_kit::{AnyWindowHandle, App, Global, WeakEntity};
    use tray_icon::{
        Icon, TrayIcon, TrayIconBuilder,
        menu::{Menu, MenuEvent, MenuId, MenuItem},
    };

    use crate::views::Workspace;

    const STOP: &str = "stop-timer";
    const OPEN: &str = "open-loomis";
    /// Windows cuts tray tooltips at 127 characters.
    const TOOLTIP_MAX: usize = 120;
    /// `build.rs` embeds `assets/app.ico` as group icon 1, and the tray's white-ink and
    /// near-black icons as 2 and 3: a dark taskbar needs light ink, and the other way round.
    const ICON_RESOURCE: u16 = 1;
    const TRAY_LIGHT: u16 = 2;
    const TRAY_DARK: u16 = 3;

    struct Tray {
        icon: Option<TrayIcon>,
        /// Which icon resource the tray holds now, to swap it with the theme.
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
        tooltip: Option<String>,
        workspace: WeakEntity<Workspace>,
        window: AnyWindowHandle,
        cx: &mut App,
    ) -> Result<(), String> {
        if !cx.has_global::<Tray>() {
            return Ok(());
        }
        // The taskbar's theme is the app's: light taskbar, dark ink, and the other way round.
        let wanted = if crate::theme::palette(cx).mode == crate::theme::Mode::Light {
            TRAY_DARK
        } else {
            TRAY_LIGHT
        };
        let tray = cx.global_mut::<Tray>();
        let Some(tooltip) = tooltip else {
            tray.icon = None;
            tray.target = None;
            return Ok(());
        };
        let tooltip: String = tooltip.chars().take(TOOLTIP_MAX).collect();
        tray.target = Some((workspace, window));
        let shown = match &tray.icon {
            Some(icon) => {
                // A theme change swaps the icon; a shell that refuses keeps the old one.
                if tray.icon_id != wanted
                    && let Ok(image) = Icon::from_resource(wanted, None)
                    && icon.set_icon(Some(image)).is_ok()
                {
                    tray.icon_id = wanted;
                }
                icon.set_tooltip(Some(tooltip)).map_err(|e| e.to_string())
            }
            None => build(tooltip, wanted).map(|icon| {
                tray.icon = Some(icon);
                tray.icon_id = wanted;
            }),
        };
        // A shell that refuses the icon once will refuse it again: report it once, stop trying.
        if shown.is_err() {
            cx.remove_global::<Tray>();
        }
        shown
    }

    fn build(tooltip: String, icon_id: u16) -> Result<TrayIcon, String> {
        let menu = Menu::with_items(&[
            &MenuItem::with_id(STOP, "Stop timer", true, None),
            &MenuItem::with_id(OPEN, "Open Loomis", true, None),
        ])
        .map_err(|e| e.to_string())?;
        // The app icon if a tray variant cannot be loaded: the tray still shows.
        let image = Icon::from_resource(icon_id, None)
            .or_else(|_| Icon::from_resource(ICON_RESOURCE, None))
            .map_err(|e| e.to_string())?;
        TrayIconBuilder::new()
            .with_icon(image)
            .with_tooltip(tooltip)
            .with_menu(Box::new(menu))
            .build()
            .map_err(|e| e.to_string())
    }
}

/// Sets up the tray for this run of the app; a no-op off Windows.
pub(crate) fn install(cx: &mut App) {
    #[cfg(windows)]
    windows::install(cx);
    #[cfg(not(windows))]
    let _ = cx;
}

/// Shows the tray icon with `tooltip` while a timer runs, and removes it with `None`. Does
/// nothing unless `install` ran.
pub(crate) fn show(
    tooltip: Option<String>,
    workspace: WeakEntity<Workspace>,
    window: AnyWindowHandle,
    cx: &mut App,
) -> Result<(), String> {
    #[cfg(windows)]
    return windows::show(tooltip, workspace, window, cx);
    #[cfg(not(windows))]
    {
        let _ = (tooltip, workspace, window, cx);
        Ok(())
    }
}
