//! The abstract shapes a workspace can wear in place of a picture: one of twelve, in one of eight
//! colours.
use domain::{WORKSPACE_COLOURS, WORKSPACE_LOOKS, WorkspaceId, usual_look, workspace_look};
use gpui_kit::{
    App, Context, Div, EventEmitter, FocusHandle, KeyDownEvent, Role, SharedString, Stateful,
    Toggled, Window, actions, div, prelude::*, rgb, transparent_black,
};
use uuid::Uuid;

use super::{FocusNext, FocusPrevious};
use crate::{
    scale::px,
    theme,
    ui::{
        self, pictures,
        tokens::{self, PageColors},
    },
};

actions!(loomis, [SaveShape]);

const SHAPES: u8 = WORKSPACE_LOOKS / WORKSPACE_COLOURS;
/// In one row of the picker.
const ACROSS: u8 = 6;

/// Which look is chosen. Arrows move in each of the two groups.
pub(super) struct LookPick {
    pub(super) look: u8,
    pub(super) shapes: FocusHandle,
    pub(super) colours: FocusHandle,
}

impl LookPick {
    pub(super) fn new(look: u8, cx: &App) -> Self {
        Self {
            look: look % WORKSPACE_LOOKS,
            shapes: cx.focus_handle().tab_stop(true),
            colours: cx.focus_handle().tab_stop(true),
        }
    }

    pub(super) fn random(cx: &App) -> Self {
        Self::new(any_look(), cx)
    }

    /// Another one than now.
    pub(super) fn shuffle(&mut self) {
        let look = any_look();
        self.look = if look == self.look {
            (look + WORKSPACE_COLOURS + 1) % WORKSPACE_LOOKS
        } else {
            look
        };
    }

    const fn shape(&self) -> u8 {
        self.look / WORKSPACE_COLOURS
    }

    const fn colour(&self) -> u8 {
        self.look % WORKSPACE_COLOURS
    }

    const fn set(&mut self, shape: u8, colour: u8) {
        self.look = shape * WORKSPACE_COLOURS + colour;
    }

    pub(super) fn draw<V: 'static>(
        &self,
        page: &PageColors,
        mine: fn(&mut V) -> &mut Self,
        cx: &mut Context<V>,
    ) -> Div {
        let (shape, colour) = (self.shape(), self.colour());
        let shapes = (0..SHAPES).map(|at| {
            let look = at * WORKSPACE_COLOURS + colour;
            let label = format!("Shape {} of {SHAPES}", at + 1);
            choice(("shape", at, label), at == shape, 14., page)
                .p(px(4.))
                .child(pictures::look(look, 44., 12.))
                .on_click(cx.listener(move |this, _, _, cx| {
                    mine(this).set(at, colour);
                    cx.notify();
                }))
        });
        let colours = (0..WORKSPACE_COLOURS).map(|at| {
            let ground = workspace_look(at).map_or((0, 0), |look| look.ground);
            let label = format!("Colour {} of {WORKSPACE_COLOURS}", at + 1);
            choice(("colour", at, label), at == colour, 13., page)
                .rounded_full()
                .p(px(3.))
                .child(div().size(px(20.)).rounded_full().bg(rgb(ground.1)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    mine(this).set(shape, at);
                    cx.notify();
                }))
        });
        let shapes = group("look-shapes", "Shape", &self.shapes)
            .grid()
            .grid_cols(ACROSS.into())
            .gap(px(4.))
            .children(shapes)
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                if let Some(to) = moved(event, shape, SHAPES, ACROSS) {
                    mine(this).set(to, colour);
                    cx.stop_propagation();
                    cx.notify();
                }
            }));
        let colours = group("look-colours", "Colour", &self.colours)
            .flex()
            .gap(px(6.))
            .children(colours)
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                if let Some(to) = moved(event, colour, WORKSPACE_COLOURS, 1) {
                    mine(this).set(shape, to);
                    cx.stop_propagation();
                    cx.notify();
                }
            }));
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(shapes)
            .child(colours)
    }
}

fn any_look() -> u8 {
    usual_look(WorkspaceId::from_uuid(Uuid::now_v7()))
}

/// Where an arrow goes from `at`, round at the ends.
fn moved(event: &KeyDownEvent, at: u8, of: u8, down: u8) -> Option<u8> {
    let step = match event.keystroke.key.as_str() {
        "left" => of - 1,
        "right" => 1,
        "up" => of - down,
        "down" => down,
        _ => return None,
    };
    Some((at + step) % of)
}

fn group(id: &'static str, label: &'static str, focus: &FocusHandle) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .role(Role::RadioGroup)
        .aria_label(label)
        .track_focus(focus)
        .p(px(3.))
        .rounded(px(14.))
        .border_1()
        .border_color(transparent_black())
        .focus_visible(|group| group.border_color(tokens::FOCUS_RING))
}

fn choice(
    (kind, at, label): (&'static str, u8, String),
    on: bool,
    round: f32,
    page: &PageColors,
) -> Stateful<Div> {
    let (hov, ring) = (page.hov, page.acc_fill);
    let id = SharedString::from(format!("{kind}-{at}"));
    let selector = id.to_string();
    div()
        .id(id)
        .debug_selector(move || selector)
        .role(Role::RadioButton)
        .aria_label(label)
        .aria_toggled(Toggled::from(on))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(round))
        .border(px(2.))
        .border_color(transparent_black())
        .cursor_pointer()
        .active(|choice| choice.opacity(tokens::PRESSED))
        .map(|choice| {
            if on {
                choice.border_color(ring)
            } else {
                choice.hover(move |choice| choice.bg(hov))
            }
        })
}

/// The look that was chosen in the dialog.
pub(super) struct Chosen(pub(super) u8);

/// Settings' dialog for the open workspace's shape.
pub(super) struct Shapes {
    look: LookPick,
    cancel: FocusHandle,
    save: FocusHandle,
    busy: bool,
    error: Option<SharedString>,
}

impl EventEmitter<Chosen> for Shapes {}

impl Shapes {
    pub(super) fn new(look: u8, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let look = LookPick::new(look, cx);
        look.shapes.focus(window, cx);
        Self {
            look,
            cancel: cx.focus_handle().tab_stop(true),
            save: cx.focus_handle().tab_stop(true),
            busy: false,
            error: None,
        }
    }

    /// It could not be saved.
    pub(super) fn failed(&mut self, why: SharedString, cx: &mut Context<Self>) {
        (self.busy, self.error) = (false, Some(why));
        cx.notify();
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        if !self.busy {
            (self.busy, self.error) = (true, None);
            cx.emit(Chosen(self.look.look));
            cx.notify();
        }
    }

    fn cycle(&self, step: usize, window: &mut Window, cx: &mut Context<Self>) {
        let look = &self.look;
        let stops = [&look.shapes, &look.colours, &self.cancel, &self.save];
        let at = (stops.iter().position(|stop| stop.is_focused(window))).unwrap_or_default();
        stops[(at + step) % stops.len()].focus(window, cx);
    }
}

impl Render for Shapes {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme::palette(cx);
        let page = tokens::page(p.mode);
        let save = if self.busy {
            "Saving\u{2026}"
        } else {
            "Save shape"
        };
        let footer = ui::dialog_footer(
            None,
            ui::cancel_button("cancel-shape", &self.cancel),
            ui::main_button("save-shape", save, &self.save)
                .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
        );
        let shown = div()
            .flex()
            .justify_center()
            .py(px(6.))
            .child(pictures::look(self.look.look, 88., 24.));
        ui::scrim(
            ui::dialog("shapes", "Workspace shape", 420., &p)
                .key_context("Shapes Input")
                .on_action(cx.listener(|this, _: &FocusNext, window, cx| this.cycle(1, window, cx)))
                .on_action(cx.listener(|this, _: &FocusPrevious, window, cx| {
                    this.cycle(3, window, cx);
                }))
                .on_action(cx.listener(|this, _: &SaveShape, _, cx| this.submit(cx)))
                .child(shown)
                .child(self.look.draw(&page, |this: &mut Self| &mut this.look, cx))
                .when_some(self.error.clone(), |dialog, error| {
                    dialog.child(ui::field_error("shape-error", error, &p))
                })
                .child(footer),
        )
    }
}
