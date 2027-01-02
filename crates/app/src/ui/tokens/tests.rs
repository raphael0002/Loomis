use super::{BULK_EDGE, SUBTASKS_BAR, argb, avatar, page, sidebar, title_bar};
use crate::theme::{Mode, rgba};

#[test]
fn argb_splits_the_alpha_byte_from_the_colour() {
    assert_eq!(argb(0xFFFFFFFF), rgba(0xFF_FF_FF, 1.));
    assert_eq!(argb(0x22C55E80), rgba(0x22_C5_5E, 128. / 255.));
}

#[test]
fn the_light_title_bar_matches_the_design_tokens() {
    let light = title_bar(Mode::Light);
    assert_eq!(light.bar, argb(0xF9F9FAFF));
    assert_eq!(light.bd, argb(0xECECEEFF));
    assert_eq!(light.field, argb(0xFFFFFFFF));
    assert_eq!(light.tx, argb(0x0A0A0BFF));
}

#[test]
fn the_dark_title_bar_matches_the_design_tokens() {
    let dark = title_bar(Mode::Dark);
    assert_eq!(dark.bar, argb(0x0D0D10FF));
    assert_eq!(dark.bd2, argb(0x2A2A31FF));
    assert_eq!(dark.field, argb(0x18181CFF));
    assert_eq!(dark.tx, argb(0xF4F4F5FF));
}

#[test]
fn the_sidebar_matches_the_design_tokens() {
    let light = sidebar(Mode::Light);
    assert_eq!(light.bg, argb(0xFAFAFAFF));
    assert_eq!(light.act, argb(0xEAEAECFF));
    let dark = sidebar(Mode::Dark);
    assert_eq!(dark.bg, argb(0x0B0B0DFF));
    assert_eq!(dark.ctl_bd, argb(0x26262DFF));
}

#[test]
fn the_timer_card_states_match_the_design() {
    let (light, dark) = (sidebar(Mode::Light), sidebar(Mode::Dark));
    assert_eq!(light.sh, argb(0x1010141A));
    assert_eq!(dark.sh, argb(0x00000073));
    for t in [light, dark] {
        assert_eq!(t.paused, argb(0xF59E0BFF));
        assert_eq!(t.idle, argb(0xA1A1AAFF));
    }
    assert_eq!(light.paused_halo, argb(0xFEF3C7FF));
    assert_eq!(dark.paused_halo, argb(0x422006FF));
}

#[test]
fn the_workspace_switcher_matches_the_design() {
    let (light, dark) = (sidebar(Mode::Light), sidebar(Mode::Dark));
    assert_eq!(
        (light.sw_bg, light.sw_bd),
        (argb(0xF1F1F3FF), argb(0xE7E7EAFF))
    );
    assert_eq!(
        (dark.sw_bg, dark.sw_bd),
        (argb(0x141418FF), argb(0x232329FF))
    );
    for t in [light, dark] {
        // `0 1px 2px rgba(16,16,20,.25), inset 0 1px 0 rgba(255,255,255,.18)`
        assert_eq!(t.sw_sh, argb(0x10101440));
        assert_eq!(t.sw_hi, argb(0xFFFFFF2E));
    }
}

#[test]
fn the_profile_footer_matches_the_design() {
    let (light, dark) = (sidebar(Mode::Light), sidebar(Mode::Dark));
    assert_eq!(
        (light.av, light.av_fg),
        (argb(0xE0E7FFFF), argb(0x3730A3FF))
    );
    assert_eq!((dark.av, dark.av_fg), (argb(0x2E2B6BFF), argb(0xC7D2FEFF)));
}

#[test]
fn milestone_dates_match_the_design() {
    assert_eq!(sidebar(Mode::Light).date, argb(0xC2410CFF));
    assert_eq!(sidebar(Mode::Dark).date, argb(0xF5A524FF));
}

#[test]
fn the_page_tokens_match_the_design() {
    let (light, dark) = (page(Mode::Light), page(Mode::Dark));
    for (got, want) in [
        (light.page, 0xF7F7F8FF),
        (light.bg, 0xFFFFFFFF),
        (light.card, 0xFFFFFFFF),
        (light.hov, 0xF4F4F5FF),
        (light.sel, 0xF1F1F4FF),
        (light.b1, 0xECECEEFF),
        (light.b2, 0xE4E4E7FF),
        (light.b3, 0xE7E7EAFF),
        (light.b4, 0xD4D4D8FF),
        (light.tx, 0x0A0A0BFF),
        (light.tx2, 0x3F3F46FF),
        (light.mu, 0x6E6E77FF),     // GAPS PT2: owner chose AA over #71717A
        (light.acc_tx, 0x5B5BD6FF), // GAPS PT2: AA accent text
        (dark.acc_tx, 0x818CF8FF),
        (light.mu2, 0x8A8A93FF),
        (light.acc_fill, 0x5B5BD6FF),
        (light.pri, 0x0A0A0BFF),
        (light.onpri, 0xFFFFFFFF),
        (light.bad, 0xDC2626FF),
        (light.bad_bg, 0xFEF2F2FF),
        (light.bad_fg, 0xB91C1CFF),
        (light.warn_bg, 0xFFF7EDFF),
        (light.warn_fg, 0xB45309FF),
        (light.info_bg, 0xEEF2FFFF),
        (light.seg, 0xF4F4F5FF),
        (light.seg_on, 0xFFFFFFFF),
        (dark.page, 0x09090BFF),
        (dark.bg, 0x09090BFF),
        (dark.card, 0x111114FF),
        (dark.hov, 0x1B1B20FF),
        (dark.sel, 0x17171CFF),
        (dark.b1, 0x1F1F25FF),
        (dark.b2, 0x2A2A31FF),
        (dark.b3, 0x232329FF),
        (dark.b4, 0x3A3A42FF),
        (dark.tx, 0xF4F4F5FF),
        (dark.tx2, 0xD4D4D8FF),
        (light.tx3, 0x52525BFF),
        (dark.tx3, 0xA1A1AAFF),
        (light.ok_bg, 0xECFDF3FF),
        (light.ok_fg, 0x15803DFF),
        (dark.ok_bg, 0x22C55E1F),
        (dark.ok_fg, 0x4ADE80FF),
        (light.track, 0xF0F0F2FF),
        (dark.track, 0x1F1F25FF),
        (light.sh, 0x1010140A),
        (dark.sh, 0x00000000),
        (dark.mu, 0xA1A1AAFF),
        (dark.mu2, 0x8B8B95FF),
        (dark.acc_fill, 0x5B5BD6FF), // GAPS PT1: owner chose AA over #6366F1
        (dark.pri, 0xF4F4F5FF),
        (dark.onpri, 0x0A0A0BFF),
        (dark.bad, 0xF87171FF),
        (dark.bad_bg, 0xEF444424),
        (dark.bad_fg, 0xFCA5A5FF),
        (dark.warn_bg, 0xF59E0B24),
        (dark.warn_fg, 0xFBBF24FF),
        (dark.info_bg, 0x6366F129),
        (dark.seg, 0x141418FF),
        (dark.seg_on, 0x26262DFF),
        (light.seg_drop, 0x10101414),
        (light.seg_ring, 0xE7E7EAFF),
        (dark.seg_drop, 0x00000000),
        (dark.seg_ring, 0x34343CFF),
    ] {
        assert_eq!(got, argb(want), "{want:08X}");
    }
}

#[test]
fn the_status_and_board_tokens_match_the_design() {
    let (light, dark) = (page(Mode::Light), page(Mode::Dark));
    // Status icon colours: to do, in progress, in review, done (`Main.dc.html:328-331`).
    assert_eq!(
        light.status_icons,
        [0x71717AFF, 0xD57406FF, 0x6366F1FF, 0x16A149FF].map(argb) // GAPS PT3
    );
    assert_eq!(
        dark.status_icons,
        [0xA1A1AAFF, 0xF59E0BFF, 0x818CF8FF, 0x22C55EFF].map(argb)
    );
    // Status pills, to do to done: fill and text (`Main.dc.html:328-331`).
    assert_eq!(
        light.status_pills,
        [
            (0xF4F4F5FF, 0x3F3F46FF),
            (0xFFF7EDFF, 0xB45309FF),
            (0xEEF2FFFF, 0x4338CAFF),
            (0xECFDF3FF, 0x15803DFF),
        ]
        .map(|(bg, fg)| (argb(bg), argb(fg)))
    );
    assert_eq!(
        dark.status_pills,
        [
            (0x1F1F25FF, 0xD4D4D8FF),
            (0xF59E0B24, 0xFBBF24FF),
            (0x6366F129, 0xA5B4FCFF),
            (0x22C55E24, 0x4ADE80FF),
        ]
        .map(|(bg, fg)| (argb(bg), argb(fg)))
    );
    // The board: column well and edge, empty drop zone, drop target, late dates, hover shadow
    // (`Main.dc.html:15-16, 383, 390`; alphas are the design's .10 and .45 and .07 of 255).
    for (got, want) in [
        (light.col, 0xF6F6F7FF),
        (light.col_bd, 0xEEEEF0FF),
        (light.dash, 0xD9D9DEFF),
        (light.drop_bg, 0xEEF0FFFF),
        (light.drop_bd, 0xA5B4FCFF),
        (light.late, 0xB91C1CFF),
        (light.sh_h, 0x10101412),
        (dark.col, 0x0E0E11FF),
        (dark.col_bd, 0x1A1A1FFF),
        (dark.dash, 0x2E2E36FF),
        (dark.drop_bg, 0x6366F11A),
        (dark.drop_bd, 0x4F46E5FF),
        (dark.late, 0xF87171FF),
        (dark.sh_h, 0x00000073),
        (light.row_hov, 0xFAFAFAFF),
        (light.thead, 0xFAFAFAFF),
        (light.row_sel, 0xF5F5FFFF),
        (dark.row_hov, 0x121215FF),
        (dark.thead, 0x0E0E11FF),
        (dark.row_sel, 0x6366F11A),
        (light.scrim, 0x0A0A0B2E),
        (dark.scrim, 0x0A0A0B2E),
        (light.sheet_sh, 0x10101424),
        (dark.sheet_sh, 0x10101424),
        (light.check_on, 0x16A34AFF),
        (dark.check_on, 0x22C55EFF),
        (light.modal_scrim, 0x0A0A0B66),
        (dark.modal_scrim, 0x0A0A0B66),
        (light.pop_sh, 0x1010141F),
        (dark.pop_sh, 0x0000008C),
        (SUBTASKS_BAR, 0x22C55EFF),
        (BULK_EDGE, 0x7F7F7F59),
    ] {
        assert_eq!(got, argb(want), "{want:08X}");
    }
}

#[test]
fn avatars_take_the_designs_pairs_in_join_order() {
    assert_eq!(avatar(0, Mode::Light), (argb(0xE0E7FFFF), argb(0x3730A3FF)));
    assert_eq!(avatar(3, Mode::Dark), (argb(0x4A3410FF), argb(0xFDE68AFF)));
    assert_eq!(
        avatar(8, Mode::Light),
        avatar(1, Mode::Light),
        "pairs repeat"
    );
}
