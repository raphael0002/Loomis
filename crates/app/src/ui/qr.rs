//! A QR code of a short text: version 6 with the least correction, which holds 134 bytes. One size
//! is enough for the link that sets up a code app.
use gpui_kit::{Bounds, Div, canvas, div, fill, point, prelude::*, rgb, size};

use crate::scale::px;

/// Squares on a side, and the quiet ones around them.
const SIDE: usize = 41;
const QUIET: usize = 4;
const TEXT_MAX: usize = 134;
/// Two blocks of so many bytes, each with so many to correct it.
const BLOCK: usize = 68;
const CHECK: usize = 18;
/// The least correction and the first mask, with their own check bits.
const FORMAT: u32 = 0b111_0111_1100_0100;

type Squares = [[bool; SIDE]; SIDE];

/// `text` as dark squares; `None` when it is too long.
fn squares(text: &str) -> Option<Squares> {
    let mut code = [[None; SIDE]; SIDE];
    for (row, column) in [(0, 0), (0, SIDE - 7), (SIDE - 7, 0)] {
        finder(&mut code, row, column);
    }
    for at in 8..SIDE - 8 {
        code[6][at] = Some(at % 2 == 0);
        code[at][6] = Some(at % 2 == 0);
    }
    for row in 0..5_usize {
        for column in 0..5_usize {
            let ring = row.abs_diff(2).max(column.abs_diff(2));
            code[SIDE - 9 + row][SIDE - 9 + column] = Some(ring != 1);
        }
    }
    for at in 0..15 {
        let dark = Some(FORMAT >> (14 - at) & 1 == 1);
        let (row, column) = match at {
            0..6 => (8, at),
            6 => (8, 7),
            7 => (8, 8),
            8 => (7, 8),
            _ => (14 - at, 8),
        };
        code[row][column] = dark;
        if at < 7 {
            code[SIDE - 1 - at][8] = dark;
        } else {
            code[8][SIDE - 15 + at] = dark;
        }
    }
    code[SIDE - 8][8] = Some(true);

    let bytes = bytes(text)?;
    let mut bits = bytes
        .iter()
        .flat_map(|byte| (0..8).rev().map(move |bit| byte >> bit & 1 == 1));
    // Two columns at a time from the right, up and down in turn; the line of dots is no column.
    let pairs = (0..SIDE / 2).map(|pair| SIDE - 1 - 2 * pair);
    for (turn, right) in pairs.enumerate() {
        let right = if right <= 6 { right - 1 } else { right };
        for step in 0..SIDE {
            let row = if turn % 2 == 0 { SIDE - 1 - step } else { step };
            for column in [right, right - 1] {
                if code[row][column].is_none() {
                    let dark = bits.next().unwrap_or(false);
                    code[row][column] = Some(dark != ((row + column) % 2 == 0));
                }
            }
        }
    }
    Some(code.map(|row| row.map(|dark| dark == Some(true))))
}

/// The big square of a corner, with the light line around it.
fn finder(code: &mut [[Option<bool>; SIDE]; SIDE], row: usize, column: usize) {
    for down in 0..9_usize {
        for across in 0..9_usize {
            // One off, for the line around it.
            let (Some(row), Some(column)) = (
                (row + down).checked_sub(1),
                (column + across).checked_sub(1),
            ) else {
                continue;
            };
            if row < SIDE && column < SIDE {
                let ring = down.abs_diff(4).max(across.abs_diff(4));
                code[row][column] = Some(ring != 2 && ring != 4);
            }
        }
    }
}

/// What the code holds, in the order it is laid out: both blocks by turns, then their checks.
fn bytes(text: &str) -> Option<Vec<u8>> {
    let long = u8::try_from(text.len()).ok()?;
    if text.len() > TEXT_MAX {
        return None;
    }
    // Four bits say "bytes", eight how many: everything is half a byte off, and ends with zeros.
    let mut held = vec![0x40 | long >> 4];
    let mut half = long << 4;
    for byte in text.bytes() {
        held.push(half | byte >> 4);
        half = byte << 4;
    }
    held.push(half);
    held.extend([0xEC, 0x11].iter().cycle().take(2 * BLOCK - held.len()));
    let (one, two) = held.split_at(BLOCK);
    let (check_one, check_two) = (check(one), check(two));
    let by_turns = |one: &[u8], two: &[u8]| -> Vec<u8> {
        let pairs = one.iter().zip(two);
        pairs.flat_map(|(one, two)| [*one, *two]).collect()
    };
    let mut all = by_turns(one, two);
    all.extend(by_turns(&check_one, &check_two));
    Some(all)
}

/// The Reed-Solomon bytes of a block: what is left of it after dividing by the generator.
fn check(block: &[u8]) -> [u8; CHECK] {
    let mut generator = [0; CHECK];
    generator[CHECK - 1] = 1;
    let mut root = 1;
    for _ in 0..CHECK {
        for at in 0..CHECK {
            generator[at] = times(generator[at], root);
            if let Some(next) = generator.get(at + 1).copied() {
                generator[at] ^= next;
            }
        }
        root = times(root, 2);
    }
    let mut left = [0; CHECK];
    for byte in block {
        let lead = byte ^ left[0];
        left.rotate_left(1);
        left[CHECK - 1] = 0;
        for (left, of) in left.iter_mut().zip(generator) {
            *left ^= times(of, lead);
        }
    }
    left
}

/// Multiplies in the field QR codes count in.
fn times(one: u8, two: u8) -> u8 {
    let (mut product, mut one) = (0, one);
    for bit in 0..8 {
        if two >> bit & 1 == 1 {
            product ^= one;
        }
        one = one << 1 ^ if one & 0x80 == 0 { 0 } else { 0x1D };
    }
    product
}

/// `text` as a picture `wide` pixels wide, dark on white in every theme: phones read nothing else
/// well.
#[expect(clippy::cast_precision_loss, reason = "at most 49 squares")]
pub(crate) fn picture(text: &str, wide: f32) -> Option<Div> {
    let code = squares(text)?;
    let paint = canvas(
        |_, _, _| {},
        move |bounds: Bounds<_>, (), window, _| {
            let one = bounds.size.width / (SIDE + 2 * QUIET) as f32;
            for (row, squares) in code.iter().enumerate() {
                for column in (0..SIDE).filter(|column| squares[*column]) {
                    let corner = point(one * (column + QUIET) as f32, one * (row + QUIET) as f32);
                    // A little over the edge: else light lines show between the squares.
                    let square = Bounds::new(bounds.origin + corner, size(one * 1.04, one * 1.04));
                    window.paint_quad(fill(square, rgb(0)));
                }
            }
        },
    );
    let ground = div().size(px(wide)).flex_none().rounded(px(10.));
    Some(ground.bg(rgb(0x00ff_ffff)).child(paint.size_full()))
}

#[cfg(test)]
mod tests;
