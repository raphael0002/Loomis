//! The preview screen, one for tasks, chat and documents: a picture to zoom and move, the pages of
//! a PDF below each other, a text, or a large card for what has no preview; the other files as a
//! strip under it, and what is known about the file beside it.
use std::{
    cell::Cell,
    collections::HashMap,
    rc::Rc,
    time::{Duration, Instant},
};

use client::{FileError, FilePart, Seen};
use domain::{AttachmentId, ChannelId, CopySize, FileKind, IssueId, PICTURE_PIXELS_MAX, ProjectId};
use gpui_kit::{
    Bounds, Div, FocusHandle, Pixels, Point, RenderImage, ScrollEvent, ScrollHandle, SharedString,
    Size, Stateful, Task, UniformListScrollHandle, Window, point, prelude::*, size,
};
use protocol::{FileCopy, FileDetails, FileState};

use super::{Art, Home, Item, Missing, Workspace, art, at_point, text::Text, why};
use crate::{
    scale::px,
    views::{
        DeleteFile, FileDetailsKey, FileMenuKey, FitFile, NextFile, NextIssue, PageDown, PageEnd,
        PageStart, PageUp, PreviousFile, PreviousIssue, SaveFile, ZoomFileIn, ZoomFileOut,
        history::Place, people::kit::Ends,
    },
};

mod draw;

pub(in crate::views) use draw::layer;

/// The key context of the preview. Being a dialog too, it keeps the page's single keys away.
pub(in crate::views) const CONTEXT: &str = "FilePreview";
pub(super) const KEYS: &str = "FilePreview SettingsDialog";
/// Room around the picture, and between two pages.
const EDGE: f32 = 24.;
const PAGE_GAP: f32 = 16.;
/// Zoom in parts of the picture's own size: one picture point to one point of the screen is 1.
const STEPS: [f32; 15] = [
    0.05, 0.1, 0.25, 0.33, 0.5, 0.67, 0.75, 1., 1.25, 1.5, 2., 3., 4., 6., 8.,
];
/// Originals larger than this, or with a longer side, are only shown as the large copy: graphics
/// cards draw nothing larger.
const DRAWN_MAX_BYTES: u64 = 50 * 1024 * 1024;
const DRAWN_MAX_SIDE: u32 = 8192;
/// Page pictures kept ready.
const PAGES_KEPT: usize = 12;

/// Which files one can step through.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::views) enum From {
    Task(IssueId),
    Project(ProjectId),
    /// The files of one message, or all of a conversation.
    Chat(Vec<Item>),
}

pub(in crate::views) struct Viewer {
    from: From,
    /// The open file as it was last known, and its place among the others.
    item: Item,
    at: usize,
    ends: Ends,
    /// The page it lies over.
    over: Over,
    /// What had the keyboard before.
    back: Option<FocusHandle>,
    /// Where the card is that it grows out of.
    card: Option<Bounds<Pixels>>,
    opened: Instant,
    /// Counts the files opened, so each comes in once.
    turn: u64,
    /// `None` shows all of it.
    zoom: Option<f32>,
    /// How far the picture was moved from the middle, in window pixels.
    pan: Point<Pixels>,
    grabbed: Option<Point<Pixels>>,
    stage: Rc<Cell<Bounds<Pixels>>>,
    details: bool,
    /// The pictures of the open file, by part.
    art: HashMap<Key, (u64, Art)>,
    drawn: u64,
    text: Option<Got>,
    /// The pages of a PDF, or the lines of a text.
    lines: UniformListScrollHandle,
    /// The open file's own size, in points of the screen, once it is known.
    own: Option<Size<f32>>,
    /// The page to show first, until it is known where it lies.
    first: Option<u32>,
    /// Asks for the details again while the server still prepares them.
    watch: Option<Task<()>>,
    asks: bool,
}

/// How far the keyboard moves the pages or lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Move {
    Up,
    Down,
    PageUp,
    PageDown,
    Start,
    End,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Key {
    Screen,
    Large,
    Whole,
    Page(u32, CopySize),
}

impl Key {
    fn part(self) -> FilePart {
        let copy = |size, page| {
            FilePart::Copy(FileCopy {
                size,
                square: false,
                page,
            })
        };
        match self {
            Self::Screen => copy(CopySize::Screen, None),
            Self::Large => copy(CopySize::Large, None),
            Self::Whole => FilePart::Whole,
            Self::Page(page, size) => copy(size, Some(page)),
        }
    }
}

enum Got {
    Coming(#[expect(dead_code, reason = "dropping it stops the fetching")] Task<()>),
    Here(Text),
    None(SharedString),
}

/// What the preview does once a file is gone.
pub(super) enum After {
    Stays,
    Shows(Item),
    Closes,
}

impl Viewer {
    pub(super) fn show_details(&mut self) {
        self.details = true;
    }

    /// Whether the details are due again.
    pub(super) fn asks_again(&self) -> bool {
        self.asks
    }

    /// Lets go of what could not be had, so it is asked for again.
    pub(super) fn retry(&mut self) {
        self.art
            .retain(|_, (_, art)| !matches!(art, Art::None(Missing::Now(_))));
        if matches!(self.text, Some(Got::None(_))) {
            self.text = None;
        }
    }

    /// Starts at `page`, from 1.
    pub(super) fn open_at(&mut self, page: u32) {
        self.first = page.checked_sub(1).filter(|page| *page > 0);
    }

    pub(super) const fn focus(&self) -> &FocusHandle {
        &self.ends.all
    }

    pub(super) fn is_over(&self, now: &Over) -> bool {
        self.over == *now
    }

    fn scroll(&self) -> ScrollHandle {
        self.lines.0.borrow().base_handle.clone()
    }

    /// The pictures go with the file they are of.
    fn clear(&mut self, cx: &mut gpui_kit::App) {
        for (_, (_, art)) in self.art.drain() {
            art.release(cx);
        }
        self.text = None;
        self.zoom = None;
        self.pan = Point::default();
        self.grabbed = None;
        self.watch = None;
        self.asks = false;
        self.lines = UniformListScrollHandle::new();
        self.own = None;
        self.turn += 1;
    }
}

/// What a preview lies over: a page, and the task, the documents or the conversation open on it.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Over {
    place: Place,
    task: Option<IssueId>,
    docs: bool,
    channel: Option<ChannelId>,
}

impl Over {
    pub(super) fn now(this: &Workspace) -> Self {
        Self {
            place: this.place(),
            task: this.panel.as_ref().map(|panel| panel.issue),
            docs: this.docs.is_some(),
            channel: this.channel_shown(),
        }
    }
}

/// The largest zoom at which all of `picture` fits in `room`, never above its own size. Both in
/// points of the screen.
fn fit(picture: Size<f32>, room: Size<f32>) -> f32 {
    if picture.width <= 0. || picture.height <= 0. {
        return 1.;
    }
    let most = (room.width / picture.width).min(room.height / picture.height);
    most.clamp(0.001, 1.)
}

/// The next step of the zoom from `now`, larger or smaller.
fn zoomed(now: f32, larger: bool) -> f32 {
    // A step that is as good as reached is not taken again.
    let next = if larger {
        STEPS.into_iter().find(|&step| step > now * 1.01)
    } else {
        STEPS.into_iter().rev().find(|&step| step < now * 0.99)
    };
    next.unwrap_or(if larger { now.max(STEPS[14]) } else { now })
}

/// Where the picture goes when it is zoomed from `old` to `new` and the point under `at`, seen from
/// the middle of the stage, stays where it is.
fn zoom_at(pan: Point<Pixels>, at: Point<Pixels>, (old, new): (f32, f32)) -> Point<Pixels> {
    let by = new / old.max(0.001);
    point(at.x - (at.x - pan.x) * by, at.y - (at.y - pan.y) * by)
}

/// Keeps a picture of `shown` size from being moved out of `room`.
fn hold(pan: Point<Pixels>, shown: Size<Pixels>, room: Size<Pixels>) -> Point<Pixels> {
    let most = |shown: Pixels, room: Pixels| ((shown - room) / 2.).max(Pixels::ZERO);
    let (x, y) = (
        most(shown.width, room.width),
        most(shown.height, room.height),
    );
    point(pan.x.clamp(-x, x), pan.y.clamp(-y, y))
}

/// The longest a copy's side can be, in its own points.
#[expect(clippy::cast_precision_loss, reason = "a few thousand at most")]
fn copy_side(size: CopySize) -> f32 {
    size.pixels() as f32
}

/// Which copy is sharp when the longer side takes `points` of the screen.
fn sharp(points: f32, item: &Item, about: Option<&FileDetails>) -> Key {
    if points <= copy_side(CopySize::Screen) {
        return Key::Screen;
    }
    let drawable = about.is_some_and(|about| {
        let (Some(width), Some(height)) = (about.width, about.height) else {
            return false;
        };
        u64::from(width) * u64::from(height) <= PICTURE_PIXELS_MAX
            && width.max(height) <= DRAWN_MAX_SIDE
    });
    // ponytail: these can hold thousands of pictures that GPUI would all keep in memory, so the
    // server's copy of the first stands for them; playing them needs a decoder with a budget.
    let moves = matches!(item.mime.as_str(), "image/gif" | "image/webp");
    if points <= copy_side(CopySize::Large)
        || moves
        || !drawable
        || item.size > DRAWN_MAX_BYTES
        || super::format_of(&item.mime).is_none()
    {
        Key::Large
    } else {
        Key::Whole
    }
}

#[expect(
    clippy::cast_precision_loss,
    reason = "a picture's sides are far below 2^24"
)]
fn points(width: u32, height: u32) -> Size<f32> {
    size(width as f32, height as f32)
}

impl Workspace {
    /// Opens the preview on `item`, with the other files of its task or project beside it.
    pub(in crate::views) fn preview(
        &mut self,
        item: &Item,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let from = match item.home {
            Home::Task(issue) => From::Task(issue),
            Home::Project(project) => From::Project(project),
            Home::Chat(_) => From::Chat(vec![item.clone()]),
        };
        self.preview_among(item, from, window, cx);
    }

    pub(in crate::views) fn preview_among(
        &mut self,
        item: &Item,
        from: From,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (card, back) = (super::pressed(window, cx), window.focused(cx));
        let old = self.files.viewer.take();
        let (back, details, turn) = match old {
            Some(mut old) => {
                old.clear(cx);
                (old.back.take(), old.details, old.turn)
            }
            None => (back, false, 0),
        };
        let ends = Ends::new(cx);
        ends.all.focus(window, cx);
        let viewer = Viewer {
            from,
            item: item.clone(),
            at: 0,
            over: Over::now(self),
            ends,
            back,
            card,
            opened: Instant::now(),
            turn,
            zoom: None,
            pan: Point::default(),
            grabbed: None,
            stage: Rc::default(),
            details,
            art: HashMap::new(),
            drawn: 0,
            text: None,
            lines: UniformListScrollHandle::new(),
            own: None,
            first: None,
            watch: None,
            asks: false,
        };
        self.files.viewer = Some(viewer);
        cx.notify();
    }

    /// True if the preview was open; what had the keyboard gets it back.
    pub(in crate::views) fn close_viewer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(mut viewer) = self.files.viewer.take() else {
            return false;
        };
        viewer.clear(cx);
        match viewer.back {
            Some(back) => back.focus(window, cx),
            None => self.focus.focus(window, cx),
        }
        cx.notify();
        true
    }

    /// Lets the preview go when what it lies over does; the keyboard is with the new page.
    pub(super) fn drop_viewer(&mut self, cx: &mut gpui_kit::App) {
        if let Some(mut viewer) = self.files.viewer.take() {
            viewer.clear(cx);
        }
    }

    /// The files one can step through, as they are now.
    fn viewer_files(&self) -> Vec<Item> {
        match self.files.viewer.as_ref().map(|viewer| &viewer.from) {
            Some(From::Task(issue)) => self.task_files(*issue),
            Some(From::Project(project)) => {
                let model = self.engine.model();
                let files = model.documents(*project).into_iter();
                files.map(Item::stored).collect()
            }
            Some(From::Chat(files)) => {
                let model = self.engine.model();
                let there = |item: &&Item| match item.home {
                    Home::Chat(on) => model.message(on).is_some_and(|message| !message.deleted),
                    _ => true,
                };
                files.iter().filter(there).cloned().collect()
            }
            None => Vec::new(),
        }
    }

    /// The file to show once `gone` is not there any more, when that one is open.
    pub(super) fn viewer_after(&self, gone: AttachmentId) -> After {
        let open = self.files.viewer.as_ref();
        if open.is_none_or(|open| open.item.id != gone) {
            return After::Stays;
        }
        let files = self.viewer_files();
        let Some(at) = files.iter().position(|item| item.id == gone) else {
            return After::Stays;
        };
        let next = files.get(at + 1);
        let before = at.checked_sub(1).and_then(|at| files.get(at));
        next.or(before).cloned().map_or(After::Closes, After::Shows)
    }

    /// Goes on to `next`, as `viewer_after` found it; closes when there is none.
    pub(super) fn leave_viewer_file(
        &mut self,
        next: After,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match next {
            After::Shows(next) => self.show_file(next, cx),
            After::Closes => {
                self.close_viewer(window, cx);
            }
            After::Stays => {}
        }
    }

    fn show_file(&mut self, item: Item, cx: &mut Context<Self>) {
        if let Some(viewer) = &mut self.files.viewer {
            viewer.clear(cx);
            viewer.card = None;
            viewer.first = None;
            viewer.item = item;
        }
        cx.notify();
    }

    /// The next file, or the one before.
    fn step_viewer(&mut self, forward: bool, cx: &mut Context<Self>) {
        let files = self.viewer_files();
        let Some(viewer) = &self.files.viewer else {
            return;
        };
        let here = files.iter().position(|item| item.id == viewer.item.id);
        let at = here.unwrap_or(viewer.at);
        let next = if forward {
            // The next one took the place of a file that is gone.
            at.checked_add(usize::from(here.is_some()))
        } else {
            at.checked_sub(1)
        };
        if let Some(next) = next.and_then(|at| files.get(at)) {
            self.show_file(next.clone(), cx);
        }
    }

    /// Fetches one picture of the open file, once.
    fn viewer_art(&mut self, key: Key, cx: &mut Context<Self>) {
        let Some(viewer) = &mut self.files.viewer else {
            return;
        };
        let drawn = viewer.drawn;
        if let Some((seen, _)) = viewer.art.get_mut(&key) {
            *seen = drawn;
            return;
        }
        let (id, turn) = (viewer.item.id, viewer.turn);
        let job = self.engine.file(id, key.part());
        let coming = cx.spawn(async move |this, cx| {
            let got = art(job.await);
            let _ = this.update(cx, |this, cx| {
                let viewer = this.files.viewer.as_mut();
                if let Some(viewer) = viewer.filter(|viewer| viewer.turn == turn) {
                    let drawn = viewer.drawn;
                    got.claim(cx);
                    viewer.art.insert(key, (drawn, got));
                    drop_far_pages(viewer, cx);
                    cx.notify();
                }
            });
        });
        viewer.art.insert(key, (drawn, Art::Coming(coming)));
    }

    /// The text of the open file, read into lines off the window's thread.
    fn viewer_text(&mut self, cx: &mut Context<Self>) {
        let Some(viewer) = &mut self.files.viewer else {
            return;
        };
        if viewer.text.is_some() {
            return;
        }
        let (id, turn, name) = (viewer.item.id, viewer.turn, viewer.item.name.clone());
        let (mime, size) = (viewer.item.mime.clone(), viewer.item.size);
        let job = self.engine.file(id, FilePart::Start);
        let coming = cx.spawn(async move |this, cx| {
            let got = match job.await {
                Some(Ok(Seen { bytes, .. })) => {
                    let read = move || Text::read(&name, &mime, &bytes, size);
                    Got::Here(cx.background_executor().spawn(async move { read() }).await)
                }
                Some(Err(FileError::NoPreview)) | None => {
                    Got::None("There is no preview of this file.".into())
                }
                Some(Err(error)) => Got::None(why(&error)),
            };
            let _ = this.update(cx, |this, cx| {
                let viewer = this.files.viewer.as_mut();
                if let Some(viewer) = viewer.filter(|viewer| viewer.turn == turn) {
                    viewer.text = Some(got);
                    cx.notify();
                }
            });
        });
        viewer.text = Some(Got::Coming(coming));
    }

    /// Asks for the details again in a moment, for as long as the server is not done with the file.
    fn watch_details(&mut self, cx: &mut Context<Self>) {
        let Some(viewer) = &mut self.files.viewer else {
            return;
        };
        let id = viewer.item.id;
        let waits = |about: &FileDetails| about.copies == FileState::Waiting;
        if !self.files.about(id).is_some_and(waits) {
            return;
        }
        let Some(viewer) = &mut self.files.viewer else {
            return;
        };
        if viewer.watch.is_some() {
            return;
        }
        viewer.watch = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(viewer) = &mut this.files.viewer {
                    viewer.asks = true;
                    viewer.watch = None;
                    this.know_about(id, cx);
                    if let Some(viewer) = &mut this.files.viewer {
                        viewer.asks = false;
                    }
                }
            });
        }));
    }

    /// The zoom that is shown now.
    fn viewer_zoom(&self, window: &Window) -> Option<f32> {
        let viewer = self.files.viewer.as_ref()?;
        if viewer.item.kind == FileKind::Text {
            return Some(viewer.zoom.unwrap_or(1.));
        }
        let own = viewer.own?;
        let fits = match viewer.item.kind {
            FileKind::Pdf => page_fit(own, viewer.stage.get().size, window),
            _ => fit(own, room(viewer.stage.get().size, window)),
        };
        Some(viewer.zoom.unwrap_or(fits))
    }

    /// Zooms one step, keeping the point under `at`, or the middle, where it is.
    fn zoom_viewer(
        &mut self,
        larger: bool,
        at: Option<Point<Pixels>>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(old) = self.viewer_zoom(window) else {
            return;
        };
        let new = zoomed(old, larger);
        self.zoom_to(old, new, at, window, cx);
    }

    fn zoom_to(
        &mut self,
        old: f32,
        new: f32,
        at: Option<Point<Pixels>>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(viewer) = &mut self.files.viewer else {
            return;
        };
        let new = if viewer.item.kind == FileKind::Text {
            new.clamp(0.75, 2.)
        } else {
            new
        };
        viewer.zoom = Some(new);
        match viewer.item.kind {
            FileKind::Picture => {
                let stage = viewer.stage.get();
                let at = at.map_or_else(Point::default, |at| at - stage.center());
                let pan = zoom_at(viewer.pan, at, (old, new));
                let shown = viewer.own.map(|own| shown(own, new, window));
                let shown = shown.unwrap_or_default();
                viewer.pan = hold(pan, shown, stage.size);
            }
            // The same page stays in view.
            FileKind::Pdf | FileKind::Text => {
                let scroll = viewer.scroll();
                let offset = scroll.offset();
                scroll.set_offset(point(offset.x, offset.y * (new / old.max(0.001))));
            }
            _ => {}
        }
        cx.notify();
    }

    /// Shows all of it, or its own size when all of it shows.
    fn fit_or_own(&mut self, at: Option<Point<Pixels>>, window: &Window, cx: &mut Context<Self>) {
        let zoomed = self
            .files
            .viewer
            .as_ref()
            .map(|viewer| viewer.zoom.is_some());
        match (zoomed, self.viewer_zoom(window)) {
            (Some(false), Some(old)) => self.zoom_to(old, 1., at, window, cx),
            _ => self.fit_viewer(cx),
        }
    }

    /// The wheel over a picture: the point under it stays where it is.
    fn wheel_zoom(&mut self, event: &ScrollEvent, window: &Window, cx: &mut Context<Self>) {
        let Some(old) = self.viewer_zoom(window) else {
            return;
        };
        let turned = f32::from(event.delta.pixel_delta(window.line_height()).y);
        let new = (old * (turned / 240.).exp()).clamp(STEPS[0].min(old), STEPS[14].max(old));
        self.zoom_to(old, new, Some(event.position), window, cx);
    }

    fn scroll_viewer(&mut self, by: Move, cx: &mut Context<Self>) {
        let Some(viewer) = &self.files.viewer else {
            return;
        };
        let (scroll, page) = (viewer.scroll(), viewer.stage.get().size.height * 0.9);
        let offset = scroll.offset();
        let most = scroll.max_offset().y;
        let down = match by {
            Move::Up => -offset.y - px(60.),
            Move::Down => -offset.y + px(60.),
            Move::PageUp => -offset.y - page,
            Move::PageDown => -offset.y + page,
            Move::Start => Pixels::ZERO,
            Move::End => most,
        };
        let down = down.min(most).max(Pixels::ZERO);
        scroll.set_offset(point(offset.x, -down));
        cx.notify();
    }

    /// Shows all of it again.
    fn fit_viewer(&mut self, cx: &mut Context<Self>) {
        if let Some(viewer) = &mut self.files.viewer {
            viewer.zoom = None;
            viewer.pan = Point::default();
            cx.notify();
        }
    }

    fn move_picture(&mut self, to: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        let Some(zoom) = self.viewer_zoom(window) else {
            return;
        };
        let Some(viewer) = &mut self.files.viewer else {
            return;
        };
        let shown = viewer.own.map(|own| shown(own, zoom, window));
        let shown = shown.unwrap_or_default();
        // Nothing was grabbed here: the press began elsewhere.
        if let Some(from) = viewer.grabbed {
            viewer.grabbed = Some(to);
            viewer.pan = hold(viewer.pan + (to - from), shown, viewer.stage.get().size);
            cx.notify();
        }
    }
}

/// Lets go of the pages that were not drawn for longest.
fn drop_far_pages(viewer: &mut Viewer, cx: &mut gpui_kit::App) {
    let here = |art: &Art| matches!(art, Art::Here(_));
    let pages = |key: &Key| matches!(key, Key::Page(..));
    let kept = viewer.art.iter();
    let mut seen: Vec<u64> = kept
        .filter(|(key, (_, art))| pages(key) && here(art))
        .map(|(_, (seen, _))| *seen)
        .collect();
    if seen.len() <= PAGES_KEPT {
        return;
    }
    seen.sort_unstable();
    let oldest = seen[seen.len() - PAGES_KEPT].min(viewer.drawn);
    viewer.art.retain(|key, (seen, art)| {
        let stays = !pages(key) || !here(art) || *seen >= oldest;
        if !stays {
            art.release(cx);
        }
        stays
    });
}

/// The stage without its edges, in points of the screen.
fn room(stage: Size<Pixels>, window: &Window) -> Size<f32> {
    let points = |side: Pixels| f32::from(side - px(EDGE * 2.)).max(1.) * window.scale_factor();
    size(points(stage.width), points(stage.height))
}

/// How a page of `own` size starts: as wide as reads well, within the stage.
fn page_fit(own: Size<f32>, stage: Size<Pixels>, window: &Window) -> f32 {
    let wide = f32::from(px(860.)) * window.scale_factor();
    let most = room(stage, window).width.min(wide);
    (most / own.width.max(1.)).max(0.001)
}

/// How large a picture is, in its own points.
pub(super) fn own_size(image: &RenderImage) -> Size<f32> {
    let side = |side: gpui_kit::DevicePixels| u32::try_from(side.0).unwrap_or(1);
    points(side(image.size(0).width), side(image.size(0).height))
}

/// A picture of `own` size at `zoom`, in window pixels.
fn shown(own: Size<f32>, zoom: f32, window: &Window) -> Size<Pixels> {
    let side = |points: f32| gpui_kit::px(points * zoom / window.scale_factor());
    size(side(own.width), side(own.height))
}

/// The keys of the preview.
pub(in crate::views) fn actions(root: Stateful<Div>, cx: &mut Context<Workspace>) -> Stateful<Div> {
    root.on_action(cx.listener(|this, _: &NextFile, _, cx| this.step_viewer(true, cx)))
        .on_action(cx.listener(|this, _: &PreviousFile, _, cx| this.step_viewer(false, cx)))
        .on_action(cx.listener(|this, _: &ZoomFileIn, window, cx| {
            this.zoom_viewer(true, None, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ZoomFileOut, window, cx| {
            this.zoom_viewer(false, None, window, cx);
        }))
        .on_action(cx.listener(|this, _: &FitFile, _, cx| this.fit_viewer(cx)))
        .on_action(cx.listener(|this, _: &FileDetailsKey, _, cx| {
            if let Some(viewer) = &mut this.files.viewer {
                viewer.details = !viewer.details;
                cx.notify();
            }
        }))
        .on_action(cx.listener(|this, _: &SaveFile, _, cx| {
            if let Some(item) = this.files.viewer.as_ref().map(|viewer| viewer.item.clone()) {
                Workspace::download(&item, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &DeleteFile, window, cx| {
            if let Some(item) = this.files.viewer.as_ref().map(|viewer| viewer.item.clone()) {
                this.trash_file(&item, window, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &FileMenuKey, window, cx| {
            if let Some(viewer) = &this.files.viewer {
                let (item, at) = (viewer.item.clone(), at_point(viewer.stage.get().center()));
                this.open_file_menu(&item, Some(at), window, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &NextIssue, _, cx| this.scroll_viewer(Move::Down, cx)))
        .on_action(cx.listener(|this, _: &PreviousIssue, _, cx| this.scroll_viewer(Move::Up, cx)))
        .on_action(cx.listener(|this, _: &PageDown, _, cx| this.scroll_viewer(Move::PageDown, cx)))
        .on_action(cx.listener(|this, _: &PageUp, _, cx| this.scroll_viewer(Move::PageUp, cx)))
        .on_action(cx.listener(|this, _: &PageStart, _, cx| this.scroll_viewer(Move::Start, cx)))
        .on_action(cx.listener(|this, _: &PageEnd, _, cx| this.scroll_viewer(Move::End, cx)))
}
