//! The start of Loomis: its mark comes together while the cache is read and the workspace is made
//! ready behind it, with a tip and where to get help below. It stays for a second at most when the
//! computer is quick, and a download that waits is put in place here.
use std::{
    f32::consts::PI,
    path::PathBuf,
    time::{Duration, Instant},
};

use client::{Installer, Updates};
use domain::Version;
use gpui_kit::{
    Context, Div, Entity, FontWeight, IntoElement, Render, Role, SharedString, Stateful, Task,
    Window, div, linear_color_stop, linear_gradient, prelude::*, relative, svg,
};

use crate::{
    chrome,
    icons::Icon,
    keys, motion,
    scale::px,
    shell::{Loaded, Profile, Shell, open_browser},
    theme::{self, Palette},
    ui::{Clickable as _, tokens::FOCUS_RING},
    updates,
};

/// Seconds: the mark is together, and the workspace may be built; that holds up a frame or two,
/// which shows only while something moves.
pub(crate) const TOGETHER: f32 = 0.66;
/// The least it stays, so that it does not flash by.
const LEAST: f32 = 1.;
/// It fades into what is behind it.
const OUT: f32 = 0.26;
/// One breath of the mark while it waits.
const BREATH: f32 = 2.2;
/// When it says that there is help.
const LATE: f32 = 6.;

const HELP: &str = "https://github.com/raphael0002/loomis-downloads#readme";
const REPORT: &str = "https://github.com/raphael0002/loomis-downloads/issues";

const TIPS: [&str; 12] = [
    "Press Ctrl+K to find any task, page or action.",
    "Press C to create a task from anywhere in a project.",
    "Press T to start or stop the timer on the open task.",
    "Ctrl+B switches between the list and the board.",
    "Press F to filter tasks, then Ctrl+Shift+V to keep the filter as a view.",
    "Press X to select tasks, then change all of them at once.",
    "Ctrl+Z takes back your last change, a deleted task too.",
    "Press S for the status and P for the priority of a task.",
    "Press G then H to go home, and G then C to open the chat.",
    "Ctrl+Shift+L switches between light and dark.",
    "Ctrl+1 to Ctrl+9 open your first nine projects.",
    "Loomis works offline. Your changes go out when you are back.",
];

/// What is drawn at one moment; shares of the mark's size where they are lengths.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Pose {
    tile: f32,
    tile_alpha: f32,
    /// How far each half is from its place.
    apart: f32,
    halves_alpha: f32,
    words: f32,
    /// The light around the mark.
    glow: f32,
}

const STILL: Pose = Pose {
    tile: 1.,
    tile_alpha: 1.,
    apart: 0.,
    halves_alpha: 1.,
    words: 1.,
    glow: 0.5,
};

/// From 0 at second `from` to 1 at second `to`, quick first and soft at the end.
fn part(at: f32, from: f32, to: f32) -> f32 {
    motion::ease_standard(((at - from) / (to - from)).clamp(0., 1.))
}

fn pose(at: f32) -> Pose {
    let waits = (at - TOGETHER).max(0.);
    let breath = (1. - (2. * PI * waits / BREATH).cos()) / 2.;
    Pose {
        tile: motion::lerp(0.78, 1., part(at, 0., 0.42)),
        tile_alpha: part(at, 0., 0.22),
        apart: motion::lerp(0.34, 0., part(at, 0.1, TOGETHER)) + 0.035 * breath,
        halves_alpha: part(at, 0.1, 0.34),
        words: part(at, 0.3, 0.62),
        glow: part(at, 0.2, TOGETHER) * (0.5 + 0.5 * breath),
    }
}

/// The one app window's content: the start screen, and [`Shell`] once it is there.
pub(crate) struct Start {
    shell: Option<Entity<Shell>>,
    began: Instant,
    /// Since when it fades; gone once that is over.
    leaves: Option<Instant>,
    gone: bool,
    tip: &'static str,
    /// The version that is put in place instead of opening.
    updating: Option<Version>,
    _opening: Task<()>,
}

/// What a start finds on the disk.
enum Found {
    Update(Installer, PathBuf),
    Session(Box<Loaded>),
}

impl Start {
    pub(crate) fn new(profile: Profile, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // Nothing else draws it again where nothing may move.
        cx.spawn(async move |this, cx| {
            let late = Duration::from_secs_f32(LATE);
            cx.background_executor().timer(late).await;
            this.update(cx, |_, cx| cx.notify()).ok();
        })
        .detach();
        Self {
            shell: None,
            began: cx.background_executor().now(),
            leaves: None,
            gone: false,
            tip: tip(std::time::SystemTime::now()),
            updating: None,
            _opening: Self::open(profile, window, cx),
        }
    }

    fn open(profile: Profile, window: &mut Window, cx: &mut Context<Self>) -> Task<()> {
        let looking = cx.background_spawn(async move {
            let updates = Updates::new();
            let waits = updates
                .as_ref()
                .and_then(|new| updates::at_start(new, &profile.dir));
            let found = match waits {
                Some((installer, file)) => Found::Update(installer, file),
                None => Found::Session(Box::new(Loaded::of(&profile))),
            };
            (profile, updates, found)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (profile, updates, found) = looking.await;
            let loaded = match found {
                Found::Session(loaded) => *loaded,
                Found::Update(installer, file) => {
                    let version = installer.version();
                    let told = this.update(cx, |this, cx| {
                        this.updating = Some(version);
                        cx.notify();
                        this.still_to(LEAST, cx)
                    });
                    let Ok(wait) = told else { return };
                    cx.background_executor().timer(wait).await;
                    let (dir, name) = (profile.dir.clone(), profile.name.clone());
                    let page = format!("update {version}\n");
                    let started = cx
                        .background_spawn(async move {
                            updates::put_in(&dir, &page, (&installer, &file), &name)
                        })
                        .await;
                    if started.is_ok() {
                        return updates::closes(cx).await;
                    }
                    let read = cx.background_spawn(async move {
                        let loaded = Loaded::of(&profile);
                        (profile, loaded)
                    });
                    let (profile, loaded) = read.await;
                    this.update(cx, |this, _| this.updating = None).ok();
                    return Self::show(this, profile, updates, loaded, cx).await;
                }
            };
            Self::show(this, profile, updates, loaded, cx).await;
        })
    }

    /// How long until it has been here for `seconds`; no time where nothing may move.
    fn still_to(&self, seconds: f32, cx: &Context<Self>) -> Duration {
        if cx.reduce_motion() {
            return Duration::ZERO;
        }
        let here = cx.background_executor().now() - self.began;
        Duration::from_secs_f32(seconds).saturating_sub(here)
    }

    /// Builds the workspace behind the mark, then fades into it.
    async fn show(
        this: gpui_kit::WeakEntity<Self>,
        profile: Profile,
        updates: Option<Updates>,
        loaded: Loaded,
        cx: &mut gpui_kit::AsyncWindowContext,
    ) {
        let Ok(wait) = this.update(cx, |this, cx| this.still_to(TOGETHER, cx)) else {
            return;
        };
        cx.background_executor().timer(wait).await;
        let built = this.update_in(cx, |this, window, cx| {
            if let Some(updates) = updates {
                updates::install(updates, &profile, cx);
            }
            this.shell = Some(cx.new(|cx| {
                Shell::watch_links(profile.dir.clone(), window, cx);
                Shell::with(profile, loaded, window, cx)
            }));
            cx.notify();
            this.still_to(LEAST, cx)
        });
        let Ok(wait) = built else { return };
        cx.background_executor().timer(wait).await;
        let leaves = this.update(cx, |this, cx| {
            this.leaves = Some(cx.background_executor().now());
            cx.notify();
        });
        if leaves.is_ok() {
            cx.background_executor()
                .timer(Duration::from_secs_f32(OUT))
                .await;
            this.update(cx, |this, cx| {
                this.gone = true;
                cx.notify();
            })
            .ok();
        }
    }

    fn front(&self, window: &Window, cx: &Context<Self>) -> Stateful<Div> {
        let p = theme::palette(cx);
        let now = cx.background_executor().now();
        let at = (now - self.began).as_secs_f32();
        let fades = self
            .leaves
            .map_or(0., |since| (now - since).as_secs_f32() / OUT);
        let fades = motion::ease_standard(fades.clamp(0., 1.));
        let drawn = if cx.reduce_motion() {
            STILL
        } else {
            window.request_animation_frame();
            pose(at)
        };
        let said: SharedString = match self.updating {
            Some(version) => format!("Updating to Loomis {version}\u{2026}").into(),
            None => "Starting Loomis".into(),
        };
        let words = div()
            .id("starting")
            .role(Role::Status)
            .aria_label(said.clone())
            .mt(px(26.))
            .h(px(28.))
            .opacity(drawn.words)
            .relative()
            .top(px(8. * (1. - drawn.words)));
        let words = match self.updating {
            Some(_) => words
                .text_size(px(14.))
                .text_color(p.text_muted)
                .child(said),
            None => words
                .text_size(px(20.))
                .font_weight(FontWeight::SEMIBOLD)
                .child("Loomis"),
        };
        div()
            .id("start")
            .absolute()
            .inset_0()
            .opacity(1. - fades)
            .when(self.leaves.is_none(), InteractiveElement::occlude)
            .flex()
            .flex_col()
            .bg(p.canvas)
            .text_color(p.text)
            .font_family(theme::FONT)
            .text_size(px(13.))
            .line_height(relative(1.4))
            .child(chrome::bare(window, &p))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .child(mark(&drawn, 1. + 0.08 * fades))
                    .child(words),
            )
            .child(self.foot(&p, drawn.words, at >= LATE && !self.gone))
    }

    fn foot(&self, p: &Palette, alpha: f32, late: bool) -> Div {
        let link = |id: &'static str, label: &'static str, page: &'static str| {
            let over = p.text;
            div()
                .id(id)
                .role(Role::Link)
                .aria_label(label)
                .tab_index(0)
                .px(px(6.))
                .py(px(4.))
                .rounded(px(6.))
                .border_1()
                .border_color(gpui_kit::transparent_black())
                .clickable()
                .text_color(p.text_muted)
                .hover(move |link| link.text_color(over))
                .focus_visible(|link| link.border_color(FOCUS_RING))
                .on_click(move |_, _, _| {
                    open_browser(page).ok();
                })
                .child(label)
        };
        let (head, tip) = if late {
            (
                "STILL STARTING",
                "This takes longer than it should. The help page has what to try.",
            )
        } else {
            ("DID YOU KNOW", keys::hint(self.tip))
        };
        div()
            .flex_none()
            .pb(px(30.))
            .px(px(24.))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.))
            .opacity(alpha)
            .child(
                div()
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.text_muted)
                    .child(head),
            )
            .child(
                div()
                    .id("start-tip")
                    .role(Role::Label)
                    .aria_label(tip)
                    .max_w(px(460.))
                    .text_center()
                    .text_size(px(13.5))
                    .child(tip),
            )
            .child(
                div()
                    .mt(px(10.))
                    .flex()
                    .gap(px(10.))
                    .text_size(px(12.5))
                    .child(link("start-help", "Help", HELP))
                    .child(link("start-report", "Report a problem", REPORT)),
            )
    }
}

/// The mark `seconds` after it began to come together, or as it rests.
#[cfg(windows)]
pub(crate) fn mark_at(seconds: Option<f32>) -> Div {
    mark(&seconds.map_or(STILL, pose), 1.)
}

/// Another one each start.
fn tip(now: std::time::SystemTime) -> &'static str {
    let since = now.duration_since(std::time::UNIX_EPOCH);
    let second = since.map_or(0, |since| since.as_secs());
    TIPS[usize::try_from(second).unwrap_or(0) % TIPS.len()]
}

/// The mark on its tile, its two halves on their way to each other, in a box that never changes
/// its size.
fn mark(pose: &Pose, grown: f32) -> Div {
    const SIZE: f32 = 104.;
    let side = SIZE * pose.tile * grown;
    let inset = px((SIZE - side) / 2.);
    let half = |icon: Icon, way: f32| {
        svg()
            .path(icon.path())
            .absolute()
            .left(px(side * pose.apart * way))
            .top(px(side * pose.apart * way))
            .size(px(side))
            .text_color(gpui_kit::white().opacity(pose.halves_alpha))
    };
    let light = gpui_kit::BoxShadow {
        color: gpui_kit::Hsla::from(theme::BRAND[1]).opacity(0.42 * pose.glow),
        blur_radius: px(44.),
        spread_radius: px(-4.),
        offset: gpui_kit::point(px(0.), px(14.)),
        inset: false,
    };
    div().relative().flex_none().size(px(SIZE)).child(
        div()
            .absolute()
            .left(inset)
            .top(inset)
            .size(px(side))
            .rounded(px(side * 0.23))
            .opacity(pose.tile_alpha)
            .shadow(vec![light])
            .bg(linear_gradient(
                135.,
                linear_color_stop(theme::BRAND[0], 0.),
                linear_color_stop(theme::BRAND[1], 1.),
            ))
            .overflow_hidden()
            .child(half(Icon::MarkLeft, -1.))
            .child(half(Icon::MarkRight, 1.)),
    )
}

impl Render for Start {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .relative()
            .children(self.shell.clone())
            .when(!self.gone, |root| root.child(self.front(window, cx)))
    }
}

#[cfg(test)]
mod tests;
