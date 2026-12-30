//! The inbox: who wrote, and one conversation about a task.
use gpui_kit::rgb;

use super::{AMBER, INDIGO, TEAL, Tile};
use crate::shell::film::{
    letters::Face::{Mono, Regular, SemiBold},
    score::area,
};

pub(super) fn inbox(tile: &mut Tile<'_, '_>, _: f32) {
    let page = tile.page;
    tile.frame("Notifications", Some(3));
    tile.fill(1, area(156., 23., 1., 262.), 0., page.b1);
    tile.write(38., 32., (11., SemiBold), "Notifications", page.tx);
    let threads = [
        ("Rohan Shrestha", rgb(TEAL), 0.85, true),
        ("Dev Karki", rgb(AMBER), 0.7, true),
        ("GitHub", page.track, 0.75, false),
        ("Budget alert", page.track, 0.6, false),
    ];
    for (index, (name, face, share, new)) in (0_u8..).zip(threads) {
        let y = 53.3 + 30.05 * f32::from(index);
        if index == 0 {
            tile.fill(1, area(34., y, 115., 27.05), 5., page.seg);
        }
        tile.disc(4, 43.5, y + 13.5, 5.5, face);
        let line = if index == 0 { page.b2 } else { page.seg };
        tile.fill(4, area(55., y + 18., 79. * share, 4.), 2., line);
        let weight = if new { SemiBold } else { Regular };
        tile.write(55., y + 5., (8.5, weight), name, page.tx);
        if new {
            tile.disc(4, 142.5, y + 13.5, 2.5, page.acc);
        }
    }
    let id = tile.write(167., 32.6, (7.5, Mono), "WEB-102", page.mu);
    let about = "Sign-in with Google and Microsoft";
    tile.write(173. + id, 32., (8.5, SemiBold), about, page.tx);
    tile.row(49., 167., 429.);
    let said = |tile: &mut Tile<'_, '_>, y: f32, wide: f32, lines: &[&'static str]| {
        let tall = lines.iter().fold(12., |tall: f32, _| tall + 10.9);
        tile.disc(4, 172.5, y + tall - 5.5, 5.5, rgb(TEAL));
        tile.fill(4, area(184., y, wide, tall), 8., page.seg);
        tile.edge(5, area(184., y, wide, tall), 8., page.b2);
        for (index, line) in (0_u8..).zip(lines) {
            let top = y + 6.5 + 10.9 * f32::from(index);
            tile.write(192., top, (7.5, Regular), line, page.tx);
        }
    };
    let first = [
        "PKCE flow works end to end, tokens in",
        "Credential Manager.",
    ];
    said(tile, 55., 158., &first);
    tile.fill(4, area(262., 94., 167., 31.8), 8., rgb(INDIGO));
    let answer = ["Does refresh survive the app being", "closed overnight?"];
    for (index, line) in (0_u8..).zip(answer) {
        let top = 99.5 + 10.9 * f32::from(index);
        tile.write(269., top, (7.5, Regular), line, rgb(0x00FF_FFFF));
    }
    tile.fill(4, area(256., 131., 84., 14.5), 7.2, page.card);
    tile.edge(5, area(256., 131., 84., 14.5), 7.2, page.b1);
    tile.write_mid(298., 134., (6.5, Regular), "Rohan opened PR #48", page.tx3);
    said(
        tile,
        150.5,
        166.,
        &["@Asha can you review it before Monday?"],
    );
    let composer = area(167., 251., 262., 25.1);
    tile.fill(4, composer, 7., page.card);
    tile.edge(5, composer, 7., page.b2);
    tile.write(174., 258.6, (7.5, Regular), "Message Rohan, Dev…", page.mu);
    tile.fill(4, area(394., 257., 28., 13.1), 4., rgb(INDIGO));
    tile.write_mid(408., 259., (7., Regular), "Send", rgb(0x00FF_FFFF));
}
