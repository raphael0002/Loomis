use super::*;

#[test]
fn the_menu_bar_has_the_standard_menus_in_apples_order() {
    let menus = menus();
    let names: Vec<_> = menus.iter().map(|menu| menu.name.to_string()).collect();
    assert_eq!(names, ["Loomis", "File", "Edit", "View", "Window"]);
    let last = menus[0].items.last();
    assert!(matches!(last, Some(MenuItem::Action { name, .. }) if name == "Quit Loomis"));
}

struct Empty;

impl gpui_kit::Render for Empty {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        gpui_kit::Empty
    }
}

/// A Mac tries the menu bar before a text field gets the key: a bare C would open a new task in
/// the middle of a word.
#[gpui::test]
fn no_menu_command_answers_to_a_bare_letter(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        crate::views::bind_keys(cx);
        install(cx);
        let bindings = cx.key_bindings();
        let bindings = bindings.borrow();
        for item in menus().iter().flat_map(|menu| &menu.items) {
            let MenuItem::Action { name, action, .. } = item else {
                continue;
            };
            // The first is the one the system puts in the menu.
            if let Some(binding) = bindings.bindings_for_action(action.as_ref()).next() {
                let first = &binding.keystrokes()[0];
                assert!(first.modifiers().modified(), "{name} has a bare key");
            }
        }
    });
}

#[gpui::test]
fn close_window_closes_the_window_in_front(cx: &mut gpui::TestAppContext) {
    cx.update(install);
    let window = cx.open_window(
        gpui_kit::size(gpui_kit::px(100.), gpui_kit::px(100.)),
        |_, _| Empty,
    );
    window
        .update(cx, |_, window, _| window.activate_window())
        .unwrap();
    cx.run_until_parked();
    cx.dispatch_action(window.into(), CloseWindow);
    cx.run_until_parked();
    assert_eq!(cx.windows().len(), 0);
}
