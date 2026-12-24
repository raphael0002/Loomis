//! The v3 design tokens (design/v3/tokens.rs) for the parts already rebuilt. Colours are
//! written 0xRRGGBBAA, as the design writes them. Only values a built part uses live here.
// The literals stay unseparated so each one reads as the design's hex value.
#![allow(clippy::unreadable_literal)]

use crate::{
    motion::{lerp, lerp_color},
    theme::{Mode, rgba, wave},
};
use gpui_kit::Rgba;

#[cfg(test)]
mod tests;

/// A design colour, 0xRRGGBBAA. The alpha byte is an integer below 256, so the conversion is exact.
#[allow(clippy::cast_precision_loss)]
pub(crate) const fn argb(value: u32) -> Rgba {
    rgba(value >> 8, (value & 0xff) as f32 / 255.)
}

/// Pure white, and the keyboard focus ring (the design has none; it uses the search field's
/// focus colour).
pub(crate) const WHITE: Rgba = argb(0xFFFFFFFF);
/// A project's colour in a chart: the picker's own colours have a lighter one for dark cards
/// (`PJ`, `Dashboard.dc.html:218`); any other colour stays as it is.
pub(crate) fn series(colour: Rgba, mode: Mode) -> Rgba {
    const DARK: [(Rgba, Rgba); 7] = [
        (argb(0x6366F1FF), argb(0x818CF8FF)),
        (argb(0x0D9488FF), argb(0x2DD4BFFF)),
        (argb(0xEA580CFF), argb(0xFB923CFF)),
        (argb(0xDB2777FF), argb(0xF472B6FF)),
        (argb(0x71717AFF), argb(0xA1A1AAFF)),
        (argb(0x52525BFF), argb(0xA1A1AAFF)),
        (argb(0x16A34AFF), argb(0x4ADE80FF)),
    ];
    let lighter = || DARK.iter().find(|(light, _)| *light == colour);
    match mode {
        Mode::Light => colour,
        Mode::Dark => lighter().map_or(colour, |(_, dark)| *dark),
    }
}

/// Money over time, whatever the project.
pub(crate) fn money_series(mode: Mode) -> Rgba {
    series(argb(0x0D9488FF), mode)
}

pub(crate) const FOCUS_RING: Rgba = argb(0x6366F1FF);
/// The Inbox's kind badges, the same in both themes (`Inbox.dc.html:181`).
pub(crate) const KIND_MENTION: Rgba = argb(0x6366F1FF);
pub(crate) const KIND_ASSIGNED: Rgba = argb(0x0D9488FF);
/// A status change in the Inbox's conversation (`EV.status`, `Inbox.dc.html:184`).
pub(crate) const EVENT_STATUS: Rgba = argb(0xD97706FF);

/// The title bar's colours in one mode (`TITLEBAR_LIGHT` and `TITLEBAR_DARK` in the design).
#[derive(Clone, Copy, Debug)]
pub(crate) struct TitleBar {
    pub(crate) bar: Rgba,
    pub(crate) bd: Rgba,
    pub(crate) bd2: Rgba,
    pub(crate) bd3: Rgba,
    pub(crate) tx: Rgba,
    pub(crate) tx2: Rgba,
    pub(crate) mu: Rgba,
    pub(crate) mu2: Rgba,
    pub(crate) dis: Rgba,
    pub(crate) hov: Rgba,
    pub(crate) cap: Rgba,
    pub(crate) field: Rgba,
    pub(crate) kbd: Rgba,
    /// Popover surface and the soft panel inside it.
    pub(crate) pop: Rgba,
    pub(crate) soft: Rgba,
    /// The button of an open menu.
    pub(crate) open: Rgba,
}

/// The bulk bar's button edges, the same in both themes (`rgba(127,127,127,.35)`,
/// `Main.dc.html:150`).
pub(crate) const BULK_EDGE: Rgba = argb(0x7F7F7F59);
/// The button that confirms something drastic, white on red in both modes.
pub(crate) const DANGER_FILL: Rgba = argb(0xDC2626FF);
/// Sync dot colours, the same in both modes.
pub(crate) const SYNC_OK: Rgba = argb(0x22C55EFF);
/// The subtasks bar, the same in both themes (`Main.dc.html:245`).
pub(crate) const SUBTASKS_BAR: Rgba = argb(0x22C55EFF);
pub(crate) const SYNC_BUSY: Rgba = argb(0x6366F1FF);
pub(crate) const SYNC_OFF: Rgba = argb(0xF59E0BFF);
/// The Inbox unread dot and the close button hover.
pub(crate) const UNREAD: Rgba = argb(0xEF4444FF);
pub(crate) const CLOSE_HOVER: Rgba = argb(0xC42B1CFF);
/// Priority flags (`PRC`, `Main.dc.html:365`), the same in both modes.
pub(crate) const PRIORITY_HIGH: Rgba = argb(0xEF4444FF);
pub(crate) const PRIORITY_MED: Rgba = argb(0xEAB308FF);
pub(crate) const PRIORITY_LOW: Rgba = argb(0x22C55EFF);
/// Marks the design draws the same in both themes: meter parts (done, in review, in
/// progress), health dots and the milestone tick.
pub(crate) const MARK_DONE: Rgba = argb(0x22C55EFF);
/// Settings' "Connected" pill: fill and edge (`Settings.dc.html:155`).
pub(crate) const CONNECTED: Rgba = argb(0x3CCB7F14);
pub(crate) const CONNECTED_EDGE: Rgba = argb(0x3CCB7F33);
pub(crate) const MARK_REVIEW: Rgba = argb(0x6366F1FF);
pub(crate) const MARK_DOING: Rgba = argb(0xF59E0BFF);
pub(crate) const MARK_LATE: Rgba = argb(0xEF4444FF);

/// The fill and ink of the workspaces' marks after the first (`TitleBar.dc.html:133`), light then
/// dark.
const WORKSPACE_MARKS: [[(Rgba, Rgba); 2]; 3] = [
    [(argb(0x5B5BD6FF), WHITE), (argb(0x6366F1FF), WHITE)],
    [
        (argb(0x0F766EFF), WHITE),
        (argb(0x14B8A6FF), argb(0x042F2EFF)),
    ],
    [
        (argb(0xC2410CFF), WHITE),
        (argb(0xF97316FF), argb(0x1C0A00FF)),
    ],
];

/// The fill and ink of the mark of the workspace at `at`; the first has the main button's.
pub(crate) fn workspace_mark(at: usize, mode: Mode) -> (Rgba, Rgba) {
    match at % (WORKSPACE_MARKS.len() + 1) {
        0 => {
            let page = page(mode);
            (page.pri, page.onpri)
        }
        at => here(mode, |mode| {
            let [light, dark] = WORKSPACE_MARKS[at - 1];
            if mode == Mode::Dark { dark } else { light }
        }),
    }
}

pub(crate) fn title_bar(mode: Mode) -> TitleBar {
    here(mode, title_bar_in)
}

const fn title_bar_in(mode: Mode) -> TitleBar {
    match mode {
        Mode::Light => TitleBar {
            bar: argb(0xF9F9FAFF),
            bd: argb(0xECECEEFF),
            bd2: argb(0xE4E4E7FF),
            bd3: argb(0xD4D4D8FF),
            tx: argb(0x0A0A0BFF),
            tx2: argb(0x3F3F46FF),
            mu: argb(0x71717AFF),
            mu2: argb(0x8A8A93FF),
            dis: argb(0xC4C4CAFF),
            hov: argb(0xEFEFF1FF),
            cap: argb(0xECECEEFF),
            field: argb(0xFFFFFFFF),
            kbd: argb(0xF4F4F5FF),
            pop: argb(0xFFFFFFFF),
            soft: argb(0xF7F7F8FF),
            open: argb(0xECECEEFF),
        },
        Mode::Dark => TitleBar {
            bar: argb(0x0D0D10FF),
            bd: argb(0x1C1C21FF),
            bd2: argb(0x2A2A31FF),
            bd3: argb(0x3A3A42FF),
            tx: argb(0xF4F4F5FF),
            tx2: argb(0xD4D4D8FF),
            mu: argb(0xA1A1AAFF),
            mu2: argb(0x8B8B95FF),
            dis: argb(0x3F3F46FF),
            hov: argb(0x1B1B20FF),
            cap: argb(0x1F1F25FF),
            field: argb(0x18181CFF),
            kbd: argb(0x222228FF),
            pop: argb(0x141418FF),
            soft: argb(0x1B1B20FF),
            open: argb(0x1F1F25FF),
        },
    }
}

/// The sidebar's colours in one mode (the `light` and `dark` tables of `Sidebar.dc.html`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Sidebar {
    pub(crate) bg: Rgba,
    pub(crate) bd: Rgba,
    pub(crate) ctl: Rgba,
    pub(crate) ctl_bd: Rgba,
    pub(crate) hov: Rgba,
    pub(crate) act: Rgba,
    pub(crate) tx: Rgba,
    pub(crate) tx2: Rgba,
    pub(crate) mu: Rgba,
    pub(crate) mu2: Rgba,
    pub(crate) ctl_hov: Rgba,
    pub(crate) card: Rgba,
    pub(crate) card_bd: Rgba,
    /// The timer card's border on hover.
    pub(crate) card_bd_h: Rgba,
    pub(crate) soft: Rgba,
    pub(crate) pri: Rgba,
    pub(crate) on_pri: Rgba,
    /// The timer's stop button, the live dot and its halo.
    pub(crate) stop_bg: Rgba,
    pub(crate) stop_fg: Rgba,
    pub(crate) live: Rgba,
    pub(crate) live_halo: Rgba,
    /// The paused timer's dot and halo, and the dot with no timer (`Sidebar.dc.html:231`).
    pub(crate) paused: Rgba,
    pub(crate) paused_halo: Rgba,
    pub(crate) idle: Rgba,
    /// The profile footer's avatar fill and initials, and its presence dot (`Sidebar.dc.html:114`).
    pub(crate) av: Rgba,
    pub(crate) av_fg: Rgba,
    pub(crate) presence: Rgba,
    /// The workspace switcher's track and border, and the chosen workspace's drop shadow and top
    /// highlight (`Sidebar.dc.html:107`, `:226`).
    pub(crate) sw_bg: Rgba,
    pub(crate) sw_bd: Rgba,
    pub(crate) sw_sh: Rgba,
    pub(crate) sw_hi: Rgba,
    /// A milestone's date in the tree (`Sidebar.dc.html:63`).
    pub(crate) date: Rgba,
    /// Shadow colour of the expanded timer card (`0 10px 28px`).
    pub(crate) sh: Rgba,
    /// The workspace accent: the selected row bar and the fallback project colour.
    pub(crate) accent: Rgba,
}

/// The sidebar's colours for `mode`.
pub(crate) fn sidebar(mode: Mode) -> Sidebar {
    here(mode, sidebar_in)
}

const fn sidebar_in(mode: Mode) -> Sidebar {
    match mode {
        Mode::Light => Sidebar {
            bg: argb(0xFAFAFAFF),
            bd: argb(0xECECEEFF),
            ctl: argb(0xFFFFFFFF),
            ctl_bd: argb(0xE4E4E7FF),
            hov: argb(0xF1F1F3FF),
            act: argb(0xEAEAECFF),
            tx: argb(0x0A0A0BFF),
            tx2: argb(0x3F3F46FF),
            mu: argb(0x71717AFF),
            mu2: argb(0x8A8A93FF),
            ctl_hov: argb(0xF4F4F5FF),
            card: argb(0xFFFFFFFF),
            card_bd: argb(0xE7E7EAFF),
            card_bd_h: argb(0xD4D4D8FF),
            soft: argb(0xF5F5F6FF),
            pri: argb(0x0A0A0BFF),
            on_pri: argb(0xFFFFFFFF),
            stop_bg: argb(0xFEE2E2FF),
            stop_fg: argb(0xB91C1CFF),
            live: argb(0x22C55EFF),
            live_halo: argb(0xDCFCE7FF),
            paused: argb(0xF59E0BFF),
            paused_halo: argb(0xFEF3C7FF),
            idle: argb(0xA1A1AAFF),
            av: argb(0xE0E7FFFF),
            av_fg: argb(0x3730A3FF),
            presence: argb(0x16A34AFF),
            sw_bg: argb(0xF1F1F3FF),
            sw_bd: argb(0xE7E7EAFF),
            sw_sh: argb(0x10101440),
            sw_hi: argb(0xFFFFFF2E),
            date: argb(0xC2410CFF),
            sh: argb(0x1010141A),
            accent: argb(0x5B5BD6FF),
        },
        Mode::Dark => Sidebar {
            bg: argb(0x0B0B0DFF),
            bd: argb(0x1C1C21FF),
            ctl: argb(0x141418FF),
            ctl_bd: argb(0x26262DFF),
            hov: argb(0x151519FF),
            act: argb(0x1F1F25FF),
            tx: argb(0xF4F4F5FF),
            tx2: argb(0xD4D4D8FF),
            mu: argb(0xA1A1AAFF),
            mu2: argb(0x8B8B95FF),
            ctl_hov: argb(0x1B1B20FF),
            card: argb(0x111114FF),
            card_bd: argb(0x232329FF),
            card_bd_h: argb(0x34343CFF),
            soft: argb(0x18181CFF),
            pri: argb(0xF4F4F5FF),
            on_pri: argb(0x0A0A0BFF),
            stop_bg: argb(0x3A1618FF),
            stop_fg: argb(0xFCA5A5FF),
            live: argb(0x22C55EFF),
            live_halo: argb(0x14532DFF),
            paused: argb(0xF59E0BFF),
            paused_halo: argb(0x422006FF),
            idle: argb(0xA1A1AAFF),
            av: argb(0x2E2B6BFF),
            av_fg: argb(0xC7D2FEFF),
            presence: argb(0x16A34AFF),
            sw_bg: argb(0x141418FF),
            sw_bd: argb(0x232329FF),
            sw_sh: argb(0x10101440),
            sw_hi: argb(0xFFFFFF2E),
            date: argb(0xF5A524FF),
            sh: argb(0x00000073),
            accent: argb(0x6366F1FF),
        },
    }
}

/// The colours every page uses (`tokens.json` "page", the `.th-l` / `.th-d` CSS variables).
#[derive(Clone, Copy, Debug)]
pub(crate) struct PageColors {
    /// Behind the content, and the content itself.
    pub(crate) page: Rgba,
    pub(crate) bg: Rgba,
    pub(crate) card: Rgba,
    /// Rows under the pointer, and the selected row.
    pub(crate) hov: Rgba,
    pub(crate) sel: Rgba,
    /// Hairlines, control outlines, card outlines, strong dividers.
    pub(crate) b1: Rgba,
    pub(crate) b2: Rgba,
    pub(crate) b3: Rgba,
    pub(crate) b4: Rgba,
    pub(crate) tx: Rgba,
    pub(crate) tx2: Rgba,
    /// Icon buttons and quiet labels.
    pub(crate) tx3: Rgba,
    pub(crate) mu: Rgba,
    pub(crate) mu2: Rgba,
    /// Accent text (AA on every page surface) and the accent fill under white text.
    pub(crate) acc_tx: Rgba,
    pub(crate) acc_fill: Rgba,
    /// `acc`: the accent as a fill with no text on it, meters and today's bar
    /// (`Dashboard.dc.html:15-16`).
    pub(crate) acc: Rgba,
    /// Primary buttons.
    pub(crate) pri: Rgba,
    pub(crate) onpri: Rgba,
    pub(crate) bad: Rgba,
    pub(crate) bad_bg: Rgba,
    pub(crate) bad_fg: Rgba,
    pub(crate) warn_bg: Rgba,
    pub(crate) warn_fg: Rgba,
    pub(crate) info_bg: Rgba,
    /// Text on `info_bg`: the Inbox's `{n} new` pill (`Inbox.dc.html:15-16`).
    pub(crate) info_fg: Rgba,
    /// The Inbox's details aside and their message bubbles (`Inbox.dc.html:15-16`).
    pub(crate) soft: Rgba,
    pub(crate) bub: Rgba,
    /// Chart grid lines, and the area under what is left in the Sprints burndown
    /// (`Sprints.dc.html:15-16, 152`).
    pub(crate) grid: Rgba,
    pub(crate) area: Rgba,
    /// Segmented control track and its raised segment.
    pub(crate) seg: Rgba,
    pub(crate) seg_on: Rgba,
    /// `segSh`: the raised segment's drop shadow (none in dark) and its 1 px ring.
    pub(crate) seg_drop: Rgba,
    pub(crate) seg_ring: Rgba,
    /// The "On track" pill.
    pub(crate) ok_bg: Rgba,
    pub(crate) ok_fg: Rgba,
    /// Behind a meter's fill.
    pub(crate) track: Rgba,
    /// `sh`: the resting shadow of cards and outlined buttons (none in dark).
    pub(crate) sh: Rgba,
    /// Status icons: to do, in progress, in review, done.
    pub(crate) status_icons: [Rgba; 4],
    /// A board column's well and edge (`col`, `colBd`).
    pub(crate) col: Rgba,
    pub(crate) col_bd: Rgba,
    /// The dashed edge of an empty column's drop zone.
    pub(crate) dash: Rgba,
    /// A column under a dragged card: its well and edge (`Main.dc.html:390`).
    pub(crate) drop_bg: Rgba,
    pub(crate) drop_bd: Rgba,
    /// An overdue date (`Main.dc.html:383`).
    pub(crate) late: Rgba,
    /// `shH`: a hovered card's shadow colour (0 6px 16px light, 0 8px 20px dark).
    pub(crate) sh_h: Rgba,
    /// The list: a hovered row, a group's row and the header, a chosen row.
    pub(crate) row_hov: Rgba,
    pub(crate) thead: Rgba,
    pub(crate) row_sel: Rgba,
    /// A hovered row on a card: Home's focus, project and activity rows (`Dashboard.dc.html:15-16`).
    pub(crate) row_hov_card: Rgba,
    /// A day's bar in Hours by day (`Dashboard.dc.html:15-16`).
    pub(crate) bar: Rgba,
    /// Status pills, to do, in progress, in review, done: (fill, text).
    pub(crate) status_pills: [(Rgba, Rgba); 4],
    /// The details sheet: the scrim over the page and the sheet's left shadow, the same in both
    /// themes (`rgba(10,10,11,.18)`, `rgba(16,16,20,.14)`; `Main.dc.html:200-201`).
    pub(crate) scrim: Rgba,
    pub(crate) sheet_sh: Rgba,
    /// The New task modal: its scrim and the `pop` shadow (`0 16px 40px`, `Main.dc.html:302-303`).
    pub(crate) modal_scrim: Rgba,
    pub(crate) pop_sh: Rgba,
    /// A ticked subtask box: fill and edge (`Main.dc.html:439`).
    pub(crate) check_on: Rgba,
    /// Row separators (`Dashboard.dc.html:17-18`).
    pub(crate) line: Rgba,
    /// Menus, tooltips and dialogs (`Dashboard.dc.html:17-18`).
    pub(crate) menu: Rgba,
    /// The Inbox's list of conversations, and the open one in it (`Inbox.dc.html:15-16`).
    pub(crate) pane: Rgba,
    pub(crate) on: Rgba,
}

/// The Timeline's own colours in one mode (`Timeline.dc.html:102-103`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct TimelineColors {
    /// Days off behind the bars.
    pub(crate) off: Rgba,
    pub(crate) today: Rgba,
    pub(crate) group: Rgba,
    /// A group's bar and the original plan's.
    pub(crate) sum: Rgba,
    pub(crate) link: Rgba,
    pub(crate) critical: Rgba,
}

pub(crate) fn timeline(mode: Mode) -> TimelineColors {
    here(mode, timeline_in)
}

const fn timeline_in(mode: Mode) -> TimelineColors {
    match mode {
        Mode::Light => TimelineColors {
            off: argb(0xF8F8FAFF),
            today: argb(0x6366F112),
            group: argb(0xF5F5F7FF),
            sum: argb(0xD4D4D8FF),
            link: argb(0x9B9BA5FF),
            critical: argb(0x0A0A0BFF),
        },
        Mode::Dark => TimelineColors {
            off: argb(0x0D0D10FF),
            today: argb(0x6366F112),
            group: argb(0x111114FF),
            sum: argb(0x3A3A42FF),
            link: argb(0x6B6B76FF),
            critical: argb(0xF4F4F5FF),
        },
    }
}

/// A task's progress bar by its percent (`progC`, `Timeline.dc.html:307`).
pub(crate) const fn progress(percent: u32) -> Rgba {
    match percent {
        0..30 => MARK_LATE,
        30..60 => MARK_DOING,
        60..100 => argb(0x14B8A6FF),
        _ => MARK_DONE,
    }
}

pub(crate) fn page(mode: Mode) -> PageColors {
    here(mode, page_in)
}

const fn page_in(mode: Mode) -> PageColors {
    match mode {
        Mode::Light => LIGHT_PAGE,
        Mode::Dark => DARK_PAGE,
    }
}

const LIGHT_PAGE: PageColors = PageColors {
    page: argb(0xF7F7F8FF),
    bg: argb(0xFFFFFFFF),
    card: argb(0xFFFFFFFF),
    hov: argb(0xF4F4F5FF),
    sel: argb(0xF1F1F4FF),
    b1: argb(0xECECEEFF),
    b2: argb(0xE4E4E7FF),
    b3: argb(0xE7E7EAFF),
    b4: argb(0xD4D4D8FF),
    tx: argb(0x0A0A0BFF),
    tx2: argb(0x3F3F46FF),
    tx3: argb(0x52525BFF),
    // The design's #71717A is 4.40:1 on `hov`; one step darker reaches AA (GAPS PT2).
    mu: argb(0x6E6E77FF),
    mu2: argb(0x8A8A93FF),
    // The design's #6366F1 is 4.17:1 as text on `page`; its own fill shade reaches AA (GAPS PT2).
    acc_tx: argb(0x5B5BD6FF),
    acc_fill: argb(0x5B5BD6FF),
    acc: argb(0x6366F1FF),
    pri: argb(0x0A0A0BFF),
    onpri: argb(0xFFFFFFFF),
    bad: argb(0xDC2626FF),
    bad_bg: argb(0xFEF2F2FF),
    bad_fg: argb(0xB91C1CFF),
    warn_bg: argb(0xFFF7EDFF),
    warn_fg: argb(0xB45309FF),
    info_bg: argb(0xEEF2FFFF),
    info_fg: argb(0x4338CAFF),
    soft: argb(0xFAFAFAFF),
    bub: argb(0xF4F4F5FF),
    grid: argb(0xF0F0F2FF),
    area: argb(0x6366F114),
    seg: argb(0xF4F4F5FF),
    seg_on: argb(0xFFFFFFFF),
    seg_drop: argb(0x10101414),
    seg_ring: argb(0xE7E7EAFF),
    // Amber and green a hair darker than the design's #D97706 / #16A34A: 3:1 on `page`
    // and `hov` (GAPS PT3).
    status_icons: [
        argb(0x71717AFF),
        argb(0xD57406FF),
        argb(0x6366F1FF),
        argb(0x16A149FF),
    ],
    col: argb(0xF6F6F7FF),
    col_bd: argb(0xEEEEF0FF),
    dash: argb(0xD9D9DEFF),
    drop_bg: argb(0xEEF0FFFF),
    drop_bd: argb(0xA5B4FCFF),
    late: argb(0xB91C1CFF),
    sh_h: argb(0x10101412),
    row_hov: argb(0xFAFAFAFF),
    thead: argb(0xFAFAFAFF),
    row_sel: argb(0xF5F5FFFF),
    row_hov_card: argb(0xFAFAFAFF),
    bar: argb(0xD4D4D8FF),
    status_pills: [
        (argb(0xF4F4F5FF), argb(0x3F3F46FF)),
        (argb(0xFFF7EDFF), argb(0xB45309FF)),
        (argb(0xEEF2FFFF), argb(0x4338CAFF)),
        (argb(0xECFDF3FF), argb(0x15803DFF)),
    ],
    ok_bg: argb(0xECFDF3FF),
    ok_fg: argb(0x15803DFF),
    track: argb(0xF0F0F2FF),
    sh: argb(0x1010140A),
    scrim: argb(0x0A0A0B2E),
    sheet_sh: argb(0x10101424),
    modal_scrim: argb(0x0A0A0B66),
    pop_sh: argb(0x1010141F),
    check_on: argb(0x16A34AFF),
    line: argb(0xF1F1F3FF),
    menu: argb(0xFFFFFFFF),
    pane: argb(0xFAFAFAFF),
    on: argb(0xEDEDF0FF),
};

const DARK_PAGE: PageColors = PageColors {
    page: argb(0x09090BFF),
    bg: argb(0x09090BFF),
    card: argb(0x111114FF),
    hov: argb(0x1B1B20FF),
    sel: argb(0x17171CFF),
    b1: argb(0x1F1F25FF),
    b2: argb(0x2A2A31FF),
    b3: argb(0x232329FF),
    b4: argb(0x3A3A42FF),
    tx: argb(0xF4F4F5FF),
    tx2: argb(0xD4D4D8FF),
    tx3: argb(0xA1A1AAFF),
    mu: argb(0xA1A1AAFF),
    mu2: argb(0x8B8B95FF),
    acc_tx: argb(0x818CF8FF),
    // The design's #6366F1 holds white at 4.47:1; the light fill reaches AA (GAPS PT1).
    acc_fill: argb(0x5B5BD6FF),
    acc: argb(0x818CF8FF),
    pri: argb(0xF4F4F5FF),
    onpri: argb(0x0A0A0BFF),
    bad: argb(0xF87171FF),
    bad_bg: argb(0xEF444424),
    bad_fg: argb(0xFCA5A5FF),
    warn_bg: argb(0xF59E0B24),
    warn_fg: argb(0xFBBF24FF),
    info_bg: argb(0x6366F129),
    info_fg: argb(0xA5B4FCFF),
    soft: argb(0x0D0D10FF),
    bub: argb(0x18181CFF),
    grid: argb(0x1A1A1FFF),
    area: argb(0x818CF81F),
    seg: argb(0x141418FF),
    seg_on: argb(0x26262DFF),
    seg_drop: argb(0x00000000),
    seg_ring: argb(0x34343CFF),
    status_icons: [
        argb(0xA1A1AAFF),
        argb(0xF59E0BFF),
        argb(0x818CF8FF),
        argb(0x22C55EFF),
    ],
    col: argb(0x0E0E11FF),
    col_bd: argb(0x1A1A1FFF),
    dash: argb(0x2E2E36FF),
    drop_bg: argb(0x6366F11A),
    drop_bd: argb(0x4F46E5FF),
    late: argb(0xF87171FF),
    sh_h: argb(0x00000073),
    row_hov: argb(0x121215FF),
    thead: argb(0x0E0E11FF),
    row_sel: argb(0x6366F11A),
    row_hov_card: argb(0x141418FF),
    bar: argb(0x3A3A42FF),
    status_pills: [
        (argb(0x1F1F25FF), argb(0xD4D4D8FF)),
        (argb(0xF59E0B24), argb(0xFBBF24FF)),
        (argb(0x6366F129), argb(0xA5B4FCFF)),
        (argb(0x22C55E24), argb(0x4ADE80FF)),
    ],
    ok_bg: argb(0x22C55E1F),
    ok_fg: argb(0x4ADE80FF),
    track: argb(0x1F1F25FF),
    sh: argb(0x00000000),
    scrim: argb(0x0A0A0B2E),
    sheet_sh: argb(0x10101424),
    modal_scrim: argb(0x0A0A0B66),
    pop_sh: argb(0x0000008C),
    check_on: argb(0x22C55EFF),
    line: argb(0x1A1A1FFF),
    menu: argb(0x18181CFF),
    pane: argb(0x0C0C0FFF),
    on: argb(0x1F1F25FF),
};

/// The design's avatar pairs (`tokens.json` "avatars", then the people `Inbox.dc.html` adds; light
/// then dark), in its people's order. The nth member by join time takes pair n mod 7 (UX-06 D10).
const AVATARS: [[Rgba; 4]; 7] = [
    [
        argb(0xE0E7FFFF),
        argb(0x3730A3FF),
        argb(0x2E2B6BFF),
        argb(0xC7D2FEFF),
    ],
    [
        argb(0xCCFBF1FF),
        argb(0x115E59FF),
        argb(0x134E4AFF),
        argb(0x99F6E4FF),
    ],
    [
        argb(0xFCE7F3FF),
        argb(0x9D174DFF),
        argb(0x5B1A3AFF),
        argb(0xFBCFE8FF),
    ],
    [
        argb(0xFEF3C7FF),
        argb(0x92400EFF),
        argb(0x4A3410FF),
        argb(0xFDE68AFF),
    ],
    [
        argb(0xE0F2FEFF),
        argb(0x075985FF),
        argb(0x0C3A52FF),
        argb(0xBAE6FDFF),
    ],
    [
        argb(0xFFEDD5FF),
        argb(0x9A3412FF),
        argb(0x552410FF),
        argb(0xFED7AAFF),
    ],
    [
        argb(0xEDE9FEFF),
        argb(0x5B21B6FF),
        argb(0x3B2370FF),
        argb(0xDDD6FEFF),
    ],
];

/// The fill and initials colour of avatar `slot`.
pub(crate) fn avatar(slot: usize, mode: Mode) -> (Rgba, Rgba) {
    let pair = AVATARS[slot % AVATARS.len()];
    here(mode, |mode| match mode {
        Mode::Light => (pair[0], pair[1]),
        Mode::Dark => (pair[2], pair[3]),
    })
}

/// People in a planned sprint's bar, in the avatars' order (`PC`, `Backlog.dc.html`).
pub(crate) const fn person(slot: usize) -> Rgba {
    [
        argb(0x6366F1FF),
        argb(0x14B8A6FF),
        argb(0xEC4899FF),
        argb(0xF59E0BFF),
    ][slot % 4]
}

/// Someone at their computer, and someone away from it (`Inbox.dc.html`).
pub(crate) const ACTIVE: Rgba = argb(0x22C55EFF);
pub(crate) const AWAY: Rgba = argb(0xF59E0BFF);
/// A count of what is meant for this person. The design's #EF4444 holds white at 3.76:1; one step
/// darker reaches AA.
pub(crate) const FOR_ME: Rgba = argb(0xDC2626FF);

/// A file's tile by its ending: the fill and the text on it, the same in both themes
/// (`Inbox.dc.html`). `None` for an ending the design has no colours for.
pub(crate) fn file_tile(ending: &str) -> Option<(Rgba, Rgba)> {
    Some(match ending {
        "FIG" => (argb(0xF3E8FFFF), argb(0x7E22CEFF)),
        "PDF" => (argb(0xFEE2E2FF), argb(0xB91C1CFF)),
        "CSV" | "XLS" | "XLSX" => (argb(0xDCFCE7FF), argb(0x15803DFF)),
        "DOC" | "DOCX" => (argb(0xDBEAFEFF), argb(0x1D4ED8FF)),
        "PNG" | "JPG" | "JPEG" => (argb(0xFCE7F3FF), argb(0xBE185DFF)),
        "ZIP" => (argb(0xFEF3C7FF), argb(0x92400EFF)),
        _ => return None,
    })
}

/// Insights' flow bands, bottom up: finished, in progress or review, to do (`CC`,
/// `Insights.dc.html:285`).
pub(crate) fn flow_bands(mode: Mode) -> [Rgba; 3] {
    here(mode, |mode| match mode {
        Mode::Light => [argb(0x4ADE80FF), argb(0xFBBF24FF), argb(0xE4E4E7FF)],
        Mode::Dark => [MARK_DONE, MARK_DOING, argb(0x3A3A42FF)],
    })
}

/// A finished task that took longer than 85% of the others (`Insights.dc.html:295`).
pub(crate) const CYCLE_SLOW: Rgba = argb(0xD97706FF);

/// Text on `MARK_DOING` in a filled chip (`Insights.dc.html:201`).
pub(crate) const ON_DOING: Rgba = argb(0x18181BFF);

/// `of` this mode; while the theme changes, the mix of both for the place being drawn.
fn here<T: Mix>(mode: Mode, of: impl Fn(Mode) -> T) -> T {
    match wave::shade() {
        None => of(mode),
        Some(light) if light <= 0. => of(Mode::Dark),
        Some(light) if light >= 1. => of(Mode::Light),
        Some(light) => T::mix(&of(Mode::Dark), &of(Mode::Light), light),
    }
}

/// Colours between two themes, `light` of the way from dark to light.
trait Mix {
    fn mix(dark: &Self, light: &Self, share: f32) -> Self;
}

/// A fill: straight from one to the other as it looks over the page. A fill that lets the page
/// through in dark is mixed that much darker, since the page under it turns light as well.
impl Mix for Rgba {
    fn mix(dark: &Self, light: &Self, share: f32) -> Self {
        let a = lerp(dark.a, light.a, share);
        let page = (light.a - dark.a) * share * (1. - share);
        let part = |dark_part: f32, light_part: f32| {
            let own = lerp(dark_part * dark.a, light_part * light.a, share) - page;
            (own / a.max(f32::EPSILON)).clamp(0., 1.)
        };
        Self {
            r: part(dark.r, light.r),
            g: part(dark.g, light.g),
            b: part(dark.b, light.b),
            a,
        }
    }
}

impl<T: Mix, const N: usize> Mix for [T; N] {
    fn mix(dark: &Self, light: &Self, share: f32) -> Self {
        std::array::from_fn(|at| T::mix(&dark[at], &light[at], share))
    }
}

/// A tinted fill and the text on it.
impl Mix for (Rgba, Rgba) {
    fn mix(dark: &Self, light: &Self, share: f32) -> Self {
        (
            Rgba::mix(&dark.0, &light.0, share),
            TINTED.mix(dark.1, light.1, share),
        )
    }
}

/// How text goes from one theme to the other. Halfway its background is a middle grey, on which
/// only white and black can be read: the text goes to the one, changes to the other in one step
/// at `turn`, where both read equally well, and then goes on to its new colour.
struct Ink {
    turn: f32,
    dark: Rgba,
    light: Rgba,
}

const BLACK: Rgba = argb(0x000000FF);
/// Text on the page, cards and bars.
const TEXT: Ink = Ink {
    turn: 0.44,
    dark: WHITE,
    light: BLACK,
};
/// Text on a tinted fill, which is light a little sooner than the page.
const TINTED: Ink = Ink { turn: 0.37, ..TEXT };
/// Text on a main button, which goes from light to dark as the page does the opposite.
const ON_MAIN: Ink = Ink {
    turn: 0.54,
    dark: BLACK,
    light: WHITE,
};

impl Ink {
    fn mix(&self, dark: Rgba, light: Rgba, share: f32) -> Rgba {
        if share < self.turn {
            lerp_color(dark, self.dark, share / self.turn)
        } else {
            lerp_color(self.light, light, (share - self.turn) / (1. - self.turn))
        }
    }
}

/// The theme a place `light` light counts as, for what has no colours between the two: it
/// changes as the text does.
pub(crate) fn nearest(light: f32) -> Mode {
    if light < TEXT.turn {
        Mode::Dark
    } else {
        Mode::Light
    }
}

/// Writes how a set of colours mixes. Every field has to be in one of the lists, or it does not
/// compile.
macro_rules! mixes {
    ($set:ident: $($fill:ident)*; $($by:ident: $($ink:ident)*;)*) => {
        impl Mix for $set {
            fn mix(dark: &Self, light: &Self, share: f32) -> Self {
                Self {
                    $($fill: Mix::mix(&dark.$fill, &light.$fill, share),)*
                    $($($ink: $by.mix(dark.$ink, light.$ink, share),)*)*
                }
            }
        }
    };
}

mixes!(TitleBar: bar bd bd2 bd3 hov cap field kbd pop soft open; TEXT: tx tx2 mu mu2 dis;);
mixes!(
    Sidebar: bg bd ctl ctl_bd hov act ctl_hov card card_bd card_bd_h soft pri stop_bg live
        live_halo paused paused_halo idle av presence sw_bg sw_bd sw_sh sw_hi sh accent;
    TEXT: tx tx2 mu mu2 date stop_fg;
    TINTED: av_fg;
    ON_MAIN: on_pri;
);
mixes!(TimelineColors: off today group sum link; TEXT: critical;);
mixes!(
    PageColors: page bg card hov sel b1 b2 b3 b4 acc_fill acc pri bad_bg warn_bg info_bg soft bub
        grid area seg seg_on seg_drop seg_ring ok_bg track sh status_icons col col_bd dash drop_bg
        drop_bd sh_h row_hov thead row_sel row_hov_card bar status_pills scrim sheet_sh
        modal_scrim pop_sh check_on line menu pane on;
    TEXT: tx tx2 tx3 mu mu2 acc_tx bad late bad_fg warn_fg info_fg
        ok_fg;
    ON_MAIN: onpri;
);
