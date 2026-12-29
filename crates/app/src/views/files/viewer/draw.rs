//! How the preview looks.
use crate::ui::Clickable as _;
use std::{sync::Arc, time::Duration};

use domain::{AttachmentId, CopySize, FileKind};
use gpui_kit::{
    Animation, AnimationExt, AnyElement, Bounds, BoxShadow, ClickEvent, CursorStyle, Div,
    FontWeight, ImageSource, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit,
    Pixels, RenderImage, Role, ScrollEvent, SharedString, Stateful, Window, div, img, point,
    prelude::*, size, transparent_black, white,
};
use protocol::{FileDetails, FileState};

use super::{
    Art, EDGE, Got, Item, KEYS, Key, Missing, PAGE_GAP, Viewer, Workspace, actions, copy_side,
    hold, own_size, page_fit, points, sharp, shown,
};
use crate::{
    icons::Icon,
    motion,
    scale::px,
    spots,
    theme::{self, Palette},
    ui::{
        self,
        tokens::{self, PageColors},
    },
    views::{
        FocusNext, FocusPrevious,
        chat::file_tile,
        files::card,
        people::kit::{self, stay_inside},
        planning::{clock_at, date_text, day_at, size_text, today},
        title_bar,
    },
};

/// How long a picture grows out of its card.
const GROW: Duration = Duration::from_millis(180);
/// The bar at the top, the strip of the other files and the panel at the side, in design pixels.
const BAR: f32 = 52.;
const STRIP: f32 = 72.;
const SIDE: f32 = 280.;
/// What the arrows at the sides take of the stage.
const NAV: f32 = 62.;
const THUMB: f32 = 48.;
const THUMB_GAP: f32 = 8.;

/// The preview, when it is open, under the title bar.
pub(in crate::views) fn layer(
    this: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let files = this.viewer_files();
    let viewer = this.files.viewer.as_mut()?;
    viewer.drawn += 1;
    let found = files.iter().position(|item| item.id == viewer.item.id);
    if let Some(at) = found {
        // Its name may have changed.
        (viewer.at, viewer.item) = (at, files[at].clone());
    }
    let (view, top) = (window.viewport_size(), px(title_bar::HEIGHT + BAR));
    let side = if viewer.details { px(SIDE) } else { px(0.) };
    let strip = if files.len() > 1 { px(STRIP) } else { px(0.) };
    let stage = Bounds::new(
        point(px(0.), top),
        size(view.width - side, view.height - top - strip),
    );
    viewer.stage.set(stage);
    let (item, at, id) = (viewer.item.clone(), viewer.at, viewer.item.id);
    let (all, first, last) = (
        viewer.ends.all.clone(),
        viewer.ends.first.clone(),
        viewer.ends.last.clone(),
    );
    let open = viewer.details;
    this.know_about(id, cx);
    this.watch_details(cx);
    let p = theme::palette(cx);
    let page = tokens::page(p.mode);
    let shown = if found.is_some() {
        body(this, &item, &p, window, cx)
    } else {
        // Whoever deleted it, or took the access away, did so while it was open.
        let line = "It was deleted, or you may no longer see it.";
        message(&item, "This file is not here any more", line, &page).into_any_element()
    };
    let count = if found.is_some() { files.len() } else { 0 };
    let header = header(this, (&item, at, count), &p, window, cx);
    let nav = nav(at, found.is_some(), files.len(), &page, cx);
    let middle = div().flex_1().min_w_0().flex().flex_col().child(
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .bg(page.soft)
            .child(shown)
            .children(nav.into_iter().flatten()),
    );
    let strip =
        (files.len() > 1).then(|| thumbs(this, &files, (at, found), stage.size.width, &page, cx));
    let details = open.then(|| details(this, &item, &page));
    let close = tool("file-close", "Close, Esc", Icon::X, &page)
        .track_focus(&last)
        .absolute()
        .top(px(9.))
        .right(px(12.))
        .on_click(cx.listener(|this, _, window, cx| {
            this.close_viewer(window, cx);
        }));
    let (forward, back) = ((all.clone(), first), (all.clone(), last));
    let root = div()
        .id("file-preview")
        .debug_selector(|| "file-preview".to_owned())
        .key_context(KEYS)
        .role(Role::Dialog)
        .aria_label(place(&item, at, count))
        .track_focus(&all)
        .occlude()
        .on_action(cx.listener(move |_, _: &FocusNext, window, cx| {
            window.focus_next(cx);
            stay_inside(&forward, window, cx);
        }))
        .on_action(cx.listener(move |_, _: &FocusPrevious, window, cx| {
            window.focus_prev(cx);
            stay_inside(&back, window, cx);
        }))
        .size_full()
        .flex()
        .flex_col()
        .bg(page.bg)
        .text_color(page.tx)
        .child(header)
        .child(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .child(middle.children(strip))
                .children(details),
        )
        .child(close);
    let root = actions(root, cx);
    Some(
        div()
            .absolute()
            .top(px(title_bar::HEIGHT))
            .left_0()
            .right_0()
            .bottom_0()
            .child(motion::overlay_in("file-preview-in", root))
            .into_any_element(),
    )
}

/// "error.png, 3 of 4".
fn place(item: &Item, at: usize, count: usize) -> String {
    if count > 1 {
        format!("{}, {} of {count}", item.name, at + 1)
    } else {
        item.name.to_string()
    }
}

/// A 34 px square button with an icon.
fn tool(
    id: &'static str,
    label: impl Into<SharedString>,
    icon: Icon,
    page: &PageColors,
) -> Stateful<Div> {
    round(id, label, page)
        .size(px(34.))
        .child(ui::icon(icon, 16., page.tx2))
}

fn round(id: &'static str, label: impl Into<SharedString>, page: &PageColors) -> Stateful<Div> {
    let hov = page.hov;
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .role(Role::Button)
        .aria_label(label)
        .tab_index(0)
        .flex_none()
        .h(px(34.))
        .rounded(px(9.))
        .border_1()
        .border_color(transparent_black())
        .flex()
        .items_center()
        .justify_center()
        .gap(px(7.))
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .clickable()
        .hover(move |button| button.bg(hov))
        .focus_visible(|button| button.border_color(tokens::FOCUS_RING))
}

/// Whether the open file is something to zoom.
fn zooms(viewer: &Viewer) -> bool {
    match viewer.item.kind {
        FileKind::Picture | FileKind::Pdf => viewer.own.is_some(),
        FileKind::Text => matches!(viewer.text, Some(Got::Here(_))),
        _ => false,
    }
}

fn header(
    this: &mut Workspace,
    (item, at, count): (&Item, usize, usize),
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let zoom = this.viewer_zoom(window);
    let Some(viewer) = &this.files.viewer else {
        return div();
    };
    let first = viewer.ends.first.clone();
    // None of it is for a file that is gone.
    let zoom = zoom.filter(|_| zooms(viewer) && count > 0);
    let open = viewer.details;
    let name = div()
        .min_w_0()
        .flex_1()
        .flex()
        .items_baseline()
        .gap(px(10.))
        .child(
            div()
                .id("file-preview-name")
                .role(Role::Heading)
                .aria_label(item.name.clone())
                .min_w_0()
                .truncate()
                .text_size(px(14.5))
                .font_weight(FontWeight::SEMIBOLD)
                .child(item.name.clone()),
        )
        .when(count > 1, |name| {
            name.child(
                div()
                    .flex_none()
                    .text_size(px(12.5))
                    .text_color(page.mu)
                    .child(format!("{} of {count}", at + 1)),
            )
        });
    let menu_of = item.clone();
    let saved = item.clone();
    let download = round("file-download", "Download", &page)
        .px(px(11.))
        .on_click(cx.listener(move |_, _, _, cx| Workspace::download(&saved, cx)))
        .child(ui::icon(Icon::Download, 15., page.tx2))
        .child("Download");
    let more = tool("file-preview-more", "More", Icon::More, &page)
        .relative()
        .child(spots::spot(None))
        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
            spots::click(event);
            this.open_file_menu(&menu_of, None, window, cx);
        }));
    let about = tool("file-details", "Details, I", Icon::About, &page)
        .aria_toggled(gpui_kit::Toggled::from(open))
        .when(open, |button| button.bg(page.hov))
        .on_click(cx.listener(|this, _, _, cx| {
            if let Some(viewer) = &mut this.files.viewer {
                viewer.details = !viewer.details;
                cx.notify();
            }
        }));
    let zooming = zoom.map(|zoom| zoom_tools(zoom, &page, cx));
    let gone = count == 0;
    let (download, about) = match (&zooming, gone) {
        (_, true) => (download, about.track_focus(&first)),
        (None, false) => (download.track_focus(&first), about),
        (Some(_), false) => (download, about),
    };
    let zooming = zooming.map(|[out, now, larger]| {
        div()
            .flex_none()
            .flex()
            .items_center()
            .child(out.track_focus(&first))
            .child(now)
            .child(larger)
    });
    div()
        .flex_none()
        .h(px(BAR))
        .pl(px(20.))
        // Close stands there.
        .pr(px(52.))
        .flex()
        .items_center()
        .gap(px(6.))
        .border_b_1()
        .border_color(page.line)
        .child(name)
        .children(zooming)
        .child(div().w(px(4.)))
        .when(!gone, |bar| bar.child(download).child(more))
        .child(about)
}

/// − 100 % +; the number shows all of it, or its own size when all of it shows.
fn zoom_tools(zoom: f32, page: &PageColors, cx: &mut Context<Workspace>) -> [Stateful<Div>; 3] {
    // At most 800.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a zoom is between 0 and 8"
    )]
    let percent = (zoom * 100.).round() as u32;
    let label = format!("Zoom, {percent} percent. Show all of it or its own size");
    let now = round("file-zoom", label, page)
        .w(px(58.))
        .text_color(page.tx2)
        .on_click(cx.listener(|this, _, window, cx| this.fit_or_own(None, window, cx)))
        .child(format!("{percent} %"));
    let out = tool("file-zoom-out", "Zoom out, -", Icon::Minus, page).on_click(cx.listener(
        |this, _, window, cx| {
            this.zoom_viewer(false, None, window, cx);
        },
    ));
    let larger = tool("file-zoom-in", "Zoom in, +", Icon::Plus, page).on_click(cx.listener(
        |this, _, window, cx| {
            this.zoom_viewer(true, None, window, cx);
        },
    ));
    [out, now, larger]
}

/// ‹ and ›, at the sides of the stage; none at its ends.
fn nav(
    at: usize,
    here: bool,
    count: usize,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> [Option<Stateful<Div>>; 2] {
    let arrow = |forward: bool| {
        let (id, label, icon) = if forward {
            ("file-next", "Next file, Right", Icon::Forward)
        } else {
            ("file-previous", "Previous file, Left", Icon::Previous)
        };
        let button = tool(id, label, icon, page)
            .size(px(40.))
            .rounded_full()
            .bg(page.card)
            .border_color(page.b2)
            .absolute()
            .top(gpui_kit::relative(0.5))
            .mt(px(-20.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.step_viewer(forward, cx);
            }));
        if forward {
            button.right(px(14.))
        } else {
            button.left(px(14.))
        }
    };
    [
        (at > 0).then(|| arrow(false)),
        (at + usize::from(here) < count).then(|| arrow(true)),
    ]
}

/// The files around the open one that fit beside each other.
fn around(at: usize, count: usize, width: f32) -> std::ops::Range<usize> {
    let mut fits = 1;
    let mut taken = THUMB + 2. * EDGE;
    while fits < count && taken + THUMB + THUMB_GAP <= width {
        fits += 1;
        taken += THUMB + THUMB_GAP;
    }
    let start = at.saturating_sub(fits / 2).min(count - fits.min(count));
    start..start + fits
}

fn thumbs(
    this: &mut Workspace,
    files: &[Item],
    (at, found): (usize, Option<usize>),
    width: Pixels,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let shown = around(at, files.len(), crate::scale::design(width));
    let thumbs: Vec<_> = shown
        .filter_map(|n| Some((n, files.get(n)?)))
        .map(|(n, item)| {
            let art = card::tile(this, item, (THUMB - 6., 7.), page, cx);
            let to = item.clone();
            let open = Some(n) == found;
            div()
                .id(("file-thumb", n))
                .debug_selector(move || format!("file-thumb-{n}"))
                .role(Role::Button)
                .aria_label(place(item, n, files.len()))
                .aria_selected(open)
                .tab_index(0)
                .size(px(THUMB))
                .flex_none()
                .rounded(px(10.))
                .border_2()
                .border_color(if open {
                    page.acc.into()
                } else {
                    transparent_black()
                })
                .flex()
                .items_center()
                .justify_center()
                .clickable()
                .focus_visible(|thumb| thumb.border_color(tokens::FOCUS_RING))
                .on_click(cx.listener(move |this, _, _, cx| this.show_file(to.clone(), cx)))
                .child(art)
        })
        .collect();
    div()
        .id("file-strip")
        .role(Role::Group)
        .aria_label("Other files here")
        .flex_none()
        .h(px(STRIP))
        .border_t_1()
        .border_color(page.line)
        .flex()
        .items_center()
        .justify_center()
        .gap(px(THUMB_GAP))
        .children(thumbs)
}

fn body(
    this: &mut Workspace,
    item: &Item,
    p: &Palette,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(p.mode);
    match item.kind {
        FileKind::Picture if item.has_art() => picture(this, item, &page, window, cx),
        FileKind::Pdf => pages(this, item, &page, window, cx),
        FileKind::Text => words(this, item, &page, cx),
        _ => nothing(item, None, &page, cx),
    }
}

/// The sharpest of `keys` that is here and read, best first.
fn best(
    this: &Workspace,
    keys: &[Key],
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<Arc<RenderImage>> {
    let art = &this.files.viewer.as_ref()?.art;
    let here = keys.iter().filter_map(|key| match art.get(key) {
        Some((_, Art::Here(image))) => Some(Arc::clone(image)),
        _ => None,
    });
    let here: Vec<_> = here.collect();
    here.into_iter()
        .find_map(|image| image.use_render_image(window, cx))
}

fn small(
    this: &mut Workspace,
    item: &Item,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<Arc<RenderImage>> {
    let image = match this.small_art(item, cx) {
        Some(Art::Here(image)) => Arc::clone(image),
        _ => return None,
    };
    image.use_render_image(window, cx)
}

/// Why `key` cannot be shown, if it was asked for in vain.
fn missing(this: &Workspace, key: Key) -> Option<Missing> {
    match this.files.viewer.as_ref()?.art.get(&key) {
        Some((_, Art::None(why))) => Some(why.clone()),
        _ => None,
    }
}

/// Lets `shown` grow out of the card at `from`; both in the stage's own coordinates.
fn grow(shown: Div, turn: u64, from: Option<Bounds<Pixels>>, to: Bounds<Pixels>) -> AnyElement {
    let place = move |shown: Div, at: Bounds<Pixels>| {
        shown
            .absolute()
            .left(at.left())
            .top(at.top())
            .w(at.size.width)
            .h(at.size.height)
    };
    let Some(from) = from else {
        return place(shown, to).into_any_element();
    };
    let grows = Animation::new(GROW).with_easing(motion::ease_standard);
    shown
        .with_animation(("file-grows", turn), grows, move |shown, t| {
            let between = |from: Pixels, to: Pixels| from + (to - from) * t;
            let at = Bounds::new(
                point(
                    between(from.left(), to.left()),
                    between(from.top(), to.top()),
                ),
                size(
                    between(from.size.width, to.size.width),
                    between(from.size.height, to.size.height),
                ),
            );
            place(shown, at)
        })
        .into_any_element()
}

/// Where the card was, seen from the stage, while the preview opens; what is ready later just
/// shows.
fn card_on(viewer: &Viewer, stage: Bounds<Pixels>) -> Option<Bounds<Pixels>> {
    let card = viewer.card.filter(|_| viewer.opened.elapsed() < GROW * 2)?;
    Some(Bounds::new(card.origin - stage.origin, card.size))
}

fn picture(
    this: &mut Workspace,
    item: &Item,
    page: &PageColors,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let small = small(this, item, window, cx);
    this.viewer_art(Key::Screen, cx);
    let found = best(this, &[Key::Whole, Key::Large, Key::Screen], window, cx).or(small);
    let about = this.files.about(item.id).cloned();
    let known = about
        .as_ref()
        .and_then(|about| Some(points(about.width?, about.height?)));
    let drawn = found.as_deref().map(|image| at_least(own_size(image)));
    if let Some(viewer) = &mut this.files.viewer {
        viewer.own = known.or(drawn);
    }
    let failed = missing(this, Key::Screen);
    if failed == Some(Missing::Never) {
        return nothing(item, None, page, cx);
    }
    let Some(image) = found else {
        return match failed {
            Some(Missing::Now(why)) => nothing(item, Some(why), page, cx),
            _ => waiting(page).into_any_element(),
        };
    };
    let Some(zoom) = this.viewer_zoom(window) else {
        return waiting(page).into_any_element();
    };
    let Some(own) = this.files.viewer.as_ref().and_then(|viewer| viewer.own) else {
        return waiting(page).into_any_element();
    };
    let longest = own.width.max(own.height) * zoom.min(1.);
    this.viewer_art(sharp(longest, item, about.as_ref()), cx);
    let Some(viewer) = &mut this.files.viewer else {
        return waiting(page).into_any_element();
    };
    let stage = viewer.stage.get();
    let size = shown(own, zoom, window);
    // The window may have become larger since it was moved.
    viewer.pan = hold(viewer.pan, size, stage.size);
    let corner = point(
        (stage.size.width - size.width) / 2. + viewer.pan.x,
        (stage.size.height - size.height) / 2. + viewer.pan.y,
    );
    let from = card_on(viewer, stage);
    let clear = matches!(item.mime.as_str(), "image/png" | "image/webp" | "image/gif");
    let drawn = div()
        // Clear pictures are made for paper more often than for the dark.
        .when(clear, |back| back.bg(white()))
        .child(
            img(ImageSource::Render(image))
                .size_full()
                .object_fit(ObjectFit::Fill),
        );
    let drawn = grow(drawn, viewer.turn, from, Bounds::new(corner, size));
    let movable = size.width > stage.size.width || size.height > stage.size.height;
    let cursor = match (movable, viewer.grabbed.is_some()) {
        (false, _) => CursorStyle::Arrow,
        (true, false) => CursorStyle::OpenHand,
        (true, true) => CursorStyle::ClosedHand,
    };
    let note = match failed {
        Some(Missing::Now(why)) => Some(note(item.id, format!("Small copy. {why}"), page, cx)),
        _ => None,
    };
    let stage = div()
        .id("file-picture")
        .debug_selector(|| "file-picture".to_owned())
        .role(Role::Image)
        .aria_label(item.name.clone())
        .size_full()
        .relative()
        .cursor(cursor)
        .child(drawn)
        .children(note);
    moves(stage, cx).into_any_element()
}

/// How large a picture is as far as a copy of `size` tells: one that fills its frame was made
/// smaller, and shows as large as the stage until the sharper ones are here.
fn at_least(copy: gpui_kit::Size<f32>) -> gpui_kit::Size<f32> {
    let longest = copy.width.max(copy.height);
    let full = [CopySize::Small, CopySize::Screen].map(copy_side);
    if full.iter().any(|full| (longest - full).abs() < 0.5) {
        let by = copy_side(CopySize::Large) / longest;
        return copy.map(|side| side * by);
    }
    copy
}

/// Dragging moves the picture, the wheel zooms it, a double click shows its own size.
fn moves(stage: Stateful<Div>, cx: &mut Context<Workspace>) -> Stateful<Div> {
    let let_go = |this: &mut Workspace, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<_>| {
        if let Some(viewer) = &mut this.files.viewer {
            viewer.grabbed = None;
            cx.notify();
        }
    };
    stage
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, event: &MouseDownEvent, window, cx| {
                if event.click_count == 2 {
                    return this.fit_or_own(Some(event.position), window, cx);
                }
                if let Some(viewer) = &mut this.files.viewer {
                    viewer.grabbed = Some(event.position);
                    cx.notify();
                }
            }),
        )
        .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
            if event.pressed_button == Some(MouseButton::Left) {
                this.move_picture(event.position, window, cx);
            }
        }))
        .on_mouse_up(MouseButton::Left, cx.listener(let_go))
        .on_mouse_up_out(MouseButton::Left, cx.listener(let_go))
        .on_scroll(cx.listener(|this, event: &ScrollEvent, window, cx| {
            cx.stop_propagation();
            this.wheel_zoom(event, window, cx);
        }))
}

/// A PDF: its pages below each other, those in view drawn.
fn pages(
    this: &mut Workspace,
    item: &Item,
    page: &PageColors,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let about = this.files.about(item.id).cloned();
    // The server gives a page in points of paper, 72 to the inch; a screen has 96 at 100 %.
    let print = 96. / 72. * window.scale_factor();
    let own = about.as_ref().and_then(|about| {
        let own = points(about.width?, about.height?);
        Some(size(own.width * print, own.height * print))
    });
    let (Some(about), Some(own)) = (&about, own) else {
        return unready(this, item, about.as_ref(), page, window, cx);
    };
    let count = about.pages.unwrap_or(1).max(1);
    if let Some(viewer) = &mut this.files.viewer {
        viewer.own = Some(own);
    }
    let Some((viewer, zoom)) = this.files.viewer.as_ref().zip(this.viewer_zoom(window)) else {
        return waiting(page).into_any_element();
    };
    let (stage, scroll, turn) = (viewer.stage.get(), viewer.scroll(), viewer.turn);
    let from = card_on(viewer, stage);
    let sheet = shown(own, zoom, window);
    let step = sheet.height + px(PAGE_GAP);
    if stage.size.height > px(0.)
        && let Some(viewer) = &mut this.files.viewer
        && let Some(first) = viewer.first.take()
    {
        let top = step * row(first.min(count - 1));
        scroll.set_offset(point(scroll.offset().x, -top));
    }
    let in_view = in_view(-scroll.offset().y, stage.size.height, step, count);
    let wide = own.width.max(own.height) * zoom;
    let size_of = if wide <= 1700. {
        CopySize::Screen
    } else {
        CopySize::Large
    };
    let left = ((stage.size.width - sheet.width) / 2.).max(px(EDGE));
    let mut drawn = Vec::new();
    for number in in_view.clone() {
        let top = px(EDGE) + step * row(number);
        let at = Bounds::new(point(left, top), sheet);
        // A screen's worth of points first, so that something shows soon.
        this.viewer_art(Key::Page(number, size_of), cx);
        drawn.push(sheet_of(
            this,
            item,
            (number, turn),
            from,
            at,
            page,
            window,
            cx,
        ));
    }
    let all = step * row(count + 1) - px(PAGE_GAP) + px(EDGE * 2.);
    let current = current(-scroll.offset().y, stage.size.height, step, count);
    let across = sheet.width + px(EDGE * 2.);
    let column = div()
        .relative()
        .w(across.max(stage.size.width))
        .h(all)
        .on_scroll(cx.listener(|this, event: &ScrollEvent, window, cx| {
            if event.modifiers.control || event.modifiers.platform {
                cx.stop_propagation();
                this.wheel_zoom(event, window, cx);
            }
        }))
        .children(drawn);
    let place = SharedString::from(format!("Page {current} of {count}"));
    div()
        .size_full()
        .relative()
        .child(
            div()
                .id("file-pages")
                .debug_selector(|| "file-pages".to_owned())
                .role(Role::Document)
                .aria_label(format!("{}, {count} pages", item.name))
                .size_full()
                .overflow_scroll()
                .track_scroll(&scroll)
                .child(column),
        )
        .child(pill("file-page", place, page))
        .into_any_element()
}

/// Page `number`, counted from 1, as so many steps from the top.
fn row(number: u32) -> f32 {
    f32::from(u16::try_from(number.saturating_sub(1)).unwrap_or(u16::MAX))
}

/// Which pages, counted from 1, are in a stage of `height` that was moved `down`, and one more on
/// each side.
fn in_view(
    down: Pixels,
    height: Pixels,
    step: Pixels,
    count: u32,
) -> std::ops::RangeInclusive<u32> {
    let first = whole((down - px(EDGE)) / step);
    let last = whole((down + height) / step) + 2;
    first.clamp(1, count)..=last.clamp(1, count)
}

/// The page that takes the middle of the stage.
fn current(down: Pixels, height: Pixels, step: Pixels, count: u32) -> u32 {
    (whole((down + height / 2.) / step) + 1).clamp(1, count)
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a page number, cut off at 0 and at u32's end by the cast itself"
)]
fn whole(pages: f32) -> u32 {
    pages.max(0.) as u32
}

#[expect(clippy::too_many_arguments, reason = "one page, and all it stands on")]
fn sheet_of(
    this: &mut Workspace,
    item: &Item,
    (number, turn): (u32, u64),
    from: Option<Bounds<Pixels>>,
    at: Bounds<Pixels>,
    page: &PageColors,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let keys = [CopySize::Large, CopySize::Screen].map(|size| Key::Page(number, size));
    let mut found = best(this, &keys, window, cx);
    if found.is_none() && number == 1 {
        found = small(this, item, window, cx);
    }
    let failed = keys
        .into_iter()
        .find_map(|key| missing(this, key))
        .filter(|_| found.is_none());
    let sheet = div()
        .bg(white())
        .border_1()
        .border_color(page.b1)
        .shadow(vec![
            BoxShadow::new(px(0.), px(2.), page.sh.into()).blur_radius(px(6.)),
        ]);
    let sheet = match (found, failed) {
        (Some(image), _) => sheet.child(
            img(ImageSource::Render(image))
                .size_full()
                // The other pages may have another shape than the first.
                .object_fit(ObjectFit::Contain),
        ),
        (None, Some(why)) => {
            let why = match why {
                Missing::Never => "This page cannot be shown".into(),
                Missing::Now(why) => why,
            };
            // On white paper in both themes.
            let ink = tokens::page(theme::Mode::Light);
            sheet
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.))
                .text_size(px(13.))
                .text_color(ink.mu)
                .child(why)
                .child(again(item.id, &ink, cx))
        }
        (None, None) => sheet,
    };
    let from = from.filter(|_| number == 1);
    let named = div()
        .id(("file-sheet", number))
        .role(Role::Image)
        .aria_label(format!("Page {number}"))
        .size_full();
    grow(sheet.child(named.absolute()), turn, from, at)
}

/// A PDF whose pages are not counted yet, or cannot be.
fn unready(
    this: &mut Workspace,
    item: &Item,
    about: Option<&FileDetails>,
    page: &PageColors,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let ready = about.map(|about| about.copies);
    if ready.is_some_and(|ready| ready != FileState::Waiting) {
        return nothing(item, None, page, cx);
    }
    if let Some(why) = this.files.unknown(item.id) {
        return nothing(item, Some(why), page, cx);
    }
    let Some(image) = small(this, item, window, cx) else {
        return waiting(page).into_any_element();
    };
    // The first page is here already, small.
    let stage = match &this.files.viewer {
        Some(viewer) => viewer.stage.get(),
        None => return waiting(page).into_any_element(),
    };
    let own = own_size(&image);
    let sheet = shown(own, page_fit(own, stage.size, window), window);
    let left = (stage.size.width - sheet.width) / 2.;
    div()
        .size_full()
        .child(
            div()
                .absolute()
                .left(left)
                .top(px(EDGE))
                .w(sheet.width)
                .h(sheet.height)
                .bg(white())
                .child(img(ImageSource::Render(image)).size_full()),
        )
        .into_any_element()
}

fn words(
    this: &mut Workspace,
    item: &Item,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    this.viewer_text(cx);
    let Some(viewer) = &this.files.viewer else {
        return waiting(page).into_any_element();
    };
    let text = match &viewer.text {
        Some(Got::Here(text)) => text,
        Some(Got::None(why)) => return nothing(item, Some(why.clone()), page, cx),
        Some(Got::Coming(_)) | None => return waiting(page).into_any_element(),
    };
    let zoom = viewer.zoom.unwrap_or(1.);
    let cut = text.is_cut().then(|| {
        let line = "Only the first 1 MB is shown. Download it to see all of it.";
        pill("file-cut", line.into(), page)
    });
    div()
        .size_full()
        .relative()
        .bg(page.card)
        .child(motion::enter(
            ("file-words", viewer.turn),
            div()
                .size_full()
                // Nothing is read through the arrows beside it.
                .px(px(NAV))
                .child(text.draw(&viewer.lines, zoom, page)),
            Div::opacity,
        ))
        .children(cut)
        .into_any_element()
}

/// A quiet line at the bottom of the stage.
fn pill(id: &'static str, text: SharedString, page: &PageColors) -> Div {
    div()
        .absolute()
        .bottom(px(14.))
        .left_0()
        .right_0()
        .flex()
        .justify_center()
        .child(
            div()
                .id(id)
                .debug_selector(move || id.to_owned())
                .role(Role::Label)
                .aria_label(text.clone())
                .px(px(12.))
                .h(px(28.))
                .rounded_full()
                .border_1()
                .border_color(page.b2)
                .bg(page.menu)
                .flex()
                .items_center()
                .text_size(px(12.))
                .text_color(page.tx2)
                .child(text),
        )
}

/// What is missing, with a way to ask for it again.
fn note(id: AttachmentId, text: String, page: &PageColors, cx: &mut Context<Workspace>) -> Div {
    pill("file-note", text.into(), page)
        .gap(px(8.))
        .child(again(id, page, cx))
}

fn again(id: AttachmentId, page: &PageColors, cx: &mut Context<Workspace>) -> Stateful<Div> {
    let retry = move |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
        this.retry_art(id, cx);
        if let Some(viewer) = &mut this.files.viewer {
            viewer.retry();
        }
    };
    kit::button("file-again", "Try again", page, retry, cx)
        .h(px(30.))
        .text_color(page.tx)
        .child("Try again")
}

fn waiting(page: &PageColors) -> Stateful<Div> {
    div()
        .id("file-waiting")
        .role(Role::Status)
        .aria_label("Loading")
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(13.))
        .text_color(page.mu)
        .child("Loading…")
}

/// A card in the middle of the stage: the file's kind over a title and a line.
fn message(item: &Item, title: impl Into<SharedString>, line: &str, page: &PageColors) -> Div {
    let title = title.into();
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .id("file-card")
                .debug_selector(|| "file-card".to_owned())
                .role(Role::Group)
                .aria_label(format!("{title}. {line}"))
                .w(px(380.))
                .max_w_full()
                .px(px(28.))
                .py(px(32.))
                .rounded(px(16.))
                .border_1()
                .border_color(page.b1)
                .bg(page.card)
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.))
                .text_center()
                .child(file_tile(&item.name, 64., 14., page).mb(px(10.)))
                .child(
                    div()
                        .max_w_full()
                        .text_size(px(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(13.))
                        .text_color(page.mu)
                        .child(line.to_owned()),
                ),
        )
}

/// A file without a preview, or one that cannot be shown now, with what can be done instead.
fn nothing(
    item: &Item,
    why: Option<SharedString>,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let line = format!("{}, {}", kind_name(item), size_text(item.size));
    let (outside, saved) = (item.clone(), item.clone());
    let opens = domain::opens_outside(&item.name, &[]);
    let id = item.id;
    let buttons = div()
        .flex()
        .justify_center()
        .gap(px(10.))
        .when(why.is_some(), |buttons| {
            buttons.child(again(id, page, cx).h(px(36.)))
        })
        .when(opens, |buttons| {
            let open = move |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| {
                this.open_outside(&outside, cx);
            };
            let label = "Open in its program";
            buttons.child(kit::button("file-card-open", label, page, open, cx).child("Open"))
        })
        .child({
            let save = move |_: &mut Workspace, _: &mut Window, cx: &mut Context<_>| {
                Workspace::download(&saved, cx);
            };
            kit::primary("file-card-download", "Download", page, save, cx).child("Download")
        });
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(16.))
        .child(message(item, item.name.clone(), &line, page).h_auto())
        .children(why.map(|why| {
            div()
                .id("file-why")
                .debug_selector(|| "file-why".to_owned())
                .role(Role::Alert)
                .aria_label(why.clone())
                .text_size(px(13.))
                .text_color(page.tx3)
                .child(why)
        }))
        .child(buttons)
        .into_any_element()
}

/// "Picture", "Word document", or what its name ends with.
fn kind_name(item: &Item) -> String {
    match item.kind {
        FileKind::Picture => "Picture".to_owned(),
        FileKind::Pdf => "PDF".to_owned(),
        FileKind::Text => "Text".to_owned(),
        FileKind::Word => "Word document".to_owned(),
        FileKind::Excel => "Excel sheet".to_owned(),
        FileKind::PowerPoint => "PowerPoint slides".to_owned(),
        FileKind::Video => "Video".to_owned(),
        FileKind::Sound => "Sound".to_owned(),
        FileKind::Other => match item.name.rsplit_once('.') {
            Some((_, ending)) if (1..=5).contains(&ending.len()) => {
                format!("{} file", ending.to_uppercase())
            }
            _ => "File".to_owned(),
        },
    }
}

/// What is known about the file, beside it.
fn details(this: &Workspace, item: &Item, page: &PageColors) -> Stateful<Div> {
    let about = this.files.about(item.id);
    let mut lines: Vec<(&'static str, String)> = Vec::new();
    let model = this.engine.model();
    if let Some(member) = item.by.and_then(|by| model.member(by)) {
        lines.push(("Added by", member.name.clone()));
    }
    if let Some(at) = item.at_ms {
        let (day, now) = (day_at(at), today());
        let day = if day == now {
            "Today".to_owned()
        } else {
            date_text(day, now)
        };
        lines.push(("Added", format!("{day}, {}", clock_at(at))));
    }
    lines.push(("Kind", kind_name(item)));
    lines.push(("Size", size_text(item.size)));
    if let Some(about) = about {
        if let (FileKind::Picture, Some(width), Some(height)) =
            (item.kind, about.width, about.height)
        {
            lines.push(("Dimensions", format!("{width} × {height}")));
        }
        if let Some(pages) = about.pages {
            lines.push(("Pages", pages.to_string()));
        }
        if about.copies == FileState::Waiting {
            lines.push(("Preview", "Being prepared".to_owned()));
        }
        if about.located {
            let line = "The original says where it was taken. The preview does not.";
            lines.push(("Place", line.to_owned()));
        }
    }
    let lines = lines.into_iter().map(|(name, value)| {
        div()
            .id(name)
            .role(Role::Label)
            .aria_label(format!("{name}: {value}"))
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(div().text_size(px(12.)).text_color(page.mu).child(name))
            .child(div().text_size(px(13.5)).child(value))
    });
    div()
        .id("file-about")
        .debug_selector(|| "file-about".to_owned())
        .role(Role::Complementary)
        .aria_label("Details")
        .flex_none()
        .w(px(SIDE))
        .h_full()
        .overflow_y_scroll()
        .border_l_1()
        .border_color(page.line)
        .bg(page.card)
        .p(px(20.))
        .flex()
        .flex_col()
        .gap(px(14.))
        .child(
            div()
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .child("Details"),
        )
        .children(lines)
}

#[cfg(test)]
mod tests;
