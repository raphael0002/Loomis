//! DESIGN.md tokens for dark and light, computed from their OKLCH values. The palette is a GPUI
//! global that follows the Windows light/dark setting unless `--theme` overrides it.
use domain::{Priority, StatusCategory};
use std::borrow::Cow;

use gpui_kit::{
    App, AssetSource, Global, IntoElement, ParentElement, Pixels, Rgba, Role, SharedString, Styled,
    Svg, Window, WindowAppearance, assets::IconName, div, prelude::*, px, rgb, svg,
};

/// The UI font, bundled; Windows falls back to Segoe UI Variable for missing glyphs.
pub(crate) const FONT: &str = "Inter";

/// Static weights (400, 500, 600): DirectWrite draws a variable font at its default weight.
const FONT_FILES: [&[u8]; 3] = [
    include_bytes!("../assets/Inter-Regular.ttf"),
    include_bytes!("../assets/Inter-Medium.ttf"),
    include_bytes!("../assets/Inter-SemiBold.ttf"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Dark,
    Light,
}

/// A mode chosen on the command line; without it the window's appearance decides.
pub(crate) struct Forced(pub(crate) Mode);

impl Global for Forced {}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Palette {
    pub(crate) mode: Mode,
    pub(crate) canvas: Rgba,
    pub(crate) surface: Rgba,
    pub(crate) raised: Rgba,
    pub(crate) border: Rgba,
    pub(crate) text: Rgba,
    pub(crate) text_muted: Rgba,
    pub(crate) text_faint: Rgba,
    pub(crate) accent: Rgba,
    pub(crate) accent_text: Rgba,
    pub(crate) on_accent: Rgba,
    pub(crate) danger: Rgba,
    pub(crate) brand: Rgba,
    statuses: [Rgba; 5],
}

impl Global for Palette {}

impl Palette {
    pub(crate) fn new(mode: Mode) -> Self {
        let white = oklch(1.0, 0.0, 0.0);
        match mode {
            Mode::Dark => Self {
                mode,
                canvas: oklch(0.16, 0.005, 270.0),
                surface: oklch(0.19, 0.005, 270.0),
                raised: oklch(0.23, 0.006, 270.0),
                border: oklch(0.28, 0.006, 270.0),
                text: oklch(0.94, 0.003, 270.0),
                text_muted: oklch(0.74, 0.006, 270.0),
                text_faint: oklch(0.58, 0.006, 270.0),
                accent: oklch(0.56, 0.18, 275.0),
                accent_text: oklch(0.72, 0.14, 275.0),
                on_accent: white,
                danger: oklch(0.70, 0.17, 25.0),
                brand: rgb(0x009d_99ff),
                statuses: statuses(mode),
            },
            Mode::Light => Self {
                mode,
                canvas: oklch(0.975, 0.003, 270.0),
                surface: oklch(1.0, 0.0, 0.0),
                raised: oklch(0.965, 0.004, 270.0),
                border: oklch(0.90, 0.004, 270.0),
                text: oklch(0.22, 0.01, 270.0),
                text_muted: oklch(0.45, 0.01, 270.0),
                text_faint: oklch(0.60, 0.008, 270.0),
                accent: oklch(0.55, 0.19, 275.0),
                accent_text: oklch(0.50, 0.19, 275.0),
                on_accent: white,
                danger: oklch(0.52, 0.20, 25.0),
                brand: rgb(0x006f_69ee),
                statuses: statuses(mode),
            },
        }
    }

    /// The icon colour for `category`.
    pub(crate) fn status(&self, category: StatusCategory) -> Rgba {
        self.statuses[match category {
            StatusCategory::Backlog => 0,
            StatusCategory::Todo => 1,
            StatusCategory::InProgress => 2,
            StatusCategory::Done => 3,
            StatusCategory::Canceled => 4,
        }]
    }
}

/// Backlog, to do, started, done, canceled: one hue each, shared by both modes.
const STATUS_HUES: [f32; 5] = [270.0, 255.0, 80.0, 150.0, 25.0];

/// Lightness and chroma per status, tuned so each icon reads at 3:1 on every surface.
fn status_lc(mode: Mode) -> [(f32, f32); 5] {
    match mode {
        Mode::Dark => [
            (0.62, 0.01),
            (0.66, 0.15),
            (0.82, 0.15),
            (0.70, 0.15),
            (0.64, 0.19),
        ],
        Mode::Light => [
            (0.55, 0.01),
            (0.55, 0.18),
            (0.60, 0.13),
            (0.55, 0.14),
            (0.55, 0.20),
        ],
    }
}

fn statuses(mode: Mode) -> [Rgba; 5] {
    let lc = status_lc(mode);
    std::array::from_fn(|index| oklch(lc[index].0, lc[index].1, STATUS_HUES[index]))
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
    theme.background = p.surface.into();
    theme.foreground = p.text.into();
    theme.border = p.border.into();
    theme.input = p.border.into();
    theme.ring = p.accent_text.into();
    theme.caret = p.text.into();
    theme.selection = p.accent.into();
    theme.muted = p.raised.into();
    theme.muted_foreground = p.text_muted.into();
    theme.popover = p.raised.into();
    theme.popover_foreground = p.text.into();
    theme.primary = p.accent.into();
    theme.primary_foreground = p.on_accent.into();
    theme.danger = p.danger.into();
    theme.danger_foreground = p.on_accent.into();
    theme.primary_hover = p.accent.into();
    theme.primary_active = p.accent.into();
    theme.accent = p.raised.into();
    theme.accent_foreground = p.text.into();
    theme.secondary = p.raised.into();
    theme.secondary_hover = p.raised.into();
    theme.secondary_active = p.border.into();
    theme.secondary_foreground = p.text.into();
    theme.colors.list = p.surface.into();
    theme.list_hover = p.raised.into();
    theme.list_active = p.raised.into();
    theme.list_active_border = p.accent_text.into();
    theme.link = p.accent_text.into();
    theme.link_hover = p.accent_text.into();
    theme.link_active = p.accent_text.into();
    theme.scrollbar_thumb = p.border.into();
    theme.scrollbar_thumb_hover = p.text_faint.into();
    cx.refresh_windows();
}

/// Registers the bundled font.
pub(crate) fn load_fonts(cx: &App) -> gpui_kit::Result<()> {
    cx.text_system()
        .add_fonts(FONT_FILES.iter().map(|&file| file.into()).collect())
}

/// Syncs the palette with `window` now and whenever its light/dark appearance changes.
pub(crate) fn follow(window: &mut Window, cx: &mut App) {
    sync(window, cx);
    window.observe_window_appearance(sync).detach();
}

/// OKLCH (CSS Color 4) to sRGB, clamped to the gamut.
fn oklch(lightness: f32, chroma: f32, hue: f32) -> Rgba {
    let (green_red, blue_yellow) = (
        chroma * hue.to_radians().cos(),
        chroma * hue.to_radians().sin(),
    );
    let cone = |a: f32, b: f32| (lightness + a * green_red + b * blue_yellow).powi(3);
    let long = cone(0.396_337_78, 0.215_803_76);
    let medium = cone(-0.105_561_346, -0.063_854_17);
    let short = cone(-0.089_484_18, -1.291_485_5);
    let encode = |linear: f32| {
        let value = linear.clamp(0.0, 1.0);
        if value <= 0.003_130_8 {
            12.92 * value
        } else {
            1.055 * value.powf(1.0 / 2.4) - 0.055
        }
    };
    Rgba {
        r: encode(4.076_741_7 * long - 3.307_711_6 * medium + 0.230_969_94 * short),
        g: encode(-1.268_438 * long + 2.609_757_4 * medium - 0.341_319_38 * short),
        b: encode(-0.004_196_086_3 * long - 0.703_418_6 * medium + 1.707_614_7 * short),
        a: 1.0,
    }
}

/// Project colors new projects cycle through.
pub(crate) const PROJECT_COLORS: [&str; 6] = [
    "#5E6AD2", "#26B5CE", "#4CB782", "#F2C94C", "#F2994A", "#EB5757",
];

/// `#RRGGBB` to a color; anything else falls back to `fallback`.
pub(crate) fn hex(color: &str, fallback: Rgba) -> Rgba {
    color
        .strip_prefix('#')
        .filter(|digits| digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit()))
        .and_then(|digits| u32::from_str_radix(digits, 16).ok())
        .map_or(fallback, rgb)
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

/// The component library's icons plus the status, priority and layout icons it does not bundle.
pub(crate) struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<Cow<'static, [u8]>>> {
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
        StatusCategory::Backlog => (IconName::CircleDashed, "Backlog"),
        StatusCategory::Todo => (IconName::Circle, "To do"),
        StatusCategory::InProgress => (IconName::CircleDot, "In progress"),
        StatusCategory::Done => (IconName::CircleCheck, "Done"),
        StatusCategory::Canceled => (IconName::CircleX, "Canceled"),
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

/// The Loomis symbol (two interlocking halves). One colour, so the element tints it.
pub(crate) fn logo(size: Pixels, cx: &App) -> Svg {
    svg()
        .data(include_bytes!("../assets/symbol.svg"))
        .size(size)
        .flex_none()
        .text_color(palette(cx).brand)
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
