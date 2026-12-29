//! The abstract shapes a workspace without a picture can wear. Each is two forms on a ground of two
//! colours, drawn in a square of 64: both apps draw the same ones from here.

use crate::WorkspaceId;

/// How many looks there are: every shape in every colour.
#[allow(clippy::cast_possible_truncation, reason = "12 by 8")]
pub const WORKSPACE_LOOKS: u8 = (SHAPES.len() * GROUNDS.len()) as u8;
/// How many colours each shape comes in: looks that follow each other differ in colour first.
pub const WORKSPACE_COLOURS: u8 = 8;

/// A shape in its colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Look {
    /// `0xRRGGBB` at the top left and at the bottom right.
    pub ground: (u32, u32),
    /// SVG path data, to fill with white that lets half of the ground through.
    pub back: &'static str,
    /// SVG path data, to fill with white.
    pub front: &'static str,
}

const GROUNDS: [(u32, u32); WORKSPACE_COLOURS as usize] = [
    (0x7C_6C_F5, 0x46_32_D9),
    (0x4C_9D_FF, 0x1F_5F_E0),
    (0x2B_B5_A4, 0x0A_7F_76),
    (0x4F_B8_63, 0x1B_82_40),
    (0xF2_A5_3A, 0xD0_6A_00),
    (0xFF_86_70, 0xDB_44_35),
    (0xF0_6B_AC, 0xC0_29_78),
    (0x71_78_86, 0x2B_30_3B),
];

const SHAPES: [(&str, &str); 12] = [
    // Four petals.
    (
        "M32 32H52A20 20 0 0 1 32 52ZM32 32H12A20 20 0 0 1 32 12Z",
        "M32 32V12A20 20 0 0 1 52 32ZM32 32V52A20 20 0 0 1 12 32Z",
    ),
    // Two discs.
    (
        "M11 32A14 14 0 0 1 39 32A14 14 0 0 1 11 32Z",
        "M25 32A14 14 0 0 1 53 32A14 14 0 0 1 25 32Z",
    ),
    // Two waves.
    (
        "M12 21C19 13 25 13 32 21C39 29 45 29 52 21V31C45 39 39 39 32 31C25 23 19 23 12 31Z",
        "M12 38C19 30 25 30 32 38C39 46 45 46 52 38V48C45 56 39 56 32 48C25 40 19 40 12 48Z",
    ),
    // Three bars.
    (
        "M14 35A4 4 0 0 1 22 35V48A4 4 0 0 1 14 48ZM42 27A4 4 0 0 1 50 27V48A4 4 0 0 1 42 48Z",
        "M28 16A4 4 0 0 1 36 16V48A4 4 0 0 1 28 48Z",
    ),
    // Two halves of a disc, one slid.
    ("M20 30A16 16 0 0 1 52 30Z", "M12 34A16 16 0 0 0 44 34Z"),
    // A turning ring.
    (
        "M32 12A20 20 0 1 1 12 32H21A11 11 0 1 0 32 21Z",
        "M12 27A15 15 0 0 1 27 12V21A6 6 0 0 0 21 27Z",
    ),
    // A folded diamond.
    ("M32 10L10 32L32 54Z", "M32 10L54 32L32 54Z"),
    // An open book.
    ("M12 18L32 29V51L12 40Z", "M52 18L32 29V51L52 40Z"),
    // Two leaves.
    (
        "M32 52C32 34 24 22 10 14C10 36 18 48 32 52Z",
        "M32 52C32 34 40 22 54 14C54 36 46 48 32 52Z",
    ),
    // An arch in an arch.
    (
        "M12 50V32A20 20 0 0 1 52 32V50H43V32A11 11 0 0 0 21 32V50Z",
        "M26 50V33A6 6 0 0 1 38 33V50Z",
    ),
    // Two quarters.
    (
        "M50 50A24 24 0 0 1 26 26H50Z",
        "M14 14A24 24 0 0 1 38 38H14Z",
    ),
    // A spark on a disc.
    (
        "M18 32A14 14 0 0 1 46 32A14 14 0 0 1 18 32Z",
        "M32 10C33 25 39 31 54 32C39 33 33 39 32 54C31 39 25 33 10 32C25 31 31 25 32 10Z",
    ),
];

/// The look of a workspace that nobody chose one for: always the same one.
#[must_use]
pub fn usual_look(workspace: WorkspaceId) -> u8 {
    workspace.as_uuid().as_bytes()[15] % WORKSPACE_LOOKS
}

/// The look numbered `number`: `None` from [`WORKSPACE_LOOKS`] on.
#[must_use]
pub fn workspace_look(number: u8) -> Option<Look> {
    let (back, front) = *SHAPES.get(usize::from(number / WORKSPACE_COLOURS))?;
    let ground = GROUNDS[usize::from(number % WORKSPACE_COLOURS)];
    Some(Look {
        ground,
        back,
        front,
    })
}
