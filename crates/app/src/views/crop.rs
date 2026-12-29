//! Choosing which part of a picture to show: it is dragged and zoomed under a round or a square
//! window, and what the window shows is sent.
use std::{io::Cursor, path::Path, sync::Arc};

use gpui_kit::{
    AnyElement, App, Context, CursorStyle, Entity, EventEmitter, FocusHandle, Hsla, ImageSource,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PathPromptOptions,
    Pixels, Point, RenderImage, Rgba, Role, ScrollEvent, SharedString, Subscription, Task, Window,
    actions,
    component::slider::{Slider, SliderEvent, SliderState},
    div, hsla, img,
    prelude::*,
};
use image::{
    DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, RgbaImage,
    imageops::{self, FilterType},
};

use super::{FocusNext, FocusPrevious};
use crate::{
    icons::Icon,
    scale::px,
    theme,
    ui::{self, pictures, tokens},
};

actions!(loomis, [SaveCrop]);

pub(super) const CONTEXT: &str = "Crop Input";
/// The box the picture moves in, and the window in its middle that shows what is kept.
const STAGE: f32 = 320.;
const HOLE: f32 = 264.;
/// How far a picture is zoomed in, in percent of what just fills the window.
const CLOSEST: f32 = 400.;
/// How far a key moves the picture.
const NUDGE: f32 = 12.;
/// Larger than this it is shrunk first: enough for the closest zoom, and quick to move.
const SOURCE_SIDE: u32 = 2048;
/// How wide what is sent is.
const SENT_SIDE: u32 = 512;
/// The largest file worth opening, and what it may take unpacked.
const FILE_MAX_BYTES: u64 = 40 * 1024 * 1024;
const UNPACKED_MAX: u64 = 400 * 1024 * 1024;

/// A picture that was opened to be cut.
pub(super) struct Opened {
    source: Arc<RgbaImage>,
    shown: Arc<RenderImage>,
}

impl Opened {
    pub(super) fn of(picture: RgbaImage) -> Self {
        Self {
            shown: pictures::drawn(picture.clone()),
            source: Arc::new(picture),
        }
    }

    pub(super) fn shown(&self) -> Arc<RenderImage> {
        Arc::clone(&self.shown)
    }

    /// All of it as a small file to send.
    pub(super) fn file(&self) -> Option<Vec<u8>> {
        let (wide, high) = self.source.dimensions();
        let part = f64::from(SENT_SIDE) / f64::from(wide.max(high));
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "at most as many pixels as before"
        )]
        let side = |side: u32| ((f64::from(side) * part.min(1.)) as u32).max(1);
        let small = imageops::resize(
            self.source.as_ref(),
            side(wide),
            side(high),
            FilterType::Triangle,
        );
        let mut file = Cursor::new(Vec::new());
        small.write_to(&mut file, ImageFormat::Png).ok()?;
        Some(file.into_inner())
    }
}

/// Asks for a picture file and opens it; `None` when none was chosen. The text says why it cannot
/// be used.
pub(super) fn pick(cx: &App) -> Task<Option<Result<Opened, &'static str>>> {
    let picked = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some("Choose".into()),
    });
    cx.background_executor().spawn(async move {
        let path = picked.await.ok()?.ok()??.into_iter().next()?;
        Some(open(&path).map(Opened::of))
    })
}

/// Opens the picture at `path`, upright.
fn open(path: &Path) -> Result<RgbaImage, &'static str> {
    const OTHER: &str = "Loomis cannot open that file as a picture. Use a PNG, JPEG or WebP.";
    let size = std::fs::metadata(path).map_err(|_| "That file cannot be read.")?;
    if size.len() > FILE_MAX_BYTES {
        return Err("That picture is larger than 40 MB. Choose a smaller one.");
    }
    let reader = ImageReader::open(path).map_err(|_| "That file cannot be read.")?;
    let mut reader = reader.with_guessed_format().map_err(|_| OTHER)?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(UNPACKED_MAX);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|_| OTHER)?;
    let turn = decoder.orientation().map_err(|_| OTHER)?;
    let mut picture = DynamicImage::from_decoder(decoder).map_err(|_| OTHER)?;
    picture.apply_orientation(turn);
    if picture.width() < 64 || picture.height() < 64 {
        return Err("That picture is too small. Choose one of 64 by 64 pixels or more.");
    }
    if picture.width().max(picture.height()) > SOURCE_SIDE {
        picture = picture.resize(SOURCE_SIDE, SOURCE_SIDE, FilterType::Triangle);
    }
    Ok(picture.into_rgba8())
}

/// Which square of a picture is kept.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Part {
    /// The picture's own size.
    size: (f32, f32),
    /// 1 when the square is as large as the picture allows.
    zoom: f32,
    /// Its middle, in the picture's pixels.
    middle: (f32, f32),
}

impl Part {
    fn of(size: (f32, f32)) -> Self {
        Self {
            size,
            zoom: 1.,
            middle: (size.0 / 2., size.1 / 2.),
        }
    }

    fn side(&self) -> f32 {
        self.size.0.min(self.size.1) / self.zoom
    }

    /// Design pixels for each of the picture's.
    fn scale(&self) -> f32 {
        HOLE / self.side()
    }

    fn zoom_to(&mut self, zoom: f32) {
        self.zoom = zoom.clamp(1., CLOSEST / 100.);
        self.keep_inside();
    }

    /// The picture went `by` design pixels with the hand.
    fn drag(&mut self, by: (f32, f32)) {
        let scale = self.scale();
        self.middle.0 -= by.0 / scale;
        self.middle.1 -= by.1 / scale;
        self.keep_inside();
    }

    fn keep_inside(&mut self) {
        let half = self.side() / 2.;
        self.middle.0 = self.middle.0.clamp(half, self.size.0 - half);
        self.middle.1 = self.middle.1.clamp(half, self.size.1 - half);
    }

    /// Its left and top edge and its side, in whole pixels of the picture.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "kept inside a picture of at most 2048 pixels"
    )]
    fn square(&self) -> (u32, u32, u32) {
        let half = self.side() / 2.;
        let from = |middle: f32| (middle - half).max(0.).round() as u32;
        (
            from(self.middle.0),
            from(self.middle.1),
            self.side().round() as u32,
        )
    }
}

/// What the picture is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum For {
    /// The person themself, shown round.
    Me,
    Workspace,
}

/// The part that was chosen, as a file to send.
pub(super) struct Cut(pub(super) Vec<u8>);

pub(super) struct Crop {
    whose: For,
    source: Arc<RgbaImage>,
    shown: Arc<RenderImage>,
    part: Part,
    zoom: Entity<SliderState>,
    /// Where the hand was last while it holds the picture.
    held: Option<Point<Pixels>>,
    stage: FocusHandle,
    cancel: FocusHandle,
    save: FocusHandle,
    busy: bool,
    error: Option<SharedString>,
    _zoomed: Subscription,
}

impl EventEmitter<Cut> for Crop {}

impl Crop {
    pub(super) fn new(
        whose: For,
        opened: Opened,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let zoom = cx.new(|_| {
            SliderState::new()
                .min(100.)
                .max(CLOSEST)
                .step(1.)
                .default_value(100.)
        });
        let zoomed = cx.subscribe(&zoom, |this, _, event: &SliderEvent, cx| {
            if let SliderEvent::Change(value) = event {
                this.part.zoom_to(value.end() / 100.);
                cx.notify();
            }
        });
        let stop = |cx: &mut Context<Self>| cx.focus_handle().tab_stop(true);
        let stage = stop(cx);
        stage.focus(window, cx);
        #[expect(clippy::cast_precision_loss, reason = "at most 2048 pixels")]
        let size = (opened.source.width() as f32, opened.source.height() as f32);
        Self {
            whose,
            shown: opened.shown,
            source: opened.source,
            part: Part::of(size),
            zoom,
            held: None,
            stage,
            cancel: stop(cx),
            save: stop(cx),
            busy: false,
            error: None,
            _zoomed: zoomed,
        }
    }

    /// It could not be sent.
    pub(super) fn failed(&mut self, why: SharedString, cx: &mut Context<Self>) {
        (self.busy, self.error) = (false, Some(why));
        cx.notify();
    }

    fn zoom_by(&mut self, factor: f32, window: &mut Window, cx: &mut Context<Self>) {
        self.part.zoom_to(self.part.zoom * factor);
        let percent = self.part.zoom * 100.;
        self.zoom
            .update(cx, |zoom, cx| zoom.set_value(percent, window, cx));
        cx.notify();
    }

    fn hold(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.stage.focus(window, cx);
        self.held = Some(event.position);
        cx.notify();
    }

    fn drag(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(from) = self.held else { return };
        if event.pressed_button != Some(MouseButton::Left) {
            // It was let go outside the window.
            self.held = None;
            return cx.notify();
        }
        let by = event.position - from;
        self.held = Some(event.position);
        self.part.drag((by.x / px(1.), by.y / px(1.)));
        cx.notify();
    }

    fn let_go(&mut self, cx: &mut Context<Self>) {
        if self.held.take().is_some() {
            cx.notify();
        }
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        (self.busy, self.error) = (true, None);
        cx.notify();
        let (source, square) = (Arc::clone(&self.source), self.part.square());
        let cutting = cx
            .background_executor()
            .spawn(async move { cut(&source, square) });
        cx.spawn(async move |this, cx| {
            let made = cutting.await;
            let _ = this.update(cx, |this, cx| match made {
                Some(file) => cx.emit(Cut(file)),
                None => this.failed("That picture could not be cut. Try another.".into(), cx),
            });
        })
        .detach();
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.stage.is_focused(window) {
            return;
        }
        match event.keystroke.key.as_str() {
            "left" => self.part.drag((NUDGE, 0.)),
            "right" => self.part.drag((-NUDGE, 0.)),
            "up" => self.part.drag((0., NUDGE)),
            "down" => self.part.drag((0., -NUDGE)),
            "+" | "=" => self.zoom_by(1.1, window, cx),
            "-" => self.zoom_by(1. / 1.1, window, cx),
            "enter" => self.submit(cx),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// Tab stays inside the dialog.
    fn cycle(&self, step: usize, window: &mut Window, cx: &mut Context<Self>) {
        let stops = [&self.stage, &self.cancel, &self.save];
        let at = (stops.iter().position(|stop| stop.is_focused(window))).unwrap_or_default();
        stops[(at + step) % stops.len()].focus(window, cx);
    }

    /// The picture under its window: outside it the picture is dimmed.
    fn stage(&self, popover: Rgba, cx: &mut Context<Self>) -> AnyElement {
        let (scale, middle) = (self.part.scale(), self.part.middle);
        let (left, top) = (
            middle.0.mul_add(-scale, STAGE / 2.),
            middle.1.mul_add(-scale, STAGE / 2.),
        );
        let (wide, high) = (self.part.size.0 * scale, self.part.size.1 * scale);
        let picture = img(ImageSource::Render(Arc::clone(&self.shown)))
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(wide))
            .h(px(high));
        let round = match self.whose {
            For::Me => HOLE / 2.,
            For::Workspace => 58.,
        };
        // A frame so wide that it covers the corners: a border is the one thing drawn round a hole.
        let edge = STAGE / 2.;
        let shade = div()
            .absolute()
            .left(px((STAGE - HOLE) / 2. - edge))
            .top(px((STAGE - HOLE) / 2. - edge))
            .size(px(2.0_f32.mul_add(edge, HOLE)))
            .rounded(px(round + edge))
            .border(px(edge))
            .border_color(hsla(0., 0., 0.04, 0.62));
        let ring = div()
            .absolute()
            .left(px((STAGE - HOLE) / 2.))
            .top(px((STAGE - HOLE) / 2.))
            .size(px(HOLE))
            .rounded(px(round))
            .border(px(1.5))
            .border_color(Hsla {
                a: 0.9,
                ..gpui_kit::white()
            });
        let cursor = if self.held.is_some() {
            CursorStyle::ClosedHand
        } else {
            CursorStyle::OpenHand
        };
        div()
            .id("crop-stage")
            .debug_selector(|| "crop-stage".to_owned())
            .role(Role::Group)
            .aria_label("Your picture. The arrow keys move it, plus and minus zoom.")
            .track_focus(&self.stage)
            .relative()
            .size(px(STAGE))
            .overflow_hidden()
            .bg(gpui_kit::black())
            .cursor(cursor)
            .on_mouse_down(MouseButton::Left, cx.listener(Self::hold))
            .on_scroll(cx.listener(|this, event: &ScrollEvent, window, cx| {
                let by = event.delta.pixel_delta(px(20.)).y / px(1.);
                this.zoom_by((by * 0.0025).exp(), window, cx);
            }))
            .child(picture)
            .child(shade)
            .child(ring)
            // What is cut off is cut off square: this rounds the corners.
            .child(
                div()
                    .absolute()
                    .inset(px(-14.))
                    .rounded(px(28.))
                    .border(px(14.))
                    .border_color(popover),
            )
            .into_any_element()
    }
}

/// `square` of the picture as a PNG to send.
fn cut(source: &RgbaImage, (left, top, side): (u32, u32, u32)) -> Option<Vec<u8>> {
    let part = imageops::crop_imm(source, left, top, side, side).to_image();
    let part = if side > SENT_SIDE {
        imageops::resize(&part, SENT_SIDE, SENT_SIDE, FilterType::Lanczos3)
    } else {
        part
    };
    let mut file = Cursor::new(Vec::new());
    part.write_to(&mut file, ImageFormat::Png).ok()?;
    Some(file.into_inner())
}

impl Render for Crop {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme::palette(cx);
        let page = tokens::page(p.mode);
        let (title, save) = match self.whose {
            For::Me => ("Your picture", "Save picture"),
            For::Workspace => ("Workspace picture", "Save picture"),
        };
        let save = if self.busy { "Saving\u{2026}" } else { save };
        let footer = ui::dialog_footer(
            None,
            ui::cancel_button("cancel-crop", &self.cancel),
            ui::main_button("save-crop", save, &self.save)
                .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
        );
        let slider = Slider::new(&self.zoom)
            .accessibility_label("Zoom")
            .bg(page.acc_fill)
            .text_color(gpui_kit::white());
        let zoom = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(ui::icon(Icon::Minus, 13., page.mu))
            .child(div().flex_1().child(slider))
            .child(ui::icon(Icon::Plus, 13., page.mu));
        ui::scrim(
            ui::dialog("crop", title, STAGE + 40., &p)
                .key_context(CONTEXT)
                .on_action(cx.listener(|this, _: &FocusNext, window, cx| this.cycle(1, window, cx)))
                .on_action(cx.listener(|this, _: &FocusPrevious, window, cx| {
                    this.cycle(2, window, cx);
                }))
                .on_action(cx.listener(|this, _: &SaveCrop, _, cx| this.submit(cx)))
                .on_key_down(cx.listener(Self::key))
                .child(
                    div()
                        .mt(px(-8.))
                        .text_size(px(13.))
                        .text_color(page.mu)
                        .child("Drag to move it, scroll to zoom."),
                )
                .child(self.stage(p.popover, cx))
                .child(zoom)
                .when_some(self.error.clone(), |dialog, error| {
                    dialog.child(ui::field_error("crop-error", error, &p))
                })
                .child(footer),
        )
        // The hand may leave the picture while it holds it.
        .on_mouse_move(cx.listener(|this, event, _, cx| this.drag(event, cx)))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|this, _: &MouseUpEvent, _, cx| this.let_go(cx)),
        )
    }
}

#[cfg(test)]
mod tests;
