//! The design tokens of "App redesign v3" (docs/milestones/UX-01.md) for light and dark. The
//! palette is a GPUI global that follows the Windows light/dark setting unless `--theme` or the
//! title bar's toggle overrides it.
use domain::StatusCategory;
use std::borrow::Cow;

use crate::scale::px;
use gpui_kit::{
    App, AssetSource, Global, IntoElement, ParentElement, Pixels, Rgba, Role, SharedString, Styled,
    Window, WindowAppearance, div, linear_color_stop, linear_gradient, prelude::*, svg,
};

use crate::{
    icons::Icon,
    ui::{pictures, tokens},
};

pub(crate) mod wave;

/// The UI font, bundled; Windows falls back to Segoe UI Variable for missing glyphs.
pub(crate) const FONT: &str = "Geist";
/// IDs, figures, clocks and key caps.
pub(crate) const MONO: &str = "Geist Mono";

/// Static weights (400, 500, 600) of both families: DirectWrite draws a variable font at its
/// default weight only.
const FONT_FILES: [&[u8]; 6] = [
    include_bytes!("../assets/Geist-Regular.ttf"),
    include_bytes!("../assets/Geist-Medium.ttf"),
    include_bytes!("../assets/Geist-SemiBold.ttf"),
    include_bytes!("../assets/GeistMono-Regular.ttf"),
    include_bytes!("../assets/GeistMono-Medium.ttf"),
    include_bytes!("../assets/GeistMono-SemiBold.ttf"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Dark,
    Light,
}

/// A mode chosen on the command line or with the title bar's toggle; without it the window's
/// appearance decides.
pub(crate) struct Forced(pub(crate) Mode);

impl Global for Forced {}

/// What the theme goes by, as Settings offers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Look {
    Light,
    Dark,
    Computer,
}

impl Look {
    pub(crate) const ALL: [Self; 3] = [Self::Light, Self::Dark, Self::Computer];

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Light => "Light",
            Self::Dark => "Dark",
            Self::Computer => "Match my computer",
        }
    }

    pub(crate) const fn modes(self) -> &'static [Mode] {
        match self {
            Self::Light => &[Mode::Light],
            Self::Dark => &[Mode::Dark],
            Self::Computer => &[Mode::Light, Mode::Dark],
        }
    }
}

pub(crate) fn look(cx: &App) -> Look {
    match cx.try_global::<Forced>() {
        Some(Forced(Mode::Light)) => Look::Light,
        Some(Forced(Mode::Dark)) => Look::Dark,
        None => Look::Computer,
    }
}

/// Changes to `look`, in a wave when the colours change by it.
pub(crate) fn choose(look: Look, window: &mut Window, cx: &mut App) {
    window.defer(cx, move |window, cx| {
        let forced = match look.modes() {
            [mode] => Some(*mode),
            _ => None,
        };
        wave::lead(forced, window, cx);
    });
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Palette {
    pub(crate) mode: Mode,
    /// The sidebar and the window behind the content.
    pub(crate) canvas: Rgba,
    /// The content area.
    pub(crate) surface: Rgba,
    /// Hover fills, segmented controls and fields.
    pub(crate) raised: Rgba,
    /// Hairlines between rows and around cards.
    pub(crate) border: Rgba,
    pub(crate) text: Rgba,
    pub(crate) text_muted: Rgba,
    pub(crate) text_faint: Rgba,
    pub(crate) accent: Rgba,
    pub(crate) accent_text: Rgba,
    pub(crate) on_accent: Rgba,
    pub(crate) danger: Rgba,
    /// The title bar, and its buttons under the pointer.
    pub(crate) bar: Rgba,
    /// Control outlines.
    pub(crate) border_strong: Rgba,
    /// Card outlines on hover and divider strokes.
    pub(crate) border_heavy: Rgba,
    /// Body text a step below `text`.
    pub(crate) text_2: Rgba,
    /// Primary buttons: near black in light, near white in dark.
    pub(crate) primary: Rgba,
    pub(crate) on_primary: Rgba,
    pub(crate) warn: Rgba,
    pub(crate) warn_bg: Rgba,
    pub(crate) bad: Rgba,
    pub(crate) bad_bg: Rgba,
    pub(crate) key: Rgba,
    /// Popovers and menus.
    pub(crate) popover: Rgba,
    /// The halo around the "Synced" dot.
    /// Window close button on hover.
    pub(crate) close: Rgba,
    /// Sidebar rows under the pointer, and the row that is open.
    pub(crate) hover: Rgba,
    pub(crate) active: Rgba,
    /// Cards on the canvas (the timer).
    pub(crate) card: Rgba,
    /// Avatars without a picture.
    pub(crate) avatar: Rgba,
    pub(crate) avatar_text: Rgba,
    /// The recessed track of a segmented control.
    pub(crate) well: Rgba,
    /// Status icons: backlog, todo, in progress, done, canceled.
    statuses: [Rgba; 5],
}

impl Global for Palette {}

/// The live dot and unread dots.
pub(crate) const LIVE: Rgba = hex_const(0x22_c5_5e);
pub(crate) const UNREAD: Rgba = hex_const(0xef_44_44);
/// Behind a white unread count: the reference's red is 3.8:1 with white, this is 4.8:1.
pub(crate) const UNREAD_FILL: Rgba = hex_const(0xdc_26_26);

impl Palette {
    /// Every colour comes from the design's tokens (`ui/tokens.rs`): the page set, plus the title
    /// bar's and the sidebar's where a field belongs to them.
    pub(crate) fn new(mode: Mode) -> Self {
        let (t, bar, side) = (
            tokens::page(mode),
            tokens::title_bar(mode),
            tokens::sidebar(mode),
        );
        let [todo, doing, _, done] = t.status_icons;
        Self {
            mode,
            canvas: t.page,
            surface: t.bg,
            raised: t.hov,
            border: t.b1,
            text: t.tx,
            text_muted: t.mu,
            text_faint: t.mu2,
            accent: t.acc_fill,
            accent_text: t.acc_tx,
            on_accent: tokens::WHITE,
            danger: t.bad,
            bar: bar.bar,
            border_strong: t.b2,
            border_heavy: t.b4,
            text_2: t.tx2,
            primary: t.pri,
            on_primary: t.onpri,
            warn: t.warn_fg,
            warn_bg: t.warn_bg,
            bad: t.bad_fg,
            bad_bg: t.bad_bg,
            key: bar.kbd,
            popover: bar.pop,
            close: tokens::CLOSE_HOVER,
            hover: t.hov,
            active: t.sel,
            card: t.card,
            avatar: side.av,
            avatar_text: side.av_fg,
            well: t.seg,
            // The design has no backlog or canceled colour: both take the faint grey.
            statuses: [t.mu2, todo, doing, done, t.mu2],
        }
    }

    /// The icon colour for `category`.
    pub(crate) fn status(&self, category: StatusCategory) -> Rgba {
        let [backlog, todo, doing, done, canceled] = self.statuses;
        match category {
            StatusCategory::Backlog => backlog,
            StatusCategory::Todo => todo,
            StatusCategory::InProgress => doing,
            StatusCategory::Done => done,
            StatusCategory::Canceled => canceled,
        }
    }
}

/// `0xRRGGBB`, opaque, usable in constants.
pub(crate) const fn hex_const(color: u32) -> Rgba {
    rgba(color, 1.0)
}

/// `0xRRGGBB` with `alpha`.
#[expect(
    clippy::cast_precision_loss,
    reason = "each channel is 0..=255, exact in f32"
)]
pub(crate) const fn rgba(color: u32, alpha: f32) -> Rgba {
    Rgba {
        r: ((color >> 16) & 0xff) as f32 / 255.,
        g: ((color >> 8) & 0xff) as f32 / 255.,
        b: (color & 0xff) as f32 / 255.,
        a: alpha,
    }
}

/// The current palette; dark until the first window has synced.
pub(crate) fn palette(cx: &App) -> Palette {
    match cx.try_global::<Palette>() {
        Some(p) => *p,
        None => Palette::new(Mode::Dark),
    }
}

/// The mode Windows asks for.
fn system(window: &Window) -> Mode {
    match window.appearance() {
        WindowAppearance::Dark | WindowAppearance::VibrantDark => Mode::Dark,
        WindowAppearance::Light | WindowAppearance::VibrantLight => Mode::Light,
    }
}

/// Picks the mode for `window` (forced, else its appearance), installs the palette and points the
/// component library (text inputs) at the same colours.
pub(crate) fn sync(window: &mut Window, cx: &mut App) {
    let forced = cx.try_global::<Forced>();
    let mode = forced.map_or_else(|| system(window), |forced| forced.0);
    if cx.try_global::<Palette>().is_some_and(|p| p.mode == mode) {
        return;
    }
    let p = Palette::new(mode);
    cx.set_global(p);
    let component_mode = match mode {
        Mode::Dark => gpui_kit::component::ThemeMode::Dark,
        Mode::Light => gpui_kit::component::ThemeMode::Light,
    };
    gpui_kit::component::Theme::change(component_mode, Some(window), cx);
    let theme = gpui_kit::component::Theme::global_mut(cx);
    theme.font_family = FONT.into();
    theme.mono_font_family = MONO.into();
    theme.background = p.surface.into();
    theme.foreground = p.text.into();
    theme.border = p.border_strong.into();
    theme.input = p.border_strong.into();
    // Focus is the design's #6366F1 in both modes (`.fld:focus`, the 2 px button ring).
    theme.ring = tokens::FOCUS_RING.into();
    theme.caret = p.text.into();
    theme.selection = p.accent.opacity(0.28).into();
    theme.muted = p.raised.into();
    theme.muted_foreground = p.text_muted.into();
    // Tables in Markdown.
    theme.table_head_foreground = p.text_muted.into();
    theme.popover = p.popover.into();
    theme.popover_foreground = p.text.into();
    theme.primary = p.primary.into();
    theme.primary_foreground = p.on_primary.into();
    theme.danger = p.danger.into();
    theme.danger_foreground = p.on_accent.into();
    // The design gives the main button no hover or press shade.
    theme.primary_hover = theme.primary;
    theme.primary_active = theme.primary;
    // Kit buttons read their own tokens, not `primary`.
    theme.button_primary = theme.primary;
    theme.button_primary_foreground = theme.primary_foreground;
    theme.button_primary_hover = theme.primary_hover;
    theme.button_primary_active = theme.primary_active;
    theme.accent = p.hover.into();
    theme.accent_foreground = p.text.into();
    theme.secondary = p.raised.into();
    theme.secondary_hover = p.hover.into();
    theme.secondary_active = p.border.into();
    theme.secondary_foreground = p.text.into();
    theme.colors.list = p.surface.into();
    theme.list_hover = p.raised.into();
    theme.list_active = p.raised.into();
    theme.list_active_border = p.accent.into();
    theme.link = p.accent_text.into();
    theme.link_hover = p.accent_text.into();
    theme.link_active = p.accent_text.into();
    theme.scrollbar_thumb = p.border_heavy.into();
    theme.scrollbar_thumb_hover = p.text_faint.into();
    // Kit components draw from tokens, which follow `colors` only when a theme loads: copy
    // every colour set above into them.
    theme.tokens = gpui_kit::component::ThemeTokens::from(theme.colors);
    crate::scale::tell_kit(crate::scale::get(), cx);
    cx.refresh_windows();
}

/// Starts the component library with the bundled fonts already named. Otherwise it looks up a
/// font no computer has, to learn what a missing one looks like: about 190 ms of every start.
pub(crate) fn init(cx: &mut App) {
    use gpui_kit::component::{Theme, ThemeRegistry};
    let mut theme = Theme::default();
    theme.font_family = FONT.into();
    theme.mono_font_family = MONO.into();
    cx.set_global(theme);
    gpui_kit::init(cx);
    // The library fills these in only when it makes the theme itself.
    let registry = ThemeRegistry::global(cx);
    let light = registry.default_light_theme().clone();
    let dark = registry.default_dark_theme().clone();
    let theme = Theme::global_mut(cx);
    theme.light_theme = light;
    theme.dark_theme = dark;
}

/// Registers the bundled fonts.
pub(crate) fn load_fonts(cx: &App) -> gpui_kit::Result<()> {
    cx.text_system()
        .add_fonts(FONT_FILES.iter().map(|&file| file.into()).collect())
}

/// Syncs the palette with `window` now and whenever its light/dark appearance changes.
pub(crate) fn follow(window: &mut Window, cx: &mut App) {
    sync(window, cx);
    window.observe_window_appearance(sync).detach();
}

/// Project colours new projects cycle through: the reference's indigo, teal, orange, pink and
/// zinc, then green.
pub(crate) const PROJECT_COLORS: [&str; 6] = [
    "#6366F1", "#0D9488", "#EA580C", "#DB2777", "#52525B", "#16A34A",
];

/// `#RRGGBB` to a color; anything else falls back to `fallback`.
pub(crate) fn hex(color: &str, fallback: Rgba) -> Rgba {
    color
        .strip_prefix('#')
        .filter(|digits| digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit()))
        .and_then(|digits| u32::from_str_radix(digits, 16).ok())
        .map_or(fallback, hex_const)
}

gpui_kit::assets::icon_assets!(
    ExtraIcons,
    [
        CircleDashed,
        Circle,
        CircleDot,
        Signal,
        SignalLow,
        SignalMedium,
        OctagonAlert,
        List,
        SquareKanban,
        ListFilter,
        Layers,
        ArrowUpDown,
        X,
        Bookmark,
        Trash,
        Pin,
        Clock,
        Archive,
        House,
        GitBranch,
        GitPullRequest,
        GitCommitHorizontal
    ]
);

/// The reference's icons, the component library's icons, and the status, priority and layout
/// icons the library does not bundle.
pub(crate) struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<Cow<'static, [u8]>>> {
        if let Some(bytes) = Icon::svg(path) {
            return Ok(Some(Cow::Borrowed(bytes)));
        }
        if let Some(look) = pictures::look_svg(path) {
            return Ok(Some(Cow::Owned(look)));
        }
        match ExtraIcons.load(path)? {
            Some(bytes) => Ok(Some(bytes)),
            None => gpui_kit::assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<SharedString>> {
        let mut paths = ExtraIcons.list(path)?;
        paths.extend(gpui_kit::assets::Assets.list(path)?);
        Ok(paths)
    }
}

/// How a workflow state draws: its category's glyph and colour, with the "In review" state set
/// apart as the design does (`Main.dc.html:330`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct StatusLook {
    pub(crate) category: StatusCategory,
    pub(crate) review: bool,
}

impl StatusLook {
    pub(crate) fn of(state: &protocol::StateRow) -> Self {
        Self {
            category: state.category,
            review: state.category == StatusCategory::InProgress
                && state.name == domain::REVIEW_STATE,
        }
    }

    /// Which of the design's four looks it takes: 0 to do (and backlog, canceled), 1 in
    /// progress, 2 in review, 3 done.
    pub(crate) const fn slot(self) -> usize {
        match self.category {
            StatusCategory::InProgress if self.review => 2,
            StatusCategory::InProgress => 1,
            StatusCategory::Done => 3,
            StatusCategory::Backlog | StatusCategory::Todo | StatusCategory::Canceled => 0,
        }
    }

    /// The glyph's colour.
    pub(crate) fn colour(self, p: &Palette) -> Rgba {
        if self.review {
            tokens::page(p.mode).status_icons[2]
        } else {
            p.status(self.category)
        }
    }
}

/// Status as shape and colour (never colour alone), 16 px, labelled for screen readers.
pub(crate) fn status_icon(
    id: impl Into<gpui_kit::ElementId>,
    look: StatusLook,
    cx: &App,
) -> impl IntoElement {
    status_icon_sized(id, look, 16., cx)
}

/// The same at `size` px: 18 over the Inbox's conversation (`Inbox.dc.html:81`).
pub(crate) fn status_icon_sized(
    id: impl Into<gpui_kit::ElementId>,
    look: StatusLook,
    size: f32,
    cx: &App,
) -> impl IntoElement {
    let (icon, label) = match look.category {
        StatusCategory::InProgress if look.review => (Icon::StatusReview, "In review"),
        StatusCategory::Backlog => (Icon::StatusBacklog, "Backlog"),
        StatusCategory::Todo => (Icon::StatusTodo, "To do"),
        StatusCategory::InProgress => (Icon::StatusDoing, "In progress"),
        StatusCategory::Done => (Icon::StatusDone, "Done"),
        StatusCategory::Canceled => (Icon::StatusCanceled, "Canceled"),
    };
    div()
        .id(id)
        .role(Role::Image)
        .aria_label(label)
        .flex_none()
        .child(
            svg()
                .path(icon.path())
                .size(px(size))
                .text_color(look.colour(&palette(cx))),
        )
}

/// Tabular figures, so IDs, times and money line up in columns.
pub(crate) fn tabular() -> gpui_kit::FontFeatures {
    static TABULAR: std::sync::OnceLock<gpui_kit::FontFeatures> = std::sync::OnceLock::new();
    TABULAR
        .get_or_init(|| gpui_kit::FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)])))
        .clone()
}

/// The colours of the Loomis tile, from its top left to its bottom right.
pub(crate) const BRAND: [Rgba; 2] = [hex_const(0x8b_7b_ff), hex_const(0x46_32_d9)];

/// The Loomis mark on its tile, as the app's icon shows it, the same in both themes.
pub(crate) fn logo(size: Pixels) -> impl IntoElement {
    let mark = if size < px(32.) {
        Icon::Mark
    } else {
        Icon::MarkLarge
    };
    div()
        .flex_none()
        .size(size)
        .rounded(size * 0.23)
        .bg(linear_gradient(
            135.,
            linear_color_stop(BRAND[0], 0.),
            linear_color_stop(BRAND[1], 1.),
        ))
        .child(
            svg()
                .path(mark.path())
                .size(size)
                .text_color(gpui_kit::white()),
        )
}

#[cfg(test)]
mod tests;

/// Up to two initials: "Ada Lovelace" is "AL", "ada" is "A".
pub(crate) fn initials(name: &str) -> String {
    name.split_whitespace()
        .filter_map(|word| word.chars().next())
        .take(2)
        .flat_map(char::to_uppercase)
        .collect()
}
