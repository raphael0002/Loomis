//! The design tokens of "App redesign v3" (docs/milestones/UX-01.md) for light and dark. The
//! palette is a GPUI global that follows the Windows light/dark setting unless `--theme` or the
//! title bar's toggle overrides it.
use domain::{Priority, StatusCategory};
use std::borrow::Cow;

use crate::scale::px;
use gpui_kit::{
    App, AssetSource, Global, IntoElement, ParentElement, Pixels, Rgba, Role, SharedString, Styled,
    Window, WindowAppearance, assets::IconName, div, prelude::*, svg,
};

use crate::icons::Icon;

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
    pub(crate) bar_hover: Rgba,
    /// Control outlines.
    pub(crate) border_strong: Rgba,
    /// Card outlines on hover and divider strokes.
    pub(crate) border_heavy: Rgba,
    /// Body text a step below `text`.
    pub(crate) text_2: Rgba,
    pub(crate) disabled: Rgba,
    /// Primary buttons: near black in light, near white in dark.
    pub(crate) primary: Rgba,
    pub(crate) on_primary: Rgba,
    pub(crate) warn: Rgba,
    pub(crate) warn_bg: Rgba,
    pub(crate) bad: Rgba,
    pub(crate) bad_bg: Rgba,
    pub(crate) info_bg: Rgba,
    pub(crate) key: Rgba,
    pub(crate) field: Rgba,
    pub(crate) field_on: Rgba,
    /// Popovers and menus.
    pub(crate) popover: Rgba,
    /// The halo around the "Synced" dot.
    pub(crate) live_halo: Rgba,
    /// Window close button on hover.
    pub(crate) close: Rgba,
    /// Sidebar rows under the pointer, and the row that is open.
    pub(crate) hover: Rgba,
    pub(crate) active: Rgba,
    /// Outlined buttons on the sidebar.
    pub(crate) control: Rgba,
    /// Cards on the canvas (the timer) and their outline.
    pub(crate) card: Rgba,
    pub(crate) card_border: Rgba,
    /// Avatars without a picture.
    pub(crate) avatar: Rgba,
    pub(crate) avatar_text: Rgba,
    /// Behind the timer's Stop button; the glyph is `bad`.
    pub(crate) stop_bg: Rgba,
    /// The recessed track of a segmented control.
    pub(crate) well: Rgba,
    /// The selected segment on that track.
    pub(crate) segment: Rgba,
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
    pub(crate) fn new(mode: Mode) -> Self {
        let c = hex_const;
        match mode {
            Mode::Light => Self {
                mode,
                // Cool, faintly blue-tinted neutrals around a violet brand accent: lively without
                // tinting the content.
                canvas: c(0xf5_f6_fa),
                surface: c(0xff_ff_ff),
                raised: c(0xf0_f1_f7),
                border: c(0xe7_e8_f0),
                text: c(0x0e_10_1c),
                text_muted: c(0x5c_61_76),
                text_faint: c(0x72_77_8c),
                accent: c(0x5b_4c_f0),
                accent_text: c(0x4c_3b_dd),
                on_accent: c(0xff_ff_ff),
                danger: c(0xbe_12_3c),
                bar: c(0xf8_f9_fc),
                bar_hover: c(0xec_ed_f5),
                border_strong: c(0xdf_e1_eb),
                border_heavy: c(0xcd_d0_de),
                text_2: c(0x36_3a_4e),
                disabled: c(0xc2_c5_d3),
                primary: c(0x5b_4c_f0),
                on_primary: c(0xff_ff_ff),
                warn: c(0xb4_53_09),
                warn_bg: c(0xff_f5_e6),
                bad: c(0xbe_12_3c),
                bad_bg: c(0xff_f1_f3),
                info_bg: c(0xef_ec_ff),
                key: c(0xff_ff_ff),
                field: c(0xf0_f1_f7),
                field_on: c(0xff_ff_ff),
                popover: c(0xff_ff_ff),
                live_halo: c(0xd1_fa_e5),
                close: c(0xc4_2b_1c),
                hover: c(0xee_ef_f7),
                active: c(0xe9_e6_ff),
                control: c(0xff_ff_ff),
                card: c(0xff_ff_ff),
                card_border: c(0xe3_e5_ef),
                avatar: c(0xe6_e2_ff),
                avatar_text: c(0x3b_2f_b0),
                stop_bg: c(0xff_e4_e8),
                well: c(0xee_ef_f6),
                segment: c(0xff_ff_ff),
                statuses: statuses(mode),
            },
            Mode::Dark => Self {
                mode,
                canvas: c(0x0b_0c_12),
                surface: c(0x0e_0f_17),
                raised: c(0x1b_1d_28),
                border: c(0x1f_21_2c),
                text: c(0xf3_f4_f9),
                text_muted: c(0xa4_a8_bb),
                text_faint: c(0x8c_91_a6),
                accent: c(0x68_58_ee),
                accent_text: c(0xa3_97_ff),
                on_accent: c(0xff_ff_ff),
                danger: c(0xfb_71_85),
                bar: c(0x0a_0b_10),
                bar_hover: c(0x1b_1d_28),
                border_strong: c(0x2a_2d_3b),
                border_heavy: c(0x3b_3f_52),
                text_2: c(0xd5_d8_e4),
                disabled: c(0x3e_42_54),
                primary: c(0x68_58_ee),
                on_primary: c(0xff_ff_ff),
                warn: c(0xfb_bf_24),
                warn_bg: rgba(0xf5_9e_0b, 0.14),
                bad: c(0xfd_a4_af),
                bad_bg: rgba(0xf4_3f_5e, 0.14),
                info_bg: rgba(0x6e_5f_f2, 0.18),
                key: c(0x1f_21_2c),
                field: c(0x15_17_20),
                field_on: c(0x1b_1d_28),
                popover: c(0x14_16_1f),
                live_halo: c(0x14_53_2d),
                close: c(0xc4_2b_1c),
                hover: c(0x17_19_23),
                active: c(0x23_21_3d),
                control: c(0x14_16_1f),
                card: c(0x13_15_1d),
                card_border: c(0x24_27_34),
                avatar: c(0x30_2a_70),
                avatar_text: c(0xd8_d3_ff),
                stop_bg: c(0x3a_14_1c),
                well: c(0x12_14_1c),
                segment: c(0x27_2a_3a),
                statuses: statuses(mode),
            },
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

/// Status colours: grey backlog, blue todo, amber in progress, green done; light mode keeps 3:1.
fn statuses(mode: Mode) -> [Rgba; 5] {
    match mode {
        Mode::Light => [0x72_77_8c, 0x2f_6b_e0, 0xb4_53_09, 0x0f_7f_4a, 0x72_77_8c],
        Mode::Dark => [0x8c_91_a6, 0x7c_a6_ff, 0xf5_a5_24, 0x34_d3_99, 0x6f_74_88],
    }
    .map(hex_const)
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
    cx.try_global::<Palette>()
        .copied()
        .unwrap_or_else(|| Palette::new(Mode::Dark))
}

/// Picks the mode for `window` (forced, else its appearance), installs the palette and points the
/// component library (text inputs) at the same colours.
pub(crate) fn sync(window: &mut Window, cx: &mut App) {
    let mode = cx.try_global::<Forced>().map_or_else(
        || match window.appearance() {
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Mode::Dark,
            WindowAppearance::Light | WindowAppearance::VibrantLight => Mode::Light,
        },
        |forced| forced.0,
    );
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
    theme.ring = p.accent.into();
    theme.caret = p.text.into();
    theme.selection = p.accent.opacity(0.28).into();
    theme.muted = p.raised.into();
    theme.muted_foreground = p.text_muted.into();
    theme.popover = p.popover.into();
    theme.popover_foreground = p.text.into();
    theme.primary = p.primary.into();
    theme.primary_foreground = p.on_primary.into();
    theme.danger = p.danger.into();
    theme.danger_foreground = p.on_accent.into();
    // The reference dims the main button on hover: 12 % of its text colour over the fill.
    theme.primary_hover = crate::motion::lerp_color(p.primary, p.on_primary, 0.12).into();
    theme.primary_active = crate::motion::lerp_color(p.primary, p.on_primary, 0.2).into();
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
    cx.refresh_windows();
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

/// Flips between light and dark for this run, whatever Windows uses.
pub(crate) fn toggle(window: &mut Window, cx: &mut App) {
    let next = match palette(cx).mode {
        Mode::Dark => Mode::Light,
        Mode::Light => Mode::Dark,
    };
    cx.set_global(Forced(next));
    sync(window, cx);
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

/// Status as shape and colour (never colour alone), 16 px, labelled for screen readers.
pub(crate) fn status_icon(
    id: impl Into<gpui_kit::ElementId>,
    category: StatusCategory,
    cx: &App,
) -> impl IntoElement {
    let (icon, label) = match category {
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
                .size(px(16.))
                .text_color(palette(cx).status(category)),
        )
}

/// Tabular figures, so IDs, times and money line up in columns.
pub(crate) fn tabular() -> gpui_kit::FontFeatures {
    static TABULAR: std::sync::OnceLock<gpui_kit::FontFeatures> = std::sync::OnceLock::new();
    TABULAR
        .get_or_init(|| gpui_kit::FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)])))
        .clone()
}

/// The Loomis mark: three bars on a rounded square, as in the reference's title bar.
pub(crate) fn logo(size: Pixels, p: &Palette) -> impl IntoElement {
    div()
        .flex_none()
        .size(size)
        .rounded(size * 0.3)
        .bg(p.primary)
        .flex()
        .items_center()
        .justify_center()
        .child(
            svg()
                .path(Icon::Mark.path())
                .size(size * 0.6)
                .text_color(p.on_primary),
        )
}

#[cfg(test)]
mod tests;

/// Priority as an icon labelled for screen readers; no icon for "No priority".
pub(crate) fn priority_icon(
    id: impl Into<gpui_kit::ElementId>,
    priority: Priority,
    cx: &App,
) -> Option<impl IntoElement> {
    let p = palette(cx);
    let (icon, label, color) = match priority {
        Priority::None => return None,
        Priority::Urgent => (IconName::OctagonAlert, "Urgent priority", p.danger),
        Priority::High => (IconName::Signal, "High priority", p.text_muted),
        Priority::Medium => (IconName::SignalMedium, "Medium priority", p.text_muted),
        Priority::Low => (IconName::SignalLow, "Low priority", p.text_muted),
    };
    Some(
        div()
            .id(id)
            .role(Role::Image)
            .aria_label(label)
            .flex_none()
            .child(svg().path(icon.path()).size(px(16.)).text_color(color)),
    )
}

/// Up to two initials: "Ada Lovelace" is "AL", "ada" is "A".
pub(crate) fn initials(name: &str) -> String {
    name.split_whitespace()
        .filter_map(|word| word.chars().next())
        .take(2)
        .flat_map(char::to_uppercase)
        .collect()
}
