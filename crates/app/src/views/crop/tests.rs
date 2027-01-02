use super::*;

#[test]
fn the_square_never_leaves_the_picture() {
    let mut part = Part::of((1200., 800.));
    assert_eq!(part.square(), (200, 0, 800));
    part.drag((-10_000., 50.));
    assert_eq!(part.square(), (400, 0, 800), "to its right edge");
    part.zoom_to(2.);
    let (left, top, side) = part.square();
    assert_eq!(side, 400);
    assert!(left + side <= 1200 && top + side <= 800);
    part.zoom_to(99.);
    assert_eq!(part.square().2, 200, "four times is the closest");
    part.zoom_to(0.1);
    assert_eq!(part.square().2, 800);
}

#[test]
fn what_is_sent_is_a_small_square_of_the_part_chosen() {
    let source = RgbaImage::from_fn(1200, 800, |x, _| {
        image::Rgba([if x < 400 { 255 } else { 0 }, 0, 0, 255])
    });
    let file = cut(&source, (400, 0, 800)).unwrap();
    let sent = image::load_from_memory(&file).unwrap().into_rgba8();
    assert_eq!(sent.dimensions(), (512, 512));
    assert_eq!(sent.get_pixel(256, 256).0, [0, 0, 0, 255]);
    let file = cut(&source, (0, 0, 100)).unwrap();
    assert_eq!(image::load_from_memory(&file).unwrap().width(), 100);
}

#[test]
fn a_file_that_is_no_picture_says_so() {
    let place = std::env::temp_dir().join(format!("loomis-{}.png", uuid::Uuid::now_v7()));
    std::fs::write(&place, b"not a picture").unwrap();
    assert!(open(&place).unwrap_err().contains("PNG, JPEG or WebP"));
    RgbaImage::new(20, 200).save(&place).unwrap();
    assert!(open(&place).unwrap_err().contains("too small"));
    RgbaImage::new(3000, 200).save(&place).unwrap();
    assert_eq!(open(&place).unwrap().width(), SOURCE_SIDE);
    std::fs::remove_file(&place).unwrap();
}
