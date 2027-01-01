//! The installer's window. `installer/loomis.iss` unpacks Loomis and opens it with `--setup`; what
//! is chosen here is done by the same installer once more, without a window of its own. So it
//! looks like Loomis, and adds nothing to the download.
mod work;

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use gpui_kit::{
    App, AppContext as _, Context, Div, FocusHandle, FontWeight, PathPromptOptions, Role,
    SharedString, Stateful, TitlebarOptions, Toggled, Window, WindowBounds, WindowOptions, div,
    open_window, prelude::*, relative, size, transparent_black,
};

use crate::{
    chrome,
    icons::Icon,
    motion,
    scale::px,
    splash,
    theme::{self, Palette},
    ui::{
        self, Clickable as _,
        tokens::{self, FOCUS_RING, PageColors},
    },
    views::{FocusNext, FocusPrevious},
};
use work::{Choice, Disk, Facts, Kind, Step, Told, Trouble};

const ROOM: (f32, f32) = (780., 520.);
/// An update only shows how far it is.
const SMALL: (f32, f32) = (420., 260.);
/// The side with the mark.
const SIDE: f32 = 264.;
/// How quickly the bar follows: three quarters of the way in a third of a second.
const GLIDES: f32 = 4.;
/// An update that says nothing for this long is not followed any more.
const SILENT: Duration = Duration::from_secs(120);
/// How long the end of an update is seen before its window goes.
const SEEN: Duration = Duration::from_millis(450);

#[derive(Debug, Clone, PartialEq, Eq)]
enum Stage {
    Ask,
    Works(Step),
    Done,
    Trouble(Trouble),
}

struct Setup {
    facts: Facts,
    stage: Stage,
    folder: PathBuf,
    icon: bool,
    /// Why `folder` will not do.
    against: Option<String>,
    /// Since when it works, for the mark.
    began: Instant,
    /// How much of the bar is filled, and since when: it glides to what was said last.
    filled: (f32, Instant),
    /// The button that Enter presses.
    main: FocusHandle,
}

pub(crate) struct Asked(Facts);

/// What the installer says, when Loomis was opened by it; an error when that cannot be read.
pub(crate) fn asked() -> Option<Result<Asked, ()>> {
    let mut args = std::env::args_os().skip(1);
    if args.next()? != "--setup" {
        return None;
    }
    let text = args
        .next()
        .and_then(|path| std::fs::read_to_string(path).ok());
    let facts = text.and_then(|text| Facts::read(&text));
    Some(facts.map(Asked).ok_or(()))
}

pub(crate) fn open(asked: Asked, cx: &mut App) {
    let Asked(facts) = asked;
    let (width, height) = if facts.watch { SMALL } else { ROOM };
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::centered(
            None,
            size(px(width), px(height)),
            cx,
        )),
        titlebar: Some(TitlebarOptions {
            title: Some(format!("{} Setup", facts.name).into()),
            appears_transparent: true,
            ..TitlebarOptions::default()
        }),
        is_resizable: false,
        ..WindowOptions::default()
    };
    cx.on_window_closed(|cx, _| cx.quit()).detach();
    let opened = open_window(options, cx, |window, cx| {
        theme::follow(window, cx);
        let setup = cx.new(|cx| Setup::new(facts, window, cx));
        let works = setup.downgrade();
        window.on_window_should_close(cx, move |_, cx| {
            // Half an install is none.
            let works = works.read_with(cx, |setup, _| matches!(setup.stage, Stage::Works(_)));
            !works.unwrap_or(false)
        });
        let start = setup.read(cx).facts.start;
        window.on_next_frame(move |_, _| close(start));
        setup
    });
    cx.spawn(async move |_| {
        // The installer shows its own plain window then; without this it would wait for ever.
        if opened.await.is_err() {
            std::process::exit(2);
        }
    })
    .detach();
}

/// Closes the installer's picture of this window, which covers it by now.
#[expect(
    unsafe_code,
    reason = "gpui has no way to reach a window of another program"
)]
fn close(window: isize) {
    use std::ffi::c_void;
    const WM_CLOSE: u32 = 0x10;
    #[link(name = "user32")]
    unsafe extern "system" {
        fn PostMessageW(window: *mut c_void, message: u32, how: usize, what: isize) -> i32;
    }
    if window != 0 {
        // SAFETY: Windows checks the handle itself, and a message holds no memory of ours.
        unsafe { PostMessageW(window as *mut c_void, WM_CLOSE, 0, 0) };
    }
}

/// Says each step of the work.
type Tell = Box<dyn Fn(Step)>;

impl Setup {
    fn new(facts: Facts, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let main = cx.focus_handle();
        main.focus(window, cx);
        let mut setup = Self {
            stage: Stage::Ask,
            folder: facts.folder.clone(),
            icon: true,
            against: None,
            began: cx.background_executor().now(),
            filled: (0., cx.background_executor().now()),
            main,
            facts,
        };
        if setup.facts.watch {
            setup.stage = Stage::Works(Step::Closing);
            let state = setup.facts.state.clone();
            let follow = move |tell: Tell| work::watch(&state, SILENT, &tell);
            Self::run(follow, window, cx);
        } else if setup.facts.kind != Kind::Newer {
            setup.look();
        }
        setup
    }

    fn look(&mut self) {
        self.against = self.facts.against(&self.folder);
    }

    fn put_in(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        self.folder = folder;
        self.look();
        cx.notify();
    }

    /// Whether an installed Loomis goes to another folder.
    fn moves(&self) -> bool {
        self.facts.kind != Kind::New && !work::same(&self.folder, &self.facts.folder)
    }

    fn pick(window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose this folder".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(mut paths))) = picked.await else {
                return;
            };
            // The window may be closed by now.
            let _ = this.update(cx, |this, cx| {
                if let Some(path) = paths.pop() {
                    let folder = this.facts.within(&path);
                    this.put_in(folder, cx);
                }
            });
        })
        .detach();
    }

    /// `close` ends a Loomis that does not answer.
    fn install(&mut self, close: bool, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.stage, Stage::Works(_)) {
            return;
        }
        // The disk may have filled up, or the folder, since it was chosen.
        self.look();
        if self.against.is_some() {
            self.stage = Stage::Ask;
            return cx.notify();
        }
        let choice = Choice {
            folder: self.folder.clone(),
            icon: self.icon && (self.facts.kind == Kind::New || self.moves()),
            close,
        };
        let facts = self.facts.clone();
        self.stage = Stage::Works(Step::Closing);
        self.began = cx.background_executor().now();
        self.filled = (0., self.began);
        let install = move |tell: Tell| match work::install(&facts, &choice, &tell) {
            Ok(()) => Some(Told::Done),
            Err(trouble) => Some(Told::Trouble(trouble)),
        };
        Self::run(install, window, cx);
        cx.notify();
    }

    /// Runs `work` beside the window, which shows each step and how it ends.
    fn run(
        work: impl FnOnce(Tell) -> Option<Told> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (tell, mut told) = tokio::sync::mpsc::unbounded_channel();
        // Its own thread: nearly all the time it waits for another program.
        std::thread::spawn(move || {
            let steps = tell.clone();
            let end = work(Box::new(move |step| {
                steps.send(Some(Told::Step(step))).ok();
            }));
            tell.send(end).ok();
        });
        cx.spawn_in(window, async move |this, cx| {
            while let Some(now) = told.recv().await {
                let heard = this.update_in(cx, |this, window, cx| this.hear(now, window, cx));
                if heard.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    fn hear(&mut self, told: Option<Told>, window: &mut Window, cx: &mut Context<Self>) {
        let over = match told {
            Some(Told::Step(step)) => {
                self.stage = Stage::Works(step);
                return cx.notify();
            }
            over => over,
        };
        if self.facts.watch {
            // Loomis opens again, and says what went wrong if anything did.
            if over == Some(Told::Done) {
                self.stage = Stage::Works(Step::Copying(100));
            }
            cx.spawn(async move |_, cx| {
                cx.background_executor().timer(SEEN).await;
                cx.update(|cx| cx.quit());
            })
            .detach();
        } else if let Some(Told::Trouble(mut trouble)) = over {
            let gone = self.facts.kind != Kind::New && !work::is_in(&self.facts.folder);
            if let (Trouble::Other(why), true) = (&mut trouble, gone) {
                // It left its old folder, and did not get into the new one.
                self.facts.kind = Kind::New;
                let name = &self.facts.name;
                why.push_str(&format!(" {name} is not installed now; your work is safe."));
            }
            self.stage = Stage::Trouble(trouble);
        } else {
            self.stage = Stage::Done;
        }
        self.main.focus(window, cx);
        cx.notify();
    }

    fn open_loomis(&mut self, cx: &mut Context<Self>) {
        match work::open(&self.facts, &self.folder) {
            Ok(()) => cx.quit(),
            Err(error) => {
                let why = format!(
                    "{} is installed, but did not open: {error}",
                    self.facts.name
                );
                self.stage = Stage::Trouble(Trouble::Shut(why));
                cx.notify();
            }
        }
    }
}

/// What a step is called, and how much of the work is done by then.
fn said(step: Step) -> (&'static str, f32) {
    match step {
        Step::Closing => ("Getting ready\u{2026}", 0.02),
        Step::Leaving => ("Leaving the old folder\u{2026}", 0.04),
        Step::Copying(100..) => ("Finishing\u{2026}", 1.),
        Step::Copying(at) => ("Copying files\u{2026}", 0.05 + 0.95 * f32::from(at) / 100.),
    }
}

/// A button; the one that goes on is filled, and has the keyboard.
fn button(
    id: &'static str,
    label: impl Into<SharedString>,
    main: Option<&FocusHandle>,
    p: &Palette,
    press: impl Fn(&mut Setup, &mut Window, &mut Context<Setup>) + 'static,
    cx: &Context<Setup>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let label = label.into();
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .role(Role::Button)
        .aria_label(label.clone())
        .tab_index(0)
        .h(px(38.))
        .px(px(18.))
        .rounded(px(11.))
        .border_2()
        .border_color(transparent_black())
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .text_size(px(13.5))
        .font_weight(FontWeight::MEDIUM)
        .clickable()
        .map(|button| match main {
            Some(focus) => button
                .track_focus(focus)
                .bg(p.primary)
                .text_color(p.on_primary)
                .hover(|button| button.opacity(0.9)),
            None => button
                .text_color(page.tx2)
                .hover(move |button| button.bg(page.hov)),
        })
        .focus_visible(|button| button.border_color(FOCUS_RING))
        .on_click(cx.listener(move |this, _, window, cx| press(this, window, cx)))
        .child(label)
}

fn heading(text: impl Into<SharedString>, page: &PageColors) -> Stateful<Div> {
    let text = text.into();
    div()
        .id("setup-heading")
        .role(Role::Heading)
        .aria_label(text.clone())
        .text_size(px(24.))
        .line_height(px(30.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(page.tx)
        .child(text)
}

fn line(text: impl Into<SharedString>, page: &PageColors) -> Stateful<Div> {
    let text = text.into();
    div()
        .id("setup-line")
        .role(Role::Label)
        .aria_label(text.clone())
        .mt(px(6.))
        .text_size(px(13.5))
        .line_height(px(20.))
        .text_color(page.mu)
        .child(text)
}

fn part(text: &'static str, page: &PageColors) -> Div {
    div()
        .mt(px(20.))
        .mb(px(8.))
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(page.tx3)
        .child(text)
}

/// A page of the window: `body` above its buttons.
fn page_of(body: impl IntoElement, foot: impl IntoElement) -> Div {
    div().size_full().flex().flex_col().child(body).child(foot)
}

fn buttons(each: Vec<Stateful<Div>>) -> Div {
    div().flex().justify_end().gap(px(8.)).children(each)
}

impl Setup {
    fn ask(&self, p: &Palette, cx: &mut Context<Self>) -> Div {
        let page = tokens::page(p.mode);
        let (facts, moves) = (&self.facts, self.moves());
        let (had, name, version) = (&facts.had, &facts.name, &facts.version);
        let (title, text, go) = match facts.kind {
            Kind::Older | Kind::Same if moves => (
                format!("Move {name}"),
                "It leaves the old folder. Your work and your sign-in stay.".to_owned(),
                "Move",
            ),
            Kind::New => (
                format!("Install {name}"),
                "Choose where it goes. It is for you only, without admin rights.".to_owned(),
                "Install",
            ),
            Kind::Older => (
                format!("Update {name}"),
                format!("From {had} to {version}. Your work and your sign-in stay."),
                "Update",
            ),
            Kind::Same => (
                format!("Repair {name}"),
                format!("Puts the files of {version} back. Your work and your sign-in stay."),
                "Repair",
            ),
            Kind::Newer => return self.newer(p, cx),
        };
        let disks: Vec<_> = (facts.disks.iter())
            .map(|disk| self.disk(disk, &page, cx))
            .collect();
        let disks = div()
            .id("setup-disks")
            .role(Role::RadioGroup)
            .aria_label("Disk")
            .max_h(px(150.))
            .overflow_y_scroll()
            .flex()
            .flex_wrap()
            .gap(px(8.))
            .children(disks);
        let body = div()
            .flex_1()
            .min_h_0()
            .child(heading(title, &page))
            .child(line(text, &page))
            .child(part("Disk", &page))
            .child(disks)
            .child(part("Folder", &page))
            .child(self.place(&page, cx))
            .when(facts.kind == Kind::New || moves, |body| {
                body.child(self.desktop(p, cx))
            });
        let note = match &self.against {
            Some(why) => div()
                .id("setup-against")
                .role(Role::Alert)
                .aria_label(why.clone())
                .text_color(p.danger)
                .child(why.clone()),
            None => div()
                .id("setup-note")
                .text_color(page.mu)
                .child(format!("Needs {}", work::size(facts.needs))),
        };
        let install = |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            this.install(false, window, cx);
        };
        let go = button("setup-go", go, Some(&self.main), p, install, cx)
            .when(self.against.is_some(), |button| button.opacity(0.45));
        let foot = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(div().flex_1().min_w_0().text_size(px(12.5)).child(note))
            .child(go);
        page_of(body, foot)
    }

    /// An older one could not read what a newer one wrote.
    fn newer(&self, p: &Palette, cx: &mut Context<Self>) -> Div {
        let page = tokens::page(p.mode);
        let (had, version) = (&self.facts.had, &self.facts.version);
        let text = format!(
            "{had} is installed, and this installer brings {version}. The newer one stays, as an \
             older one could not read its data."
        );
        let close = |_: &mut Self, _: &mut Window, cx: &mut Context<Self>| cx.quit();
        let close = button("setup-close", "Close", Some(&self.main), p, close, cx);
        let body = div()
            .flex_1()
            .child(heading(
                format!("A newer {} is here", self.facts.name),
                &page,
            ))
            .child(line(text, &page));
        page_of(body, buttons(vec![close]))
    }

    fn disk(&self, disk: &Disk, page: &PageColors, cx: &mut Context<Self>) -> Stateful<Div> {
        let Disk { letter, free, all } = *disk;
        let on = work::letter(&self.folder) == Some(letter);
        let id = SharedString::from(format!("setup-disk-{letter}"));
        let selector = id.to_string();
        #[expect(
            clippy::cast_precision_loss,
            clippy::cast_possible_truncation,
            reason = "a share to draw"
        )]
        let used = 1. - (free as f64 / all.max(1) as f64) as f32;
        let full = free < self.facts.needs;
        let (hov, left) = (page.hov, format!("{} free", work::size(free)));
        let name = div()
            .flex()
            .items_center()
            .gap(px(7.))
            .text_size(px(14.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(page.tx)
            .child(ui::icon(
                Icon::Disk,
                15.,
                if on { page.acc } else { page.tx3 },
            ))
            .child(format!("{letter}:"));
        let bar = div()
            .mt(px(9.))
            .h(px(4.))
            .rounded(px(2.))
            .overflow_hidden()
            .bg(page.track)
            .child(
                div()
                    .h_full()
                    .w(relative(used.clamp(0.02, 1.)))
                    .rounded(px(2.))
                    .bg(if full {
                        tokens::MARK_LATE
                    } else {
                        page.acc_fill
                    }),
            );
        div()
            .id(id)
            .debug_selector(move || selector)
            .role(Role::RadioButton)
            .aria_label(format!("{letter}:, {left}"))
            .aria_toggled(Toggled::from(on))
            .tab_index(0)
            .w(px(140.))
            .p(px(12.))
            .rounded(px(12.))
            .border_1()
            .border_color(if on { page.acc } else { page.b2 })
            .bg(if on { page.sel } else { page.card })
            .clickable()
            .when(!on, |card| card.hover(move |card| card.bg(hov)))
            .focus_visible(|card| card.border_color(FOCUS_RING))
            .on_click(cx.listener(move |this, _, _, cx| {
                let folder = this.facts.on(letter);
                this.put_in(folder, cx);
            }))
            .child(name)
            .child(bar)
            .child(
                div()
                    .mt(px(7.))
                    .text_size(px(12.))
                    .font_features(theme::tabular())
                    .text_color(page.mu)
                    .child(left),
            )
    }

    /// The folder, and the way to another one.
    fn place(&self, page: &PageColors, cx: &mut Context<Self>) -> Stateful<Div> {
        let path = SharedString::from(self.folder.display().to_string());
        let hov = page.hov;
        let shown = div().flex_1().min_w_0().overflow_hidden();
        let shown = shown.whitespace_nowrap().text_ellipsis();
        div()
            .id("setup-folder")
            .debug_selector(|| "setup-folder".to_owned())
            .role(Role::Button)
            .aria_label(format!("Folder: {path}. Change"))
            .tab_index(0)
            .h(px(42.))
            .pl(px(12.))
            .pr(px(14.))
            .rounded(px(11.))
            .border_1()
            .border_color(page.b2)
            .bg(page.card)
            .flex()
            .items_center()
            .gap(px(9.))
            .text_size(px(13.))
            .clickable()
            .hover(move |row| row.bg(hov))
            .focus_visible(|row| row.border_color(FOCUS_RING))
            .on_click(cx.listener(|_, _, window, cx| Self::pick(window, cx)))
            .child(ui::icon(Icon::Folder, 15., page.tx3))
            .child(shown.text_color(page.tx).child(path))
            .child(
                div()
                    .flex_none()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(page.acc)
                    .child("Change"),
            )
    }

    fn desktop(&self, p: &Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        let (page, on) = (tokens::page(p.mode), self.icon);
        let tick = div()
            .flex_none()
            .size(px(18.))
            .rounded(px(6.))
            .border_1()
            .border_color(if on { page.acc_fill } else { page.b4 })
            .flex()
            .items_center()
            .justify_center()
            .when(on, |tick| {
                let mark = ui::icon(Icon::Check, 12., p.on_accent);
                tick.bg(page.acc_fill).child(mark)
            });
        div()
            .id("setup-icon")
            .debug_selector(|| "setup-icon".to_owned())
            .role(Role::CheckBox)
            .aria_label("Icon on the desktop")
            .aria_toggled(Toggled::from(on))
            .tab_index(0)
            .mt(px(14.))
            .ml(px(-7.))
            .w(px(200.))
            .h(px(32.))
            .px(px(6.))
            .rounded(px(8.))
            .border_1()
            .border_color(transparent_black())
            .flex()
            .items_center()
            .gap(px(9.))
            .text_size(px(13.))
            .text_color(page.tx2)
            .clickable()
            .focus_visible(|row| row.border_color(FOCUS_RING))
            .on_click(cx.listener(|this, _, _, cx| {
                this.icon = !this.icon;
                cx.notify();
            }))
            .child(tick)
            .child("Icon on the desktop")
    }

    /// How much of the bar to fill in this frame, on its way to `share`.
    fn glide(&mut self, share: f32, window: &Window, cx: &Context<Self>) -> f32 {
        let now = cx.background_executor().now();
        let (was, at) = std::mem::replace(&mut self.filled, (share, now));
        let left = (share - was) * (-GLIDES * (now - at).as_secs_f32()).exp();
        if left.abs() > 0.001 && !cx.reduce_motion() {
            self.filled.0 = share - left;
            window.request_animation_frame();
        }
        self.filled.0
    }

    fn works(&mut self, step: Step, p: &Palette, window: &Window, cx: &Context<Self>) -> Div {
        let page = tokens::page(p.mode);
        let (text, share) = said(step);
        let share = self.glide(share, window, cx);
        let facts = &self.facts;
        let title = match facts.kind {
            _ if self.moves() => format!("Moving {}", facts.name),
            Kind::New => format!("Installing {}", facts.name),
            Kind::Same => format!("Repairing {}", facts.name),
            Kind::Older | Kind::Newer => format!("Updating to {}", facts.version),
        };
        let stays = match facts.kind {
            Kind::New => "It takes a few seconds.",
            _ => "Your work and your sign-in stay as they are.",
        };
        let percent = format!("{:.0}%", share * 100.);
        let bar = div()
            .id("setup-progress")
            .role(Role::ProgressIndicator)
            .aria_label(format!("{text} {percent}"))
            .child(ui::meter(&[(share, page.acc_fill)], p));
        let percent = div()
            .font_features(theme::tabular())
            .font_weight(FontWeight::MEDIUM)
            .text_color(page.tx)
            .child(percent);
        div()
            .size_full()
            .flex()
            .flex_col()
            .justify_center()
            .child(heading(title, &page))
            .child(
                div()
                    .mt(px(22.))
                    .mb(px(10.))
                    .flex()
                    .justify_between()
                    .text_size(px(13.))
                    .text_color(page.tx3)
                    .child(text)
                    .child(percent),
            )
            .child(bar)
            .child(line(stays, &page).mt(px(18.)))
    }

    fn done(&self, p: &Palette, cx: &mut Context<Self>) -> Div {
        let page = tokens::page(p.mode);
        let (name, version) = (&self.facts.name, &self.facts.version);
        let (title, text) = match self.facts.kind {
            _ if self.moves() => (
                format!("{name} has moved"),
                format!("It is in {} now.", self.folder.display()),
            ),
            Kind::New => (
                format!("{name} is ready"),
                "It keeps itself up to date from now on.".to_owned(),
            ),
            Kind::Same => (
                format!("{name} is whole again"),
                format!("Every file of {version} is back in its place."),
            ),
            Kind::Older | Kind::Newer => (
                format!("{name} is up to date"),
                format!("You have {version} now."),
            ),
        };
        let open = |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| this.open_loomis(cx);
        let close = |_: &mut Self, _: &mut Window, cx: &mut Context<Self>| cx.quit();
        let label = format!("Open {name}");
        let foot = buttons(vec![
            button("setup-close", "Close", None, p, close, cx),
            button("setup-open", label, Some(&self.main), p, open, cx),
        ]);
        let tick = div()
            .size(px(56.))
            .mb(px(20.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .border_2()
            .border_color(page.ok_fg)
            .child(ui::icon(Icon::Check, 28., page.ok_fg));
        let tick = motion::enter("setup-tick", tick, |tick, t| {
            tick.opacity(t).relative().top(px(10. * (1. - t)))
        });
        let body = div()
            .flex_1()
            .flex()
            .flex_col()
            .justify_center()
            .child(tick)
            .child(heading(title, &page))
            .child(line(text, &page));
        page_of(body, foot)
    }

    fn trouble(&self, trouble: &Trouble, p: &Palette, cx: &mut Context<Self>) -> Div {
        let page = tokens::page(p.mode);
        let name = &self.facts.name;
        let again = |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            this.install(false, window, cx);
        };
        let close = |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            this.install(true, window, cx);
        };
        let (title, text, each) = match trouble {
            Trouble::Open => {
                let label = format!("Close {name} and continue");
                let text = "It was asked to close and does not answer. What you wrote is saved as \
                            you go, so it can be closed from here.";
                let each = vec![
                    button("setup-again", "Try again", None, p, again, cx),
                    button("setup-force", label, Some(&self.main), p, close, cx),
                ];
                (format!("{name} is still open"), text.to_owned(), each)
            }
            Trouble::Shut(why) => {
                let open = |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                    this.open_loomis(cx);
                };
                let open = button("setup-open", "Try again", Some(&self.main), p, open, cx);
                ("That did not work".to_owned(), why.clone(), vec![open])
            }
            Trouble::Other(why) => {
                let choose = |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                    this.stage = Stage::Ask;
                    this.look();
                    this.main.focus(window, cx);
                    cx.notify();
                };
                let each = vec![
                    button("setup-back", "Choose another folder", None, p, choose, cx),
                    button("setup-again", "Try again", Some(&self.main), p, again, cx),
                ];
                ("That did not work".to_owned(), why.clone(), each)
            }
        };
        let body = div()
            .id("setup-trouble")
            .role(Role::Alert)
            .aria_label(format!("{title}. {text}"))
            .flex_1()
            .flex()
            .flex_col()
            .justify_center()
            .child(
                div()
                    .mb(px(18.))
                    .child(ui::icon(Icon::Warning, 34., page.warn_fg)),
            )
            .child(heading(title, &page))
            .child(line(text, &page));
        page_of(body, buttons(each))
    }

    /// The side that stays: the mark, which breathes while there is work, and the name.
    fn side(&self, p: &Palette, window: &Window, cx: &Context<Self>) -> Div {
        let page = tokens::page(p.mode);
        let moves = matches!(self.stage, Stage::Works(_)) && !cx.reduce_motion();
        if moves {
            window.request_animation_frame();
        }
        // It lies still from the first picture on, so it has come together already.
        let at = splash::TOGETHER + (cx.background_executor().now() - self.began).as_secs_f32();
        let quiet = || div().text_color(page.mu);
        div()
            .relative()
            .flex_none()
            .w(px(SIDE))
            .h_full()
            .bg(p.canvas)
            .border_r_1()
            .border_color(page.b1)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .child(splash::mark_at(moves.then_some(at)))
            .child(
                div()
                    .mt(px(22.))
                    .text_size(px(19.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.facts.name.clone()),
            )
            .child(
                quiet()
                    .mt(px(3.))
                    .text_size(px(13.))
                    .child("Projects, time and budget"),
            )
            .child(
                quiet()
                    .absolute()
                    .bottom(px(20.))
                    .text_size(px(12.))
                    .child(format!("Version {}", self.facts.version)),
            )
    }
}

impl Render for Setup {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme::palette(cx);
        let page = tokens::page(p.mode);
        let (key, inside) = match self.stage.clone() {
            Stage::Ask => ("setup-ask", self.ask(&p, cx)),
            Stage::Works(step) => ("setup-works", self.works(step, &p, window, cx)),
            Stage::Done => ("setup-done", self.done(&p, cx)),
            Stage::Trouble(trouble) => ("setup-stuck", self.trouble(&trouble, &p, cx)),
        };
        let inside = motion::enter(key, inside, |inside, t| {
            inside.opacity(t).relative().left(px(14. * (1. - t)))
        });
        let watch = self.facts.watch;
        let room = div().flex_1().min_w_0().h_full().child(inside);
        let room = if watch {
            room.px(px(36.))
        } else {
            room.pt(px(56.)).pb(px(28.)).px(px(32.))
        };
        div()
            .id("setup")
            .size_full()
            .relative()
            .flex()
            .bg(page.bg)
            .font_family(theme::FONT)
            .text_color(page.tx)
            .on_action(|_: &FocusNext, window, cx| window.focus_next(cx))
            .on_action(|_: &FocusPrevious, window, cx| window.focus_prev(cx))
            .when(!watch, |root| root.child(self.side(&p, window, cx)))
            .child(room)
            .child(chrome::fixed(!watch, &p).absolute().top_0().left_0())
    }
}

#[cfg(test)]
mod tests;
