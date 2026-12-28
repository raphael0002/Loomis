//! A Mac's menu bar: the standard menus, and Loomis' main commands with their shortcuts, which
//! the system reads from the key bindings.
use gpui_kit::{
    App, KeyBinding, Menu, MenuItem, OsAction, SystemMenuType, Window, actions,
    component::input::{Copy, Cut, Paste, Redo, SelectAll, Undo},
};

use crate::views::{
    CheckForUpdates, CreateIssue, CreateProject, OpenPalette, OpenPeople, ToggleSidebar,
    ToggleTheme, ZoomIn, ZoomOut, ZoomReset,
};

actions!(
    app_menu,
    [
        Settings,
        LookForUpdate,
        NewTask,
        Quit,
        HideLoomis,
        HideOthers,
        ShowAll,
        CloseWindow,
        Minimize,
        ZoomWindow,
        FullScreen
    ]
);

fn menus() -> Vec<Menu> {
    let item = MenuItem::separator;
    vec![
        Menu::new("Loomis").items([
            MenuItem::action("Check for Updates…", LookForUpdate),
            MenuItem::action("Settings…", Settings),
            item(),
            MenuItem::os_submenu("Services", SystemMenuType::Services),
            item(),
            MenuItem::action("Hide Loomis", HideLoomis),
            MenuItem::action("Hide Others", HideOthers),
            MenuItem::action("Show All", ShowAll),
            item(),
            MenuItem::action("Quit Loomis", Quit),
        ]),
        Menu::new("File").items([
            MenuItem::action("New Task", NewTask),
            MenuItem::action("New Project", CreateProject),
            item(),
            MenuItem::action("Close Window", CloseWindow),
        ]),
        Menu::new("Edit").items([
            MenuItem::os_action("Undo", Undo, OsAction::Undo),
            MenuItem::os_action("Redo", Redo, OsAction::Redo),
            item(),
            MenuItem::os_action("Cut", Cut, OsAction::Cut),
            MenuItem::os_action("Copy", Copy, OsAction::Copy),
            MenuItem::os_action("Paste", Paste, OsAction::Paste),
            MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
        ]),
        Menu::new("View").items([
            MenuItem::action("Search and Commands", OpenPalette),
            MenuItem::action("Show or Hide Sidebar", ToggleSidebar),
            MenuItem::action("Switch Light or Dark", ToggleTheme),
            item(),
            MenuItem::action("Actual Size", ZoomReset),
            MenuItem::action("Zoom In", ZoomIn),
            MenuItem::action("Zoom Out", ZoomOut),
            item(),
            MenuItem::action("Enter or Leave Full Screen", FullScreen),
        ]),
        Menu::new("Window").items([
            MenuItem::action("Minimize", Minimize),
            MenuItem::action("Zoom", ZoomWindow),
        ]),
    ]
}

pub(crate) fn install(cx: &mut App) {
    /// Does `act` to the window in front, when there is one, once it is done with the menu's
    /// command: until then it cannot be reached.
    fn front(cx: &mut App, act: fn(&mut Window, &mut App)) {
        cx.defer(move |cx| {
            if let Some(window) = cx.active_window() {
                // Closed meanwhile: nothing to act on.
                let _ = window.update(cx, |_, window, cx| act(window, cx));
            }
        });
    }
    // The menu bar gets a key before a text field does, so it must not show the bare C that
    // makes a task elsewhere, and Settings has the shortcut every Mac app gives it.
    cx.on_action(|_: &NewTask, cx| {
        front(cx, |window, cx| {
            window.dispatch_action(Box::new(CreateIssue), cx);
        });
    });
    cx.on_action(|_: &Settings, cx| {
        front(cx, |window, cx| {
            window.dispatch_action(Box::new(OpenPeople), cx);
        });
    });
    cx.on_action(|_: &LookForUpdate, cx| {
        front(cx, |window, cx| {
            window.dispatch_action(Box::new(CheckForUpdates), cx);
        });
    });
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &HideLoomis, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.on_action(|_: &CloseWindow, cx| {
        front(cx, |window, cx| {
            if !crate::tray::takes(window, cx) {
                window.remove_window();
            }
        });
    });
    cx.on_action(|_: &Minimize, cx| front(cx, |window, _| window.minimize_window()));
    cx.on_action(|_: &ZoomWindow, cx| front(cx, |window, _| window.zoom_window()));
    cx.on_action(|_: &FullScreen, cx| front(cx, |window, _| window.toggle_fullscreen()));
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-h", HideLoomis, None),
        KeyBinding::new("cmd-alt-h", HideOthers, None),
        KeyBinding::new("cmd-w", CloseWindow, None),
        KeyBinding::new("cmd-m", Minimize, None),
        KeyBinding::new("ctrl-cmd-f", FullScreen, None),
        KeyBinding::new("cmd-,", Settings, None),
        KeyBinding::new("cmd-n", NewTask, None),
    ]);
    cx.set_menus(menus());
}

#[cfg(test)]
mod tests;
