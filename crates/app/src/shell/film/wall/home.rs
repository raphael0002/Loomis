//! The wall's first column: Home, the members and the design system.
use gpui_kit::rgb;

use super::{AMBER, BOTTOM, GREEN, INDIGO, INSIDE, LEFT, PINK, RED, TEAL, TOP, Tile, VIOLET};
use crate::shell::film::{
    letters::Face::{Medium, Mono, Regular, SemiBold},
    score::area,
};

pub(super) fn home(tile: &mut Tile<'_, '_>, _: f32) {
    let page = tile.page;
    tile.frame("Home", Some(0));
    tile.write(LEFT, TOP, (11., SemiBold), "Good evening, Asha", page.tx);
    tile.write_to(427., 35., (7.5, Regular), "Friday, Dec 11", page.mu);
    let measures: [(&str, &str, [f32; 7], u32); 4] = [
        (
            "Hours this week",
            "31h 40m",
            [12., 9., 10., 6., 7., 3., 4.],
            0x0063_66F1,
        ),
        ("Open tasks", "14", [4., 6., 5., 8., 7., 9., 10.], GREEN),
        (
            "Budget used",
            "58%",
            [13., 11.3, 9.6, 8., 6.3, 5., 4.],
            AMBER,
        ),
        ("Throughput", "18.3", [10., 8., 9., 5., 7., 3., 2.], VIOLET),
    ];
    for (index, (name, value, trend, colour)) in (0_u8..).zip(measures) {
        let x = LEFT + 98.5 * f32::from(index);
        tile.boxed(area(x, 55.3, 92.5, 58.));
        tile.write(x + 9., 62.3, (7.5, Regular), name, page.mu);
        tile.write(x + 9., 76., (11., Mono), value, page.tx);
        let points: Vec<_> = (0_u8..)
            .zip(trend)
            .map(|(step, y)| (x + 20.5 + 8.57 * f32::from(step), 94.4 + y * 0.857))
            .collect();
        tile.line(&points, 1.3, None, rgb(colour));
    }
    tile.boxed(area(LEFT, 121.3, 260., BOTTOM - 121.3));
    tile.write(48., 128.3, (8.5, Medium), "Focus", page.tx);
    let tasks = [
        (
            "Review the OAuth PKCE flow",
            "WEB-102",
            Some(page.status_icons[1]),
        ),
        (
            "Timeline zoom levels",
            "WEB-107",
            Some(page.status_icons[0]),
        ),
        ("Invoice PDF layout", "API-21", Some(page.acc)),
        ("Button and input tokens", "DS-14", None),
    ];
    for (index, (name, id, open)) in (0_u8..).zip(tasks) {
        let y = 145.35 + 17.05 * f32::from(index);
        if let Some(colour) = open {
            tile.ring(51., y + 5.5, 3., colour);
        } else {
            tile.disc(4, 51., y + 5.5, 3., rgb(GREEN));
        }
        let colour = if open.is_some() { page.tx } else { page.mu };
        tile.write(60., y, (8.5, Regular), name, colour);
        tile.write_to(290., y + 0.6, (7.5, Mono), id, page.mu);
    }
    tile.boxed(area(307., 121.3, 120., BOTTOM - 121.3));
    tile.write(316., 128.3, (8.5, Medium), "Hours", page.tx);
    for (index, share) in (0_u8..).zip([0.68, 0.75, 0.6, 0.73, 0.54]) {
        let tall = 124.6 * share;
        let bar = area(316. + 21.2 * f32::from(index), 268. - tall, 17.2, tall);
        tile.fill(4, bar, 2., if index == 4 { page.acc } else { page.b4 });
    }
}

pub(super) fn members(tile: &mut Tile<'_, '_>, _: f32) {
    let page = tile.page;
    tile.frame("Settings · Members", Some(4));
    tile.fill(1, area(112., 23., 1., 262.), 0., page.b1);
    let sections = [
        "General",
        "Members",
        "Roles",
        "Rates",
        "Integrations",
        "Billing",
    ];
    for (index, name) in (0_u8..).zip(sections) {
        let y = TOP + 20.05 * f32::from(index);
        if index == 1 {
            tile.fill(4, area(35., y, 69., 17.05), 4., page.hov);
        }
        let colour = if index == 1 { page.tx } else { page.mu };
        tile.write(40., y + 3., (8.5, Regular), name, colour);
    }
    tile.write(125., 33.7, (11., SemiBold), "Members", page.tx);
    tile.fill(4, area(391., TOP, 36., 15.75), 4., rgb(INDIGO));
    tile.write_mid(409., 36., (7.5, Regular), "Invite", rgb(0x00FF_FFFF));
    for (x, name) in [(125., "Name"), (325., "Role"), (387., "Finance")] {
        tile.write(x, 56.75, (7.5, Regular), name, page.mu);
    }
    tile.row(71.5, 125., 427.);
    let people = [
        ("Asha Gurung", "Owner", page.acc, 0.6, true),
        ("Rohan Shrestha", "Admin", rgb(TEAL), 0.7, true),
        ("Mina Tamang", "Member", rgb(PINK), 0.55, false),
        ("Dev Karki", "Member", rgb(AMBER), 0.5, false),
    ];
    for (index, (name, role, face, share, finance)) in (0_u8..).zip(people) {
        let y = 83.5 + 31.05 * f32::from(index);
        tile.disc(4, 130.5, y + 8.5, 5.5, face);
        tile.write(142., y, (8.5, Regular), name, page.tx);
        tile.fill(4, area(142., y + 13., 177. * share, 4.), 2., page.seg);
        tile.write(325., y + 3.6, (7.5, Regular), role, page.mu);
        let track = if finance { rgb(GREEN) } else { page.b4 };
        tile.fill(4, area(387., y + 4., 16., 9.), 4.5, track);
        let knob = if finance { 398.5 } else { 391.5 };
        tile.disc(5, knob, y + 8.5, 3.5, rgb(0x00FF_FFFF));
    }
}

pub(super) fn design_system(tile: &mut Tile<'_, '_>, _: f32) {
    let page = tile.page;
    tile.frame("Design system", None);
    let swatches = [
        page.bg,
        page.seg,
        rgb(INDIGO),
        page.acc,
        rgb(GREEN),
        rgb(AMBER),
        rgb(RED),
    ];
    for (index, colour) in (0_u8..).zip(swatches) {
        let part = area(15. + 39. * f32::from(index), 35., 34., 34.);
        tile.fill(4, part, 7., colour);
        if index == 0 {
            tile.edge(5, part, 7., page.b2);
        }
    }
    tile.write(15., 74., (34., SemiBold), "Aa", page.tx);
    tile.write(72., 88., (20., Mono), "0:42", page.tx3);
    tile.write_to(
        15. + INSIDE + 22.,
        103.,
        (7.5, Regular),
        "Geist · Geist Mono",
        page.mu,
    );
    tile.fill(4, area(15., 123., 50., 20.4), 5., rgb(INDIGO));
    tile.write_mid(40., 128., (8., Regular), "Primary", rgb(0x00FF_FFFF));
    tile.edge(4, area(71., 123., 60., 20.4), 5., page.b2);
    tile.write_mid(101., 128., (8., Regular), "Secondary", page.tx);
    tile.segments(137., 123.3, &["Board", "List", "Timeline"], 0);
}
