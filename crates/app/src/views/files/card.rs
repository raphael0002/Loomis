//! A file as a card or a row, and the files of a task under its subtasks.
use crate::ui::Clickable as _;
use std::{cell::Cell, collections::HashSet, rc::Rc, sync::Arc};

use domain::{AttachmentId, FileKind, FolderId, IssueId, ProjectId};
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::{
    AnyElement, Bounds, Corners, Div, ExternalPaths, FontWeight, Image, MouseButton,
    MouseDownEvent, Pixels, Rgba, Role, SharedString, Stateful, Toggled, canvas, div, point,
    prelude::*, size,
};
use protocol::AttachTo;

use super::{
    Act, Art, Item, Missing, On, Sending, Way, Workspace, at_point, popup, sentence,
    viewer::own_size,
};
use crate::{
    components::segmented::{self, Size},
    icons::Icon,
    keys,
    scale::px,
    spots,
    theme::Palette,
    ui::{
        self,
        tokens::{self, PageColors},
    },
    views::{
        AttachFile, DeleteFile, FileMenuKey, SaveFile,
        chat::file_tile,
        planning::{date_text, day_at, size_text, today},
        sprints::picks::glyph,
    },
};

/// Cards beside each other on a task.
const ACROSS: u16 = 3;
const PICTURE: f32 = 92.;
/// Uploads shown one by one on a page of documents.
const ARRIVING: usize = 4;
/// From how many times as high as wide a picture is a page to read.
const LONG: f32 = 1.6;

/// What a card needs of a file on its way.
struct Under {
    id: AttachmentId,
    name: SharedString,
    size: Option<u64>,
    percent: u64,
    failed: Option<SharedString>,
}

impl Under {
    fn of(file: &Sending) -> Self {
        Self {
            id: file.file.id,
            name: file.file.name.clone().into(),
            size: file.size,
            percent: file.percent(),
            failed: match &file.state {
                Way::Failed(why) => Some(why.clone()),
                Way::Going | Way::There => None,
            },
        }
    }

    fn state(&self) -> SharedString {
        self.failed
            .clone()
            .unwrap_or_else(|| format!("{}%", self.percent).into())
    }
}

fn picture(this: &mut Workspace, item: &Item, cx: &mut Context<Workspace>) -> Option<Arc<Image>> {
    match this.small_art(item, cx) {
        Some(Art::Here(image)) => Some(Arc::clone(image)),
        _ => None,
    }
}

/// The small picture of `item` over the whole width, or what kind of file it is.
pub(in crate::views) fn art_or_tile(
    this: &mut Workspace,
    item: &Item,
    (height, radius): (f32, f32),
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let found = picture(this, item, cx);
    let missing = match this.small_art(item, cx) {
        Some(Art::None(Missing::Now(why))) => Some(why.clone()),
        _ => None,
    };
    let name = item.name.clone();
    let shown = div()
        .h(px(height))
        .w_full()
        .flex_none()
        .rounded_t(px(radius))
        .overflow_hidden()
        .bg(page.soft)
        .border_b_1()
        .border_color(page.line)
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(8.));
    let Some(image) = found else {
        return shown
            .child(file_tile(&name, 40., 10., page))
            .children(missing.map(|why| {
                div()
                    .max_w_full()
                    .px(px(8.))
                    .text_size(px(11.))
                    .text_color(page.mu)
                    .truncate()
                    .child(why)
            }));
    };
    let top = Corners {
        top_left: px(radius),
        top_right: px(radius),
        ..Corners::default()
    };
    shown.child(cover(vec![image], top, item))
}

/// A picture over all of its box: the first of `images` that is ready to draw. Paper and long
/// pages show their beginning, others their middle.
pub(in crate::views) fn cover(
    images: Vec<Arc<Image>>,
    corners: Corners<Pixels>,
    item: &Item,
) -> impl IntoElement + use<> {
    let paper = item.kind == FileKind::Pdf;
    canvas(
        |_, _, _| (),
        move |bounds, (), window, cx| {
            let mut images = images.into_iter();
            let Some(image) = images.find_map(|image| image.use_render_image(window, cx)) else {
                return;
            };
            let at = covering(own_size(&image), bounds, paper);
            // A picture that cannot be drawn leaves the empty box.
            let _ = window.paint_image(bounds, at, corners, image, 0, false);
        },
    )
    .size_full()
}

/// Where a picture of `own` size lies to cover `room`. Half a point of it stays outside at every
/// side: drawn larger, its very edge would mix with whatever lies beside it in the graphics memory.
fn covering(own: gpui_kit::Size<f32>, room: Bounds<Pixels>, paper: bool) -> Bounds<Pixels> {
    let (width, height) = (own.width.max(2.), own.height.max(2.));
    let scale = (room.size.width / (width - 1.)).max(room.size.height / (height - 1.));
    let shown = size(scale * width, scale * height);
    let from_top = paper || height > width * LONG;
    let left = (room.size.width - shown.width) / 2.;
    let top = if from_top {
        scale / -2.
    } else {
        (room.size.height - shown.height) / 2.
    };
    Bounds::new(room.origin + point(left, top), shown)
}

/// A small square with the picture of `item`, or its kind.
pub(in crate::views) fn tile(
    this: &mut Workspace,
    item: &Item,
    (side, radius): (f32, f32),
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let Some(image) = picture(this, item, cx) else {
        return file_tile(&item.name, side, radius, page);
    };
    div()
        .size(px(side))
        .flex_none()
        .rounded(px(radius))
        .overflow_hidden()
        .bg(page.soft)
        .child(cover(vec![image], Corners::all(px(radius)), item))
}

/// The files of a task: their heading with Add and the two ways to look at them, then the files
/// and those on their way.
pub(in crate::views) fn section(
    this: &mut Workspace,
    issue: IssueId,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let page = tokens::page(p.mode);
    let to = AttachTo::Issue(issue);
    let files = this.task_files(issue);
    let under = on_their_way(this, to);
    let rows = this.files.rows;
    let removed = {
        let model = this.engine.model();
        let project = model.issue(issue).map(|issue| issue.project);
        project.map_or(0, |project| model.trashed(project, Some(issue)).len())
    };
    // Said at the top as well: the cards themselves may be below what is in view.
    let failed = under.iter().filter(|file| file.failed.is_some()).count();
    let state = match (under.len() - failed, failed) {
        (0, 0) => None,
        (0, failed) => Some((format!("{failed} not sent"), page.bad_fg)),
        (sent, _) => Some((format!("Sending {sent}"), page.mu)),
    };
    let head = head(this, issue, (files.len(), removed), state, p, cx);
    let all = div()
        .id("attachments")
        .role(Role::Group)
        .aria_label(format!("Files, {}", files.len()))
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(head);
    if files.is_empty() && under.is_empty() {
        let hint = "Drop files on this task, paste a screenshot, or press Add.";
        return all
            .child(div().text_size(px(12.5)).text_color(page.mu).child(hint))
            .into_any_element();
    }
    let body = div()
        .id("attached")
        .role(Role::List)
        .aria_label("Files of this task");
    let body = if rows {
        let files: Vec<_> = files
            .iter()
            .map(|item| row(this, item, &page, cx).into_any_element())
            .collect();
        let under = under.iter().map(|file| under_row(file, p, cx));
        let under: Vec<_> = under.collect();
        body.flex().flex_col().children(files).children(under)
    } else {
        let files: Vec<_> = files
            .iter()
            .map(|item| card(this, item, p, cx).into_any_element())
            .collect();
        let under = under.iter().map(|file| under_card(file, p, cx));
        let under: Vec<_> = under.collect();
        body.grid()
            .grid_cols(ACROSS)
            .gap(px(10.))
            .children(files)
            .children(under)
    };
    all.child(body).into_any_element()
}

fn head(
    this: &mut Workspace,
    issue: IssueId,
    (count, removed): (usize, usize),
    state: Option<(String, Rgba)>,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let rows = this.files.rows;
    let handles = this
        .files
        .views
        .get_or_insert_with(|| [(); 2].map(|()| cx.focus_handle().tab_stop(true)))
        .clone();
    let views = [
        (false, "files-as-cards", "Show as cards", Icon::Project),
        (true, "files-as-rows", "Show as a list", Icon::List),
    ];
    let views = views
        .into_iter()
        .zip(&handles)
        .map(|((as_rows, id, name, icon), focus)| {
            let on = as_rows == rows;
            segmented::tab(id.into(), name, on, focus, Size::Small, p.mode)
                .role(Role::Button)
                .aria_toggled(Toggled::from(on))
                .size(px(24.))
                .px_0()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.files.rows = as_rows;
                    cx.notify();
                }))
                .child(ui::icon(icon, 13., if on { page.tx } else { page.mu }))
        });
    let views = segmented::track("files-views", "How files are shown", Size::Small, p.mode)
        .role(Role::Group)
        .p(px(2.))
        .children(views);
    let count = (count > 0).then(|| {
        div()
            .text_size(px(12.5))
            .text_color(page.mu)
            .child(count.to_string())
    });
    let state = state.map(|(text, ink)| div().text_size(px(12.5)).text_color(ink).child(text));
    let title = div()
        .id("files-title")
        .role(Role::Heading)
        .aria_label("Files")
        .text_size(px(13.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(page.tx)
        .child("Files");
    div()
        .min_h(px(28.))
        .flex()
        .items_center()
        .gap(px(8.))
        .child(title)
        .children(count)
        .children(state)
        .child(div().flex_1())
        .when(removed > 0, |head| {
            head.child(trash_button(removed, AttachTo::Issue(issue), &page, cx))
        })
        .child(
            ui::action_button("attach-file", "Add", keys::hint("Shift+A"), AttachFile)
                .accessibility_label("Add files")
                .ghost(),
        )
        .child(views)
}

/// Opens the files that were deleted here.
fn trash_button(
    count: usize,
    of: AttachTo,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> ui::Button {
    let label = match count {
        1 => "Trash, 1 file".to_owned(),
        count => format!("Trash, {count} files"),
    };
    glyph("files-trash".into(), label, Icon::Trash, page).on_click(cx.listener(
        move |this, _, window, cx| {
            cx.stop_propagation();
            this.open_file_trash(of, window, cx);
        },
    ))
}

/// The ⋯ of a file.
pub(in crate::views) fn more(
    item: &Item,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> ui::Button {
    more_on(On::File(item.clone()), &item.name, page, cx)
}

/// As [`more`], for whatever is called `name`.
pub(in crate::views) fn more_on(
    on: On,
    name: &str,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> ui::Button {
    let id = match &on {
        On::File(item) => format!("file-more-{}", item.id),
        On::Folder(id) => format!("folder-more-{id}"),
        On::Many(_) => "files-more".to_owned(),
    };
    glyph(id.into(), format!("More for {name}"), Icon::More, page)
        .relative()
        .child(spots::spot(None))
        .on_click(cx.listener(move |this, event, window, cx| {
            cx.stop_propagation();
            spots::click(event);
            this.open_menu_on(&on, None, window, cx);
        }))
}

/// What a file's card and row share: the keyboard, the clicks, the menu and its name.
fn pressed_file(
    this: &mut Workspace,
    item: &Item,
    line: &str,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let focus = this.files.focus(item.id.as_uuid(), cx);
    let selector = format!("file-{}", item.name);
    let frame = div()
        .id(SharedString::from(format!("file-{}", item.id)))
        .debug_selector(move || selector)
        .role(Role::Button)
        .aria_label(format!("Open {}, {line}", item.name))
        .track_focus(&focus)
        .relative()
        .min_w_0()
        .border_1()
        .clickable()
        .focus_visible(|file| file.border_color(tokens::FOCUS_RING))
        .child(spots::spot(Some(&focus)));
    file_keys(frame, item, cx).on_click({
        let item = item.clone();
        cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            this.preview(&item, window, cx);
        })
    })
}

/// Delete, the menu key, Ctrl+S and the right button on a file, wherever it is shown.
pub(in crate::views) fn file_keys(
    frame: Stateful<Div>,
    item: &Item,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    keys_on(frame, On::File(item.clone()), cx)
}

/// As [`file_keys`], for a folder or several things too.
pub(in crate::views) fn keys_on(
    frame: Stateful<Div>,
    on: On,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let [gone, menu, saved] = [(); 3].map(|()| on.clone());
    let place = Rc::new(Cell::new(Bounds::default()));
    let drawn = Rc::clone(&place);
    // Where the menu opens for a key.
    let mark = canvas(move |at, _, _| drawn.set(at), |_, (), _, _| {});
    frame
        .relative()
        .child(mark.absolute().inset_0())
        .key_context(popup::CARD)
        .on_action(cx.listener(move |this, _: &DeleteFile, window, cx| {
            this.act_on(&gone, Act::Delete, window, cx);
        }))
        .on_action(cx.listener(move |this, _: &FileMenuKey, window, cx| {
            this.open_menu_on(&menu, Some(place.get()), window, cx);
        }))
        .on_action(cx.listener(move |this, _: &SaveFile, window, cx| {
            this.act_on(&saved, Act::Download, window, cx);
        }))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                this.open_menu_on(&on, Some(at_point(event.position)), window, cx);
            }),
        )
}

/// "1.1 MB, Dec 28".
fn line(item: &Item) -> String {
    let size = size_text(item.size);
    match item.at_ms {
        Some(at) => format!("{size}, {}", date_text(day_at(at), today())),
        None => size,
    }
}

fn card(
    this: &mut Workspace,
    item: &Item,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let (lift, edge) = (ui::hovered(p), page.b4);
    let art = art_or_tile(this, item, (PICTURE, 11.), &page, cx);
    pressed_file(this, item, &line(item), cx)
        .rounded(px(12.))
        .border_color(page.b1)
        .bg(page.card)
        .hover(move |card| card.shadow(lift).border_color(edge))
        .child(art)
        .child(
            div()
                .pl(px(10.))
                .pr(px(4.))
                .py(px(5.))
                .flex()
                .items_center()
                .gap(px(4.))
                .child(name_over_line(
                    item.name.clone(),
                    size_text(item.size).into(),
                    &page,
                ))
                .child(more(item, &page, cx)),
        )
}

pub(in crate::views) fn row(
    this: &mut Workspace,
    item: &Item,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let art = tile(this, item, (30., 8.), page, cx);
    let hov = page.hov;
    pressed_file(this, item, &line(item), cx)
        .h(px(46.))
        .px(px(6.))
        .rounded(px(10.))
        .border_color(gpui_kit::transparent_black())
        .hover(move |row| row.bg(hov))
        .flex()
        .items_center()
        .gap(px(10.))
        .child(art)
        .child(name_over_line(item.name.clone(), line(item).into(), page))
        .child(more(item, page, cx))
}

fn name_over_line(name: SharedString, line: SharedString, page: &PageColors) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(page.tx)
                .truncate()
                .child(name),
        )
        .child(
            div()
                .text_size(px(11.5))
                .text_color(page.mu)
                .truncate()
                .child(line),
        )
}

/// The files on their way to `to`, as the cards show them.
fn on_their_way(this: &mut Workspace, to: AttachTo) -> Vec<Under> {
    this.on_their_way(|other| other == to)
        .map(Under::of)
        .collect()
}

/// The uploads under way to `to` as rows, for a page that lists files its own way.
pub(in crate::views) fn sending(
    this: &mut Workspace,
    to: AttachTo,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Vec<Stateful<Div>> {
    let under = on_their_way(this, to);
    under.iter().map(|file| under_row(file, p, cx)).collect()
}

/// The buttons of a file on its way: Cancel, or Try again and Remove.
/// The uploads to the documents of `project`, whatever folder they go to. Those that failed come
/// first; of many only the first few show, with how many there are besides.
pub(in crate::views) fn arriving(
    this: &mut Workspace,
    project: ProjectId,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Vec<AnyElement> {
    let folders: HashSet<FolderId> = {
        let model = this.engine.model();
        model
            .folders(project)
            .iter()
            .map(|folder| folder.id)
            .collect()
    };
    let here = move |to| match to {
        AttachTo::Project(id) => id == project,
        AttachTo::Folder(id) => folders.contains(&id),
        AttachTo::Issue(_) | AttachTo::Channel(_) => false,
    };
    let mut under: Vec<Under> = this.on_their_way(here).map(Under::of).collect();
    under.sort_by_key(|file| file.failed.is_none());
    let more = under.len().saturating_sub(ARRIVING);
    under.truncate(ARRIVING);
    let rows = under.iter().map(|file| under_row(file, p, cx));
    let mut rows: Vec<_> = rows.map(IntoElement::into_any_element).collect();
    if more > 0 {
        let text = SharedString::from(format!("and {more} more on the way"));
        let line = div()
            .id("arriving-more")
            .role(Role::Status)
            .aria_label(text.clone())
            .px(px(8.))
            .py(px(6.))
            .text_size(px(12.5))
            .text_color(tokens::page(p.mode).mu)
            .child(text);
        rows.push(line.into_any_element());
    }
    rows
}

fn under_buttons(file: &Under, p: &Palette, cx: &mut Context<Workspace>) -> Div {
    let page = tokens::page(p.mode);
    let id = file.id;
    let small = |name: &'static str, icon: Icon| {
        glyph(
            SharedString::from(format!(
                "file-{}-{id}",
                name.to_lowercase().replace(' ', "-")
            )),
            format!("{name}, {}", file.name),
            icon,
            &page,
        )
    };
    let again = file.failed.is_some().then(|| {
        small("Try again", Icon::Reset).on_click(cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            this.send_file(id, cx);
        }))
    });
    let name = if file.failed.is_some() {
        "Remove"
    } else {
        "Cancel"
    };
    div()
        .flex_none()
        .flex()
        .children(again)
        .child(
            small(name, Icon::X).on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.cancel_sending(id, cx);
            })),
        )
}

/// A frame the screen reader reads as progress.
fn under_frame(file: &Under) -> Stateful<Div> {
    let selector = format!("file-under-way-{}", file.name);
    let failed = file.failed.is_some();
    div()
        .id(SharedString::from(format!("file-under-way-{}", file.id)))
        .debug_selector(move || selector)
        .role(if failed {
            Role::Alert
        } else {
            Role::ProgressIndicator
        })
        .aria_label(if failed {
            format!("{} was not sent: {}", file.name, file.state())
        } else {
            format!("Sending {}, {}", file.name, file.state())
        })
        .min_w_0()
}

fn bar(file: &Under, p: &Palette) -> Div {
    // At most 100.
    let part = i64::try_from(file.percent).unwrap_or(100);
    ui::meter(&[(ui::frac(part, 100), tokens::page(p.mode).acc)], p)
}

fn under_size(file: &Under) -> SharedString {
    match file.size {
        Some(size) => size_text(size).into(),
        None if file.failed.is_some() => SharedString::default(),
        None => "Waiting to be sent".into(),
    }
}

fn under_card(file: &Under, p: &Palette, cx: &mut Context<Workspace>) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let (state, ink, below) = match &file.failed {
        Some(why) => {
            let line = div().text_size(px(12.)).line_height(px(15.));
            let line = line.text_color(page.mu).child(sentence(why));
            ("Not sent".into(), page.bad_fg, line)
        }
        None => (file.state(), page.tx, bar(file, p)),
    };
    under_frame(file)
        .rounded(px(12.))
        .border_1()
        .border_color(page.b1)
        .bg(page.card)
        .child(
            div()
                .h(px(PICTURE))
                .px(px(12.))
                .overflow_hidden()
                .rounded_t(px(11.))
                .bg(page.soft)
                .border_b_1()
                .border_color(page.line)
                .flex()
                .flex_col()
                .justify_center()
                .gap(px(if file.failed.is_some() { 3. } else { 8. }))
                .child(
                    div()
                        .text_size(px(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(ink)
                        .child(state),
                )
                .child(below),
        )
        .child(
            div()
                .pl(px(10.))
                .pr(px(4.))
                .py(px(5.))
                .flex()
                .items_center()
                .gap(px(4.))
                .child(name_over_line(file.name.clone(), under_size(file), &page))
                .child(under_buttons(file, p, cx)),
        )
}

fn under_row(file: &Under, p: &Palette, cx: &mut Context<Workspace>) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let line = match &file.failed {
        Some(why) => format!("Not sent: {why}").into(),
        None => under_size(file),
    };
    under_frame(file)
        .h(px(46.))
        .px(px(6.))
        .flex()
        .items_center()
        .gap(px(10.))
        .child(file_tile(&file.name, 30., 8., &page))
        .child(name_over_line(file.name.clone(), line, &page))
        .when(file.failed.is_none(), |row| {
            row.child(div().w(px(90.)).flex_none().child(bar(file, p)))
                .child(
                    div()
                        .w(px(36.))
                        .flex_none()
                        .text_right()
                        .text_size(px(12.))
                        .text_color(page.mu)
                        .child(file.state()),
                )
        })
        .child(under_buttons(file, p, cx))
}

/// Files dragged in from Explorer light the task up and are added where they land.
pub(in crate::views) fn takes_files(
    sheet: Stateful<Div>,
    issue: IssueId,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let lit = page.drop_bg;
    sheet
        .drag_over::<ExternalPaths>(move |sheet, _, _, _| sheet.bg(lit))
        .on_drop(cx.listener(move |this, paths: &ExternalPaths, _, cx| {
            this.drop_files(AttachTo::Issue(issue), paths, cx);
        }))
}

#[cfg(test)]
mod tests;
