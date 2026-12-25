//! The wall of windows, as `SignIn.dc.html:71-194` lays it out: nine windows of 440 by 286 in
//! three columns, their text in the design's sizes. Everything in a window is placed from its
//! top left corner.
use gpui_kit::{Rgba, SharedString, rgb};

use super::{
    letters::{Face, label},
    score::{self, Area, CARD, CARDS_TOP, Hero, STEP, area},
    stage::{Stage, Words},
};
use crate::ui::tokens::PageColors;

mod home;
mod inbox;
mod money;
mod plan;

const WIDE: f32 = 440.;
const TALL: f32 = 286.;
/// A window's content: past its edge, title bar, rail and padding.
const LEFT: f32 = 39.;
const TOP: f32 = 33.;
const INSIDE: f32 = 388.;
const BOTTOM: f32 = 275.;

const AMBER: u32 = 0x00F5_9E0B;
const GREEN: u32 = 0x0022_C55E;
const TEAL: u32 = 0x003C_CBBE;
const PINK: u32 = 0x00F2_7BA0;
const RED: u32 = 0x00EF_4444;
const VIOLET: u32 = 0x00B7_94F6;
const INDIGO: u32 = 0x005B_5BD6;

/// `--tileSh`: 24 px down, blurred by 48, drawn small and stretched.
const SHADOW: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="640" height="480" viewBox="0 0 640 480"><filter id="b" x="0" y="0" width="640" height="480" filterUnits="userSpaceOnUse"><feGaussianBlur stdDeviation="24"/></filter><rect x="100" y="97" width="440" height="286" rx="12" filter="url(#b)"/></svg>"#;

/// One window being drawn: sizes and places are its own.
struct Tile<'s, 'a> {
    stage: &'s mut Stage<'a>,
    x: f32,
    y: f32,
    page: &'s PageColors,
}

impl Tile<'_, '_> {
    fn on(&self, part: Area) -> Area {
        area(self.x + part.x, self.y + part.y, part.w, part.h)
    }

    fn fill(&mut self, layer: u8, part: Area, radius: f32, colour: Rgba) {
        let part = self.on(part);
        self.stage.round(layer, part, radius, colour);
    }

    fn edge(&mut self, layer: u8, part: Area, radius: f32, colour: Rgba) {
        let part = self.on(part);
        self.stage.edge(layer, part, radius, 1., colour);
    }

    fn disc(&mut self, layer: u8, x: f32, y: f32, radius: f32, colour: Rgba) {
        self.stage
            .disc(layer, (self.x + x, self.y + y), radius, colour);
    }

    /// A status circle: an outline of 1.2, as the design's `border:1.2px solid`.
    fn ring(&mut self, x: f32, y: f32, radius: f32, colour: Rgba) {
        let part = self.on(area(x - radius, y - radius, 2. * radius, 2. * radius));
        self.stage.edge(4, part, radius, 1.2, colour);
    }

    fn row(&mut self, y: f32, from: f32, to: f32) {
        let colour = self.page.b1;
        self.fill(1, area(from, y, to - from, 1.), 0., colour);
    }

    fn line(&mut self, points: &[(f32, f32)], wide: f32, dash: Option<f32>, colour: Rgba) {
        let points: Vec<_> = points
            .iter()
            .map(|(x, y)| (self.x + x, self.y + y))
            .collect();
        self.stage.line(&points, wide, dash, colour);
    }

    fn write(&mut self, x: f32, y: f32, style: (f32, Face), text: &'static str, to: Rgba) -> f32 {
        let words = Words {
            at: (self.x + x, self.y + y),
            size: style.0,
            face: style.1,
        };
        self.stage.words(words, text, to)
    }

    /// Words that end at `x`.
    fn write_to(&mut self, x: f32, y: f32, style: (f32, Face), text: &'static str, to: Rgba) {
        let reach = label(style.1, text).advance * style.0;
        self.write(x - reach, y, style, text, to);
    }

    /// Words around `x`.
    fn write_mid(&mut self, x: f32, y: f32, style: (f32, Face), text: &'static str, to: Rgba) {
        let reach = label(style.1, text).advance * style.0;
        self.write(x - reach / 2., y, style, text, to);
    }

    /// `.bx`: a white box with a hairline.
    fn boxed(&mut self, part: Area) {
        let (card, line) = (self.page.card, self.page.b1);
        self.fill(2, part, 7., card);
        self.edge(3, part, 7., line);
    }

    /// `.pl`: a segmented control from `x`; returns its width.
    fn segments(&mut self, x: f32, y: f32, items: &[&'static str], on: usize) -> f32 {
        let widths: Vec<_> = items
            .iter()
            .map(|item| label(Face::Medium, item).advance * 7.5 + 14.)
            .collect();
        let gaps = items.iter().skip(1).fold(0., |sum: f32, _| sum + 1.);
        let whole = widths.iter().sum::<f32>() + gaps + 6.;
        let (card, line) = (self.page.card, self.page.b1);
        self.fill(2, area(x, y, whole, 19.75), 5., card);
        self.edge(3, area(x, y, whole, 19.75), 5., line);
        let mut left = x + 3.;
        for (index, (item, wide)) in items.iter().zip(widths).enumerate() {
            let colour = if index == on {
                let raised = self.page.seg;
                self.fill(4, area(left, y + 3., wide, 13.75), 4., raised);
                self.page.tx
            } else {
                self.page.mu
            };
            self.write(left + 7., y + 5., (7.5, Face::Medium), item, colour);
            left += wide + 1.;
        }
        whole
    }

    /// The window itself: shadow, title bar and, with `active`, its rail.
    fn frame(&mut self, title: &'static str, active: Option<u8>) {
        let page = self.page;
        let shadow = area(self.x - 100., self.y - 73., 640., 480.);
        self.stage.drawing(
            &SharedString::from("film/shadow"),
            SHADOW,
            shadow,
            80.,
            page_shadow(page),
        );
        let whole = area(0., 0., WIDE, TALL);
        self.fill(0, whole, 12., page.soft);
        self.edge(1, whole, 12., page.b2);
        self.row(22., 1., WIDE - 1.);
        for x in [13., 23., 33.] {
            self.disc(1, x, 12., 3., page.b2);
        }
        if let Some(active) = active {
            self.fill(1, area(26., 23., 1., 262.), 0., page.b1);
            for index in 0..5_u8 {
                let colour = if index == active {
                    rgb(INDIGO)
                } else {
                    page.track
                };
                let y = 32. + 18. * f32::from(index);
                self.fill(1, area(8.5, y, 10., 10.), 3., colour);
            }
        }
        self.write_mid(222., 6.5, (8.5, Face::Medium), title, page.mu2);
    }
}

fn page_shadow(page: &PageColors) -> Rgba {
    // The design's two shadows: light in the light theme, deep in the dark one.
    if page.soft.r > 0.5 {
        gpui_kit::rgba(0x1010_141F)
    } else {
        gpui_kit::rgba(0x0000_0099)
    }
}

/// The whole wall at `t`.
pub(super) fn draw(stage: &mut Stage<'_>, page: &PageColors, t: f32) {
    type Draw = fn(&mut Tile<'_, '_>, f32);
    let windows: [((f32, f32), Draw); 9] = [
        ((0., 150.), home::home),
        ((0., 456.), home::members),
        ((0., 762.), home::design_system),
        ((460., 306.), inbox::inbox),
        ((460., 612.), plan::list),
        (score::TIMELINE, plan::timeline),
        (score::REPORTS, money::reports),
        (score::TIMESHEET, money::timesheet),
        (score::BOARD, board),
    ];
    for ((x, y), window) in windows {
        // Its shadow reaches further than the window.
        if stage.sees(area(x - 60., y - 40., WIDE + 120., TALL + 140.)) {
            window(&mut Tile { stage, x, y, page }, t);
        }
    }
    hero(stage, page, t);
}

fn board(tile: &mut Tile<'_, '_>, t: f32) {
    let page = tile.page;
    let middle = (tile.x + WIDE / 2., tile.y + TALL / 2.);
    let (x, y) = (tile.x, tile.y);
    let raised = score::raised(t);
    tile.stage.held(middle, 0., 1. + 0.018 * raised, |stage| {
        let tile = &mut Tile { stage, x, y, page };
        tile.frame("Website relaunch · Board", Some(1));
        board_head(tile);
        let cards = score::board(t);
        let names = ["To do", "In progress", "In review", "Done"];
        for (index, name) in (0..4_u8).zip(names) {
            let left = score::column(index);
            let colour = page.status_icons[usize::from(index)];
            if index == 0 {
                tile.ring(left + 3., 145., 3., colour);
            } else {
                tile.disc(4, left + 3., 145., 3., colour);
            }
            tile.write(left + 12., 140.1, (7.5, Face::Regular), name, page.mu);
        }
        let below = |steps: f32| CARDS_TOP + STEP * steps;
        let [first, second] = cards.to_do;
        let review = Some((0.85, page.acc));
        let moving = Some((0.6, rgb(AMBER)));
        let done = cards.done;
        card(tile, (0, below(first)), ["WEB-107", "Timeline zoom"], None);
        card(
            tile,
            (0, below(1. + second)),
            ["WEB-108", "Accessibility"],
            None,
        );
        card(
            tile,
            (1, below(cards.in_progress)),
            ["WEB-105", "Drag and drop"],
            moving,
        );
        card(tile, (2, CARDS_TOP), ["WEB-102", "Google sign-in"], review);
        card(tile, (3, below(done)), ["WEB-110", "Hide rates"], None);
        card(tile, (3, below(1. + done)), ["WEB-104", "Site nav"], None);
        if let Some((column, shown, blue)) = cards.task {
            let place = area(x + score::column(column), y + CARDS_TOP, CARD.0, CARD.1);
            tile.stage.faded(shown, |stage| {
                task(stage, page, place, blue);
                if column == 3 {
                    finished(stage, t);
                }
            });
        }
        if cards.next > 0. {
            let place = area(x + score::column(0), y + CARDS_TOP, CARD.0, CARD.1);
            let grow = 0.94 + 0.06 * cards.next;
            tile.stage.faded(cards.next, |stage| {
                stage.held(place.center(), 0., grow, |stage| {
                    task(stage, page, place, 1.);
                });
            });
        }
    });
}

/// The board's title line, its four measures and its views.
fn board_head(tile: &mut Tile<'_, '_>) {
    let page = tile.page;
    tile.fill(4, area(LEFT, TOP, 14., 14.), 4., page.acc);
    let name = tile.write(59., 33., (11., Face::SemiBold), "Website relaunch", page.tx);
    let pill = area(65. + name, 33.5, 38.5, 13.);
    tile.fill(4, pill, 6.5, page.ok_bg);
    tile.write(
        pill.x + 6.,
        35.5,
        (7., Face::Regular),
        "On track",
        page.ok_fg,
    );
    let faces = [(405.5, page.acc), (412.5, rgb(TEAL)), (421.5, rgb(PINK))];
    for (layer, (x, colour)) in (4_u8..).zip(faces) {
        tile.disc(layer, x, 40., 5.5, colour);
    }
    let measures = [
        ("Progress", "18%", 0.38, page.acc),
        ("Schedule", "28 days", 0.61, page.mu2),
        ("Budget", "$18,420", 0.58, page.acc),
        ("Forecast", "$30,900", 0.97, rgb(AMBER)),
    ];
    for (index, (name, value, share, colour)) in (0_u8..).zip(measures) {
        let x = score::column(index);
        tile.boxed(area(x, 55.3, 92.5, 49.));
        let meter = area(x + 9., 94.4, 74.5, 3.);
        tile.fill(4, meter, 1.5, page.track);
        tile.fill(5, area(meter.x, meter.y, 74.5 * share, 3.), 1.5, colour);
        if index == 0 {
            tile.fill(6, area(meter.x, meter.y, 13.4, 3.), 1.5, rgb(GREEN));
        }
        tile.write(x + 9., 62.3, (7.5, Face::Regular), name, page.mu);
        tile.write(x + 9., 76., (11., Face::Mono), value, page.tx);
    }
    tile.segments(LEFT, 112.4, &["Board", "List", "Timeline"], 0);
}

fn card(
    tile: &mut Tile<'_, '_>,
    (column, y): (u8, f32),
    [id, name]: [&'static str; 2],
    meter: Option<(f32, Rgba)>,
) {
    let page = tile.page;
    let x = score::column(column);
    let tall = if meter.is_some() { 45.8 } else { CARD.1 };
    let whole = area(x, y, CARD.0, tall);
    tile.fill(4, whole, 6., page.card);
    tile.edge(5, whole, 6., page.b2);
    if let Some((share, colour)) = meter {
        tile.fill(6, area(x + 8., y + 35.8, 76.5, 3.), 1.5, page.track);
        tile.fill(7, area(x + 8., y + 35.8, 76.5 * share, 3.), 1.5, colour);
    }
    let title_colour = if column == 3 { page.tx3 } else { page.tx };
    tile.write(x + 8., y + 7., (7.5, Face::Mono), id, page.mu);
    tile.write(x + 8., y + 20.75, (8.5, Face::Regular), name, title_colour);
}

/// The story's task as a card, from an ordinary one to all blue.
fn task(stage: &mut Stage<'_>, page: &PageColors, place: Area, blue: f32) {
    let mix = |plain, strong| crate::motion::lerp_color(plain, strong, blue);
    stage.round(8, place, 6., mix(page.card, page.acc_fill));
    stage.edge(9, place, 6., 1., mix(page.b2, page.acc_fill));
    let white = rgb(0x00FF_FFFF);
    task_words(stage, place, mix(page.mu, white), mix(page.tx, white));
}

fn task_words(stage: &mut Stage<'_>, place: Area, id: Rgba, title: Rgba) {
    let words = |down, size, face| Words {
        at: (place.x + 8., place.y + down),
        size,
        face,
    };
    stage.words(words(7., 7.5, Face::Mono), "WEB-101", id);
    stage.words(words(20.75, 8.5, Face::Regular), "New pricing page", title);
}

/// The green circle and its tick, once the budget line's end has come home.
fn finished(stage: &mut Stage<'_>, t: f32) {
    if t < 9.95 {
        return;
    }
    let (x, y) = score::tick_place();
    let (drawn, light) = score::tick(t);
    if light < 1. {
        let ring = 5.5 + 12. * crate::motion::ease_standard(light);
        let part = area(x - ring, y - ring, 2. * ring, 2. * ring);
        stage.edge(10, part, ring, 1.2, rgb(GREEN).opacity(0.7 * (1. - light)));
    }
    stage.disc(11, (x, y), 5.5, rgb(GREEN));
    let (start, turn, end) = ((x - 2.5, y + 0.2), (x - 0.7, y + 2.), (x + 2.6, y - 1.8));
    let part = |from: (f32, f32), to: (f32, f32), share: f32| {
        let share = share.clamp(0., 1.);
        (
            from.0 + (to.0 - from.0) * share,
            from.1 + (to.1 - from.1) * share,
        )
    };
    let white = rgb(0x00FF_FFFF);
    if drawn > 0.02 {
        let mut points = vec![start, part(start, turn, drawn * 2.8)];
        if drawn > 0.36 {
            points.push(part(turn, end, (drawn - 0.36) / 0.64));
        }
        stage.line(&points, 1.3, None, white);
    }
}

/// The blue shape on its way, and the pointer that starts it.
fn hero(stage: &mut Stage<'_>, page: &PageColors, t: f32) {
    if t < 10.3 {
        let Hero {
            area: place,
            radius,
            words,
            lift,
            done,
        } = score::hero(t);
        let colour = crate::motion::lerp_color(page.acc_fill, rgb(GREEN), done);
        let middle = (score::BOARD.0 + WIDE / 2., score::BOARD.1 + TALL / 2.);
        // On the board it rises with the board.
        let board = 1. + 0.018 * score::with_board(t);
        stage.held(middle, 0., board, |stage| {
            stage.held(place.center(), -2. * lift, 1. + 0.05 * lift, |stage| {
                if lift > 0.01 {
                    // The windows' own shadow, at the card's size.
                    let (wide, tall) = (place.w / WIDE, place.h / TALL);
                    let shade = area(
                        place.x - 100. * wide,
                        place.y - 97. * tall + 7. * lift,
                        640. * wide,
                        480. * tall,
                    );
                    let soft = gpui_kit::rgba(0x1010_1459).opacity(lift);
                    stage.drawing(&SharedString::from("film/shadow"), SHADOW, shade, 80., soft);
                }
                stage.round(1, place, radius, colour);
                stage.faded(words, |stage| {
                    let white = rgb(0x00FF_FFFF);
                    task_words(stage, place, white, white);
                });
            });
        });
        money::amount(stage, page, t);
    }
    pointer(stage, t);
}

fn pointer(stage: &mut Stage<'_>, t: f32) {
    let ((x, y), shown) = score::pointer(t);
    let arrow = [
        (0., 0.),
        (0., 11.6),
        (2.7, 9.1),
        (4.6, 13.2),
        (6.6, 12.3),
        (4.8, 8.3),
        (8.4, 8.),
    ]
    .map(|(dx, dy)| (x + dx, y + dy));
    stage.faded(shown, |stage| {
        stage.shape(0, &arrow, rgb(0x000A_0A0B));
        let mut round = arrow.to_vec();
        round.extend([arrow[0], arrow[1]]);
        stage.line(&round, 0.9, None, rgb(0x00FF_FFFF));
    });
}
