use std::{io::Cursor, time::Instant};

use image::{Rgba, RgbaImage};

use super::*;

fn png(wide: u32, high: u32) -> Vec<u8> {
    let picture = RgbaImage::from_pixel(wide, high, Rgba([200, 40, 40, 255]));
    let mut file = Cursor::new(Vec::new());
    picture.write_to(&mut file, ImageFormat::Png).unwrap();
    file.into_inner()
}

#[test]
fn a_strip_is_cut_before_it_is_enlarged() {
    for (wide, high) in [(2048, 1), (1, 2048), (300, 512)] {
        let began = Instant::now();
        let made = shrink(&png(wide, high), cut).unwrap();
        let square = image::load_from_memory(&made).unwrap();
        assert_eq!((square.width(), square.height()), (SIDE, SIDE));
        assert!(began.elapsed().as_secs() < 5, "{:?}", began.elapsed());
    }
}
