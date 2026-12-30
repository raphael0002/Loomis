//! Before anything is shown: which screen or window, and how this person looks in the camera.
use std::sync::Arc;

use domain::Show;
use gpui_kit::{
    AnyElement, ClickEvent, Context, Div, FocusHandle, FontWeight, KeyDownEvent, ObjectFit, Role,
    SharedString, Stateful, Subscription, Task, Toggled, Window, div, img, prelude::*,
    transparent_black,
};
use voice::{Camera, Device, Film, Kind, NotShown, Offer, Pictures, Preview, Share, Source, Style};

use super::{
    super::{Workspace, list, people::kit},
    films::{self, Shot},
    show, tile,
};
use crate::{
    components::{scroller::Scroller, segmented},
    icons::Icon,
    motion,
    scale::px,
    theme,
    ui::{
        self,
        tokens::{self, FOCUS_RING, PageColors},
    },
};

/// How wide the dialogs are, and the pictures in them.
const SCREENS: f32 = 760.;
const CAMERA: f32 = 520.;
const CARD: (f32, f32) = (350., 191.);

/// What the camera's preview is known by here; nobody else sees it.
const NOBODY: domain::UserId = domain::UserId::from_uuid(uuid::Uuid::nil());

/// The keys that work in the dialogs; no shortcut works behind them.
const KEYS: [&str; 6] = ["tab", "enter", "space", "escape", "left", "right"];

/// A screen or window that can be chosen.
struct Offered {
    source: Source,
    title: SharedString,
    shot: Option<Shot>,
}

struct Picking {
    /// What is listed.
    tab: Kind,
    tabs: [FocusHandle; 2],
    offers: Vec<Offered>,
    chosen: Option<Source>,
    /// Still looking for more.
    looks: bool,
    _finds: Task<()>,
}

struct Trying {
    preview: Preview,
    shot: Option<Shot>,
    cameras: Vec<Device>,
    /// The one that was chosen, by its id.
    device: Option<String>,
    failed: Option<NotShown>,
    /// It is on its way into the call.
    goes: bool,
    /// Whether from now on it goes on without this question.
    always: bool,
    _finds: Task<()>,
    /// Takes in what the preview sees.
    follow: Task<()>,
}

enum What {
    Screen(Picking),
    Camera(Trying),
}

pub(super) struct Choosing {
    what: What,
    ends: kit::Ends,
    /// What had the keyboard before.
    back: Option<FocusHandle>,
    _keys: Subscription,
}

impl Workspace {
    fn choose(&mut self, what: What, window: &mut Window, cx: &mut Context<Self>) {
        let here = window.window_handle();
        let keys = cx.intercept_keystrokes(move |event, window, cx| {
            let pressed = &event.keystroke;
            let answers = KEYS.contains(&pressed.key.as_str())
                && !(pressed.modifiers.secondary(cx) || pressed.modifiers.alt);
            if window.window_handle() == here && !answers {
                cx.stop_propagation();
            }
        });
        let ends = kit::Ends::new(cx);
        let back = window.focused(cx);
        ends.first.focus(window, cx);
        self.calls.choosing = Some(Choosing {
            what,
            ends,
            back,
            _keys: keys,
        });
        cx.notify();
    }

    /// True if a dialog was open; nothing comes of it.
    pub(in crate::views) fn close_choice(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let back = (self.calls.choosing.as_ref()).and_then(|open| open.back.clone());
        let open = self.calls.choosing.is_some();
        // The camera is on its way into the call, and this person thought better of it.
        let goes = matches!(self.choice(), Some(What::Camera(trying)) if trying.goes);
        self.close_showing(cx);
        if goes {
            self.stop_camera(cx);
        }
        if let Some(back) = back {
            back.focus(window, cx);
        }
        open
    }

    pub(in crate::views) fn close_showing(&mut self, cx: &mut Context<Self>) {
        let Some(open) = self.calls.choosing.take() else {
            return;
        };
        let shots: Vec<Shot> = match open.what {
            What::Screen(picking) => (picking.offers.into_iter())
                .filter_map(|offer| offer.shot)
                .collect(),
            What::Camera(trying) => trying.shot.into_iter().collect(),
        };
        for shot in shots {
            cx.drop_image(shot.image, None);
        }
        cx.notify();
    }

    fn choice(&mut self) -> Option<&mut What> {
        self.calls.choosing.as_mut().map(|open| &mut open.what)
    }

    /// Asks which screen or window to share.
    pub(super) fn pick_screen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut offers = (self.calls.sound.offers)();
        let finds = cx.spawn(async move |this, cx| {
            while let Some(offer) = offers.recv().await {
                let shown = cx.background_executor().spawn(async move {
                    let Offer {
                        source,
                        title,
                        picture,
                    } = offer;
                    (source, title, picture.and_then(Shot::new))
                });
                let shown = shown.await;
                let told = this.update(cx, |this, cx| this.offered(shown, cx));
                if told.is_err() {
                    return;
                }
            }
            // The window may be gone.
            let _ = this.update(cx, |this, cx| {
                if let Some(What::Screen(picking)) = this.choice() {
                    picking.looks = false;
                    cx.notify();
                }
            });
        });
        let now = self.calls.share.map(|share| share.source);
        let picking = Picking {
            tab: now.map_or(Kind::Window, |now| now.kind),
            tabs: [(); 2].map(|()| cx.focus_handle().tab_stop(true)),
            offers: Vec::new(),
            chosen: now,
            looks: true,
            _finds: finds,
        };
        self.choose(What::Screen(picking), window, cx);
    }

    /// First by its name, then with its picture.
    fn offered(
        &mut self,
        (source, title, shot): (Source, String, Option<Shot>),
        cx: &mut Context<Self>,
    ) {
        let Some(What::Screen(picking)) = self.choice() else {
            return;
        };
        if let Some(known) = (picking.offers.iter_mut()).find(|offer| offer.source == source) {
            known.shot = shot;
        } else {
            let screens = picking.offers.iter();
            let screens = screens.filter(|offer| offer.source.kind == Kind::Screen);
            let title = match (source.kind, title.trim()) {
                (Kind::Screen, _) => format!("Screen {}", screens.count() + 1),
                (Kind::Window, title) => title.to_owned(),
            };
            picking.offers.push(Offered {
                source,
                title: title.into(),
                shot,
            });
        }
        cx.notify();
    }

    fn list_offers(&mut self, kind: Kind, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(What::Screen(picking)) = self.choice() {
            picking.tab = kind;
            let at = KINDS.iter().position(|(each, ..)| *each == kind);
            if let Some(focus) = at.and_then(|at| picking.tabs.get(at)) {
                focus.focus(window, cx);
            }
            cx.notify();
        }
    }

    fn share_chosen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(What::Screen(picking)) = self.choice() else {
            return;
        };
        let Some(source) = picking.chosen else {
            return;
        };
        let found = picking.offers.iter().find(|offer| offer.source == source);
        let title = found.map_or_else(String::new, |offer| offer.title.to_string());
        let share = Share {
            source,
            style: self.calls.how.style,
            sound: self.calls.sound.shares && self.calls.how.loud,
        };
        self.close_choice(window, cx);
        if self.calls.share.is_some() {
            self.share_other(share, &title, cx);
        } else {
            self.share(share, title, cx);
        }
    }

    /// Shows this person what their camera sees, before anybody else does.
    pub(super) fn try_camera(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let device = self.prefs.calls().camera.clone();
        let cameras = Arc::clone(&self.calls.sound.cameras);
        let finds = cx.spawn(async move |this, cx| {
            let look = cx.background_executor();
            let found = look.spawn(async move { cameras() }).await;
            // The window may be gone.
            let _ = this.update(cx, |this, cx| {
                if let Some(What::Camera(trying)) = this.choice() {
                    trying.cameras = found;
                    cx.notify();
                }
            });
        });
        let (preview, follow) = self.film_preview(NOBODY, device.clone(), cx);
        let trying = Trying {
            preview,
            shot: None,
            cameras: Vec::new(),
            device,
            failed: None,
            goes: false,
            always: false,
            _finds: finds,
            follow,
        };
        self.choose(What::Camera(trying), window, cx);
    }

    /// Turns the camera on without a question. It runs while the server is still asked for the
    /// place, so that this person sees themselves at once.
    pub(super) fn start_camera(&mut self, cx: &mut Context<Self>) {
        let device = self.prefs.calls().camera.clone();
        let me = self.engine.model().me();
        self.calls.warm = Some(self.film_preview(me, device.clone(), cx));
        self.turn_camera_on(Camera { device }, cx);
        cx.notify();
    }

    /// Runs a camera that only this person sees: in the dialog, or on the tile of `who`.
    fn film_preview(
        &self,
        who: domain::UserId,
        device: Option<String>,
        cx: &Context<Self>,
    ) -> (Preview, Task<()>) {
        let film = Film {
            who,
            show: Show::Camera,
        };
        let preview = (self.calls.sound.preview)(film, device);
        let (pictures, mut ended) = (preview.pictures(), preview.ended());
        let follow = cx.spawn(async move |this, cx| {
            let seen = this.clone();
            let shows = show_preview(&pictures, film, seen, cx.clone());
            let over = async {
                let why = ended.wait_for(Option::is_some).await.ok()?;
                *why
            };
            let why = tokio::select! {
                () = shows => return,
                why = over => why,
            };
            // Without a reason it was replaced or went into the call.
            let Some(why) = why else { return };
            let _ = this.update(cx, |this, cx| {
                if who != NOBODY {
                    this.stop_camera(cx);
                    this.show_toast(show::ended(Show::Camera, None, why), cx);
                } else if let Some(What::Camera(trying)) = this.choice() {
                    trying.failed = Some(why);
                    cx.notify();
                }
            });
        });
        (preview, follow)
    }

    fn seen(&mut self, film: Film, shot: Shot, cx: &mut Context<Self>) {
        if film.who != NOBODY {
            return self.films_came(vec![(film, shot)], cx);
        }
        let Some(What::Camera(trying)) = self.choice() else {
            return;
        };
        if let Some(old) = trying.shot.replace(shot) {
            cx.drop_image(old.image, None);
        }
        cx.notify();
    }

    fn take_camera(&mut self, device: Option<String>, cx: &mut Context<Self>) {
        let (preview, follow) = self.film_preview(NOBODY, device.clone(), cx);
        if let Some(What::Camera(trying)) = self.choice() {
            trying.preview = preview;
            trying.follow = follow;
            trying.device.clone_from(&device);
            trying.failed = None;
        }
        self.change_calls(|calls| calls.camera = device, cx);
    }

    fn camera_goes(&mut self, cx: &mut Context<Self>) {
        let Some(What::Camera(trying)) = self.choice() else {
            return;
        };
        if trying.goes || trying.failed.is_some() {
            return;
        }
        trying.goes = true;
        let (device, always) = (trying.device.clone(), trying.always);
        if always {
            self.change_calls(|calls| calls.camera_at_once = true, cx);
        }
        self.turn_camera_on(Camera { device }, cx);
        cx.notify();
    }

    /// The camera is in the call now, or could not get there.
    pub(super) fn camera_arrived(&mut self, there: bool, cx: &mut Context<Self>) {
        if self.calls.warm.take().is_some() && !there {
            self.follow_films(cx);
        }
        let Some(What::Camera(trying)) = self.choice() else {
            return;
        };
        if there {
            self.close_showing(cx);
        } else {
            trying.goes = false;
            cx.notify();
        }
    }
}

/// Hands over the pictures of the preview, the newest when there is time.
async fn show_preview(
    pictures: &Pictures,
    film: Film,
    this: gpui_kit::WeakEntity<Workspace>,
    mut cx: gpui_kit::AsyncApp,
) {
    loop {
        let mut came = pictures.next().await;
        let Some(frame) = came.remove(&film) else {
            continue;
        };
        let room = this.read_with(&cx, |this, _| this.calls.films.room(film));
        let Ok(room) = room else { return };
        let made = cx.background_executor();
        let made = made.spawn(async move { films::shot(film, &frame, room) });
        let Some(shot) = made.await else {
            continue;
        };
        if this
            .update(&mut cx, |this, cx| this.seen(film, shot, cx))
            .is_err()
        {
            return;
        }
    }
}

/// The open dialog over the whole window.
pub(in crate::views) fn layer(
    this: &Workspace,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let open = this.calls.choosing.as_ref()?;
    let page = tokens::page(theme::palette(cx).mode);
    let (label, width, body) = match &open.what {
        What::Screen(picking) => {
            let shared = this.calls.share.is_some();
            let loud = this.calls.sound.shares.then_some(this.calls.how.loud);
            let how = (this.calls.how.style, loud, shared);
            let body = screens(picking, how, &open.ends, &page, cx);
            ("Share your screen", SCREENS, body)
        }
        What::Camera(trying) => {
            let body = camera(trying, &open.ends, &page, cx);
            ("Your camera", CAMERA, body)
        }
    };
    let dialog = kit::Dialog {
        id: "call-choose",
        label: label.into(),
        width,
        top: 0.1,
        stays: false,
    };
    Some(dialog.show(&open.ends, body, &page, window, cx))
}

fn title(text: &'static str, line: &'static str, page: &PageColors) -> Div {
    let name = div()
        .id("choose-title")
        .role(Role::Heading)
        .aria_label(text)
        .text_size(px(16.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text);
    let line = div().text_size(px(13.)).text_color(page.tx3).child(line);
    div()
        .flex_none()
        .px(px(20.))
        .pt(px(18.))
        .pb(px(12.))
        .flex()
        .flex_col()
        .gap(px(3.))
        .child(name)
        .child(line)
}

fn foot(page: &PageColors) -> Div {
    div()
        .flex_none()
        .px(px(20.))
        .py(px(14.))
        .border_t_1()
        .border_color(page.b1)
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.))
}

/// What can be shared, each with a small picture, and how it is sent.
fn screens(
    picking: &Picking,
    (style, loud, shared): (Style, Option<bool>, bool),
    ends: &kit::Ends,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let ready = picking.chosen.is_some();
    let share = |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
        this.share_chosen(window, cx);
    };
    let (name, line, go) = if shared {
        (
            "Share something else",
            "Everyone goes on watching while you change it.",
            "Switch",
        )
    } else {
        (
            "Share your screen",
            "Everyone in the call sees what you choose, until you stop.",
            "Share",
        )
    };
    let share = kit::primary("choose-share", go, page, share, cx)
        .track_focus(&ends.last)
        .when(!ready, |button| button.opacity(0.45).cursor_default())
        .child(go);
    let cancel = kit::button("choose-cancel", "Cancel", page, kit::close, cx)
        .track_focus(&ends.first)
        .child("Cancel");
    let tabs = tabs(picking, cx);
    let list = offers(picking, page, cx);
    div()
        .flex()
        .flex_col()
        .min_h_0()
        .child(title(name, line, page))
        .child(tabs)
        .child(list)
        .children(loud.map(|on| sound(picking.tab, on, page, cx)))
        .child(
            foot(page)
                .child(quality(style, page, cx))
                .child(div().flex_1())
                .child(cancel)
                .child(share),
        )
}

/// Whether what it plays is shared as well.
fn sound(tab: Kind, on: bool, page: &PageColors, cx: &mut Context<Workspace>) -> Div {
    let what = match tab {
        Kind::Window => "What this application plays. Nothing else is heard.",
        Kind::Screen => "Everything your computer plays, but not the voices of this call.",
    };
    let turn = |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| {
        this.calls.how.loud = !this.calls.how.loud;
        cx.notify();
    };
    let mark = if on { Icon::Voice } else { Icon::SpeakerOff };
    div()
        .flex_none()
        .px(px(20.))
        .py(px(12.))
        .border_t_1()
        .border_color(page.b1)
        .flex()
        .items_center()
        .gap(px(12.))
        .child(ui::icon(mark, 18., page.mu))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::MEDIUM)
                        .child("Share sound"),
                )
                .child(div().text_size(px(12.5)).text_color(page.mu).child(what)),
        )
        .child(kit::switch(
            "choose-sound",
            "Share sound",
            on,
            page,
            turn,
            cx,
        ))
}

/// What a kind of offer is called, and its test selector.
const KINDS: [(Kind, &str, &str); 2] = [
    (Kind::Window, "Applications", "choose-windows"),
    (Kind::Screen, "Screens", "choose-screens"),
];

/// Applications or screens. The arrow keys change over, as in every row of tabs.
fn tabs(picking: &Picking, cx: &mut Context<Workspace>) -> Div {
    let mode = theme::palette(cx).mode;
    let each = KINDS.into_iter().zip(&picking.tabs);
    let each = each.map(|((kind, name, id), focus)| {
        let on = picking.tab == kind;
        segmented::tab(id.into(), name, on, focus, segmented::Size::Large, mode)
            .on_click(cx.listener(move |this, _, window, cx| this.list_offers(kind, window, cx)))
            .child(name)
    });
    let each: Vec<_> = each.collect();
    let other = match picking.tab {
        Kind::Window => Kind::Screen,
        Kind::Screen => Kind::Window,
    };
    let track = segmented::track(
        "choose-kinds",
        "What to share",
        segmented::Size::Large,
        mode,
    )
    .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
        if matches!(event.keystroke.key.as_str(), "left" | "right") {
            cx.stop_propagation();
            this.list_offers(other, window, cx);
        }
    }))
    .children(each);
    div()
        .flex_none()
        .px(px(20.))
        .pb(px(12.))
        .flex()
        .child(track)
}

fn offers(picking: &Picking, page: &PageColors, cx: &mut Context<Workspace>) -> Scroller {
    let listed = picking.offers.iter().enumerate();
    let listed = listed.filter(|(_, offer)| offer.source.kind == picking.tab);
    let cards: Vec<_> = listed
        .map(|(at, offer)| card(at, offer, picking.chosen == Some(offer.source), page, cx))
        .collect();
    let nothing = cards.is_empty().then(|| {
        let text = match (picking.looks, picking.tab) {
            (true, Kind::Window) => "Looking for your open windows\u{2026}",
            (true, Kind::Screen) => "Looking for your screens\u{2026}",
            (false, Kind::Window) => "No application has a window open.",
            (false, Kind::Screen) => "There is no screen to share.",
        };
        div()
            .id("choose-nothing")
            .role(Role::Status)
            .aria_label(text)
            .w_full()
            .py(px(48.))
            .text_center()
            .text_size(px(13.5))
            .text_color(page.mu)
            .child(text)
    });
    Scroller::new("choose-list", Role::List, "What you can share", page.menu)
        .fill()
        .px(px(20.))
        .pb(px(16.))
        .flex()
        .flex_wrap()
        .content_start()
        .gap(px(10.))
        .children(cards)
        .children(nothing)
}

fn card(
    at: usize,
    offer: &Offered,
    chosen: bool,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let (source, hov) = (offer.source, page.hov);
    let picture = match &offer.shot {
        Some(shot) => tile::whole(shot).into_any_element(),
        None => ui::icon(Icon::ScreenShare, 22., page.mu2).into_any_element(),
    };
    let id = SharedString::from(format!("choose-{at}"));
    let selector = id.to_string();
    let press = cx.listener(move |this, event: &ClickEvent, window, cx| {
        if let Some(What::Screen(picking)) = this.choice() {
            picking.chosen = Some(source);
            cx.notify();
        }
        if event.click_count() > 1 {
            this.share_chosen(window, cx);
        }
    });
    let picture = div()
        .relative()
        .w_full()
        .h(px(CARD.1))
        .rounded(px(8.))
        .bg(page.soft)
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center()
        .child(picture);
    let name = div()
        .px(px(3.))
        .truncate()
        .text_size(px(12.5))
        .text_color(page.tx2)
        .child(offer.title.clone());
    div()
        .id(id)
        .debug_selector(move || selector)
        .role(Role::Button)
        .aria_label(offer.title.clone())
        .aria_selected(chosen)
        .tab_index(0)
        .w(px(CARD.0))
        .p(px(5.))
        .rounded(px(12.))
        .border_2()
        .border_color(if chosen {
            page.acc_fill
        } else {
            transparent_black().into()
        })
        .cursor_pointer()
        .hover(move |card| card.bg(hov))
        .active(|card| card.opacity(tokens::PRESSED))
        .focus_visible(|card| card.border_color(FOCUS_RING))
        .on_click(press)
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(picture)
        .child(name)
}

/// What the picture is to be good at.
fn quality(style: Style, page: &PageColors, cx: &mut Context<Workspace>) -> Div {
    let choice = |id: &'static str, label: &'static str, each: Style, cx: &mut Context<_>| {
        let on = style == each;
        div()
            .id(id)
            .debug_selector(move || id.to_owned())
            .role(Role::RadioButton)
            .aria_label(label)
            .aria_selected(on)
            .tab_index(0)
            .h(px(30.))
            .px(px(11.))
            .rounded(px(8.))
            .border_1()
            .border_color(transparent_black())
            .flex()
            .items_center()
            .text_size(px(12.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(if on { page.tx } else { page.tx3 })
            .when(on, |choice| choice.bg(page.seg_on))
            .cursor_pointer()
            .active(|choice| choice.opacity(tokens::PRESSED))
            .focus_visible(|choice| choice.border_color(FOCUS_RING))
            .on_click(cx.listener(move |this: &mut Workspace, _, _, cx| {
                this.calls.how.style = each;
                cx.notify();
            }))
            .child(label)
    };
    div()
        .p(px(3.))
        .rounded(px(10.))
        .bg(page.seg)
        .flex()
        .child(choice("choose-text", "Sharp text", Style::Text, cx))
        .child(choice("choose-video", "Smooth video", Style::Video, cx))
}

/// What the camera sees, as in a mirror, and which one it is.
fn camera(
    trying: &Trying,
    ends: &kit::Ends,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let go = |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
        this.camera_goes(cx);
    };
    let label = if trying.goes {
        "Turning on\u{2026}"
    } else {
        "Turn on camera"
    };
    let ready = !trying.goes && trying.failed.is_none();
    let go = kit::primary("choose-camera", label, page, go, cx)
        .track_focus(&ends.last)
        .when(!ready, |button| button.opacity(0.45).cursor_default())
        .child(label);
    let cancel = kit::button("choose-cancel", "Cancel", page, kit::close, cx)
        .track_focus(&ends.first)
        .child("Cancel");
    div()
        .flex()
        .flex_col()
        .child(title(
            "Your camera",
            "Only you see this. Others see you once you turn it on.",
            page,
        ))
        .child(mirror(trying, page))
        .children(cameras(trying, page, cx))
        .child(always(trying, page, cx))
        .child(foot(page).mt(px(16.)).justify_end().child(cancel).child(go))
}

fn mirror(trying: &Trying, page: &PageColors) -> Stateful<Div> {
    let inside = match (&trying.failed, &trying.shot) {
        (Some(why), _) => {
            let text = show::ended(Show::Camera, None, *why);
            div()
                .id("choose-trouble")
                .role(Role::Alert)
                .aria_label(text)
                .px(px(32.))
                .text_center()
                .text_size(px(13.5))
                .text_color(page.tx3)
                .child(text)
                .into_any_element()
        }
        (None, Some(shot)) => img(shot.image.clone())
            .size_full()
            .object_fit(ObjectFit::Cover)
            .into_any_element(),
        (None, None) => motion::pulse(10., page.mu2, page.b2).into_any_element(),
    };
    div()
        .id("choose-seen")
        .role(Role::Image)
        .aria_label("What your camera sees")
        .mx(px(20.))
        .h(px((CAMERA - 40.) * 9. / 16.))
        .rounded(px(12.))
        .bg(page.soft)
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center()
        .child(inside)
}

/// That this question is not asked again.
fn always(trying: &Trying, page: &PageColors, cx: &mut Context<Workspace>) -> Div {
    let on = trying.always;
    let label = "Always turn on my camera without asking";
    let press = |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
        if let Some(What::Camera(trying)) = this.choice() {
            trying.always = !trying.always;
            cx.notify();
        }
    };
    let hov = page.hov;
    let tick = kit::pressable("choose-always".into(), label.into(), press, cx)
        .role(Role::CheckBox)
        .aria_toggled(Toggled::from(on))
        .h(px(32.))
        .px(px(8.))
        .rounded(px(8.))
        .border_1()
        .border_color(transparent_black())
        .font_weight(FontWeight::NORMAL)
        .text_color(page.tx2)
        .hover(move |row| row.bg(hov))
        .child(list::tick_box(Toggled::from(on), page))
        .child(label);
    // Its box stands under the edge of the picture.
    div().px(px(12.)).pt(px(10.)).flex().child(tick)
}

/// The cameras, when there is a choice.
fn cameras(trying: &Trying, page: &PageColors, cx: &mut Context<Workspace>) -> Option<Div> {
    if trying.cameras.len() < 2 {
        return None;
    }
    let known = (trying.device.as_ref())
        .and_then(|id| trying.cameras.iter().position(|camera| camera.id == *id))
        .unwrap_or(0);
    let each = trying.cameras.iter().enumerate().map(|(at, device)| {
        let id = device.id.clone();
        let take = move |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
            this.take_camera(Some(id.clone()), cx);
        };
        let name = SharedString::from(device.name.clone());
        kit::button(format!("choose-camera-{at}"), name.clone(), page, take, cx)
            .aria_selected(at == known)
            .h(px(30.))
            .when(at == known, |button| button.bg(page.sel))
            .child(name)
    });
    let each: Vec<_> = each.collect();
    let row = div().px(px(20.)).pt(px(12.)).flex().flex_wrap();
    Some(row.gap(px(6.)).children(each))
}
