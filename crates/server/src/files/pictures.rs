//! Smaller copies of pictures, in the helper process.
use std::fs;

use domain::{PICTURE_PIXELS_MAX, Quality, copy_size, square_of};
use image::{
    DynamicImage, GenericImageView, ImageDecoder, ImageError, ImageFormat, ImageReader, Limits,
    imageops::FilterType, metadata::Orientation,
};
use protocol::FileCopy;

use super::{
    helper::{Answer, Job, copy_name},
    reader::Trouble::{self, Unreadable},
};

/// Most bytes an unpacked picture may take: 50 megapixels with transparency, or fewer in more
/// than 8 bits.
const UNPACKED_MAX: u64 = 220 * 1024 * 1024;
/// Longest colour profile that a copy takes along.
const PROFILE_MAX: usize = 64 * 1024;

/// A picture as it was unpacked.
pub(super) struct Picture {
    pub(super) image: DynamicImage,
    /// It was a JPEG, so small differences are in it already.
    pub(super) photo: bool,
    /// A page of a document, whose top matters more than its middle.
    pub(super) page: bool,
    /// How to turn it to see it upright.
    turn: Orientation,
    /// Its colours, when they are not the usual ones.
    profile: Option<Vec<u8>>,
}

impl Picture {
    pub(super) const fn page(image: DynamicImage) -> Self {
        Self {
            image,
            photo: false,
            page: true,
            turn: Orientation::NoTransforms,
            profile: None,
        }
    }
}

pub(super) fn copies(job: &Job) -> Result<Answer, Trouble> {
    let original = fs::metadata(&job.file)?.len();
    let (picture, format, located) = open(job)?;
    // Not a GIF or WebP: a small one can hold thousands of pictures, and an app that shows it
    // unpacks them all. The copy is its first.
    let shown_as_is = matches!(format, ImageFormat::Png | ImageFormat::Jpeg)
        && picture.turn == Orientation::NoTransforms
        && !located;
    let drawing = !picture.photo && is_drawing(&picture.image);
    for &copy in &job.copies {
        let bytes = webp(&picture, copy, job.quality, drawing)?;
        // An empty file says: show the original, it is no larger.
        let keep = shown_as_is
            && !copy.square
            && u64::try_from(bytes.len()).is_ok_and(|copied| copied >= original);
        let bytes: &[u8] = if keep { &[] } else { &bytes };
        fs::write(job.out.join(copy_name(copy, job.quality)), bytes)?;
    }
    let (width, height) = picture.image.dimensions();
    let sideways = matches!(
        picture.turn,
        Orientation::Rotate90
            | Orientation::Rotate270
            | Orientation::Rotate90FlipH
            | Orientation::Rotate270FlipH
    );
    let (width, height) = if sideways {
        (height, width)
    } else {
        (width, height)
    };
    Ok(Answer {
        width: Some(width),
        height: Some(height),
        located,
        ..Answer::default()
    })
}

/// Only the system's own errors are the disk's: a picture that ends too early is an error of
/// reading too.
pub(super) fn trouble(error: ImageError) -> Trouble {
    match error {
        ImageError::IoError(error) if error.raw_os_error().is_some() => Trouble::Disk(error),
        _ => Unreadable,
    }
}

/// Unpacks a picture, unless its first bytes say it is too large for that. The last value says
/// whether it tells where it was taken.
fn open(job: &Job) -> Result<(Picture, ImageFormat, bool), Trouble> {
    let mut reader = ImageReader::open(&job.file)?.with_guessed_format()?;
    let format = reader.format().ok_or(Unreadable)?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(UNPACKED_MAX);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(trouble)?;
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > PICTURE_PIXELS_MAX
        || decoder.total_bytes() > UNPACKED_MAX
    {
        return Err(Unreadable);
    }
    // What a camera adds may be broken in a picture that is fine.
    let exif = decoder.exif_metadata().ok().flatten();
    let turn = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let profile = decoder.icc_profile().ok().flatten().filter(|profile| {
        profile.len() <= PROFILE_MAX
            && profile.get(16..20) == Some(b"RGB ")
            && !profile.windows(4).any(|part| part == b"sRGB")
    });
    let image = DynamicImage::from_decoder(decoder).map_err(trouble)?;
    let picture = Picture {
        image,
        photo: format == ImageFormat::Jpeg,
        page: false,
        turn,
        profile,
    };
    Ok((picture, format, exif.is_some_and(|exif| has_place(&exif))))
}

/// Whether camera data (a TIFF directory) points to a place on the map.
pub(super) fn has_place(exif: &[u8]) -> bool {
    const PLACE: u32 = 0x8825;
    let exif = exif.strip_prefix(b"Exif\0\0").unwrap_or(exif);
    let little = exif.starts_with(b"II");
    let number = |at: usize, len: usize| -> Option<u32> {
        let bytes = exif.get(at..at.checked_add(len)?)?;
        let add = |all: u32, b: &u8| (all << 8) | u32::from(*b);
        Some(if little {
            bytes.iter().rev().fold(0, add)
        } else {
            bytes.iter().fold(0, add)
        })
    };
    let Some(at) = number(4, 4).and_then(|at| usize::try_from(at).ok()) else {
        return false;
    };
    let entries = usize::try_from(number(at, 2).unwrap_or(0)).unwrap_or(0);
    (0..entries).any(|entry| number(at.saturating_add(2 + entry * 12), 2) == Some(PLACE))
}

/// Whether a picture is a drawing or a screenshot: there many neighbours are exactly alike, in a
/// photo hardly any.
pub(super) fn is_drawing(image: &DynamicImage) -> bool {
    const LINES: u32 = 100;
    const SPOTS: u32 = 400;
    let (width, height) = image.dimensions();
    if width < 2 {
        return true;
    }
    let (mut alike, mut seen) = (0_u32, 0_u32);
    for line in 0..LINES.min(height) {
        let y = line * (height / LINES.min(height));
        for spot in 0..SPOTS.min(width - 1) {
            let x = spot * ((width - 1) / SPOTS.min(width - 1));
            seen += 1;
            if image.get_pixel(x, y) == image.get_pixel(x + 1, y) {
                alike += 1;
            }
        }
    }
    alike * 10 > seen * 3
}

/// One copy as WebP: without loss for what has sharp edges or see-through parts, otherwise so
/// good that the loss is not seen.
pub(super) fn webp(
    picture: &Picture,
    copy: FileCopy,
    quality: Quality,
    drawing: bool,
) -> Result<Vec<u8>, Trouble> {
    let mut small = shrink(picture, copy);
    small.apply_orientation(picture.turn);
    let see_through =
        small.color().has_alpha() && small.pixels().any(|(_, _, pixel)| pixel[3] < 255);
    let small = if see_through {
        DynamicImage::ImageRgba8(small.into_rgba8())
    } else {
        DynamicImage::ImageRgb8(small.into_rgb8())
    };
    let layout = if see_through {
        webp::PixelLayout::Rgba
    } else {
        webp::PixelLayout::Rgb
    };
    let lossless = quality == Quality::Lossless || !picture.photo && (see_through || drawing);
    let mut how = webp::WebPConfig::new().map_err(|()| Unreadable)?;
    how.lossless = i32::from(lossless);
    how.quality = match quality {
        // Without loss this number is the effort, not the quality.
        _ if lossless => 50.0,
        Quality::Balanced => 78.0,
        Quality::High | Quality::Lossless => 88.0,
    };
    let (width, height) = small.dimensions();
    let made = webp::Encoder::new(small.as_bytes(), layout, width, height)
        .encode_advanced(&how)
        .map_err(|_| Unreadable)?;
    Ok(match &picture.profile {
        Some(profile) => with_profile(&made, profile, (width, height), see_through),
        None => made.to_vec(),
    })
}

/// First roughly to twice the size needed, which is quick, then well.
fn shrink(picture: &Picture, copy: FileCopy) -> DynamicImage {
    let (width, height) = picture.image.dimensions();
    let measured = if copy.square {
        width.min(height)
    } else {
        width.max(height)
    };
    let twice = copy.size.pixels() * 2;
    let rough = (measured > twice).then(|| {
        let part = |side: u32| {
            let scaled = u64::from(side) * u64::from(twice) / u64::from(measured);
            u32::try_from(scaled).unwrap_or(side).max(1)
        };
        picture.image.thumbnail_exact(part(width), part(height))
    });
    let near = rough.as_ref().unwrap_or(&picture.image);
    let cut = copy.square.then(|| {
        let (left, top, side) = square_of(near.width(), near.height(), picture.page);
        near.crop_imm(left, top, side, side)
    });
    let near = cut.as_ref().unwrap_or(near);
    // Measured on the original, so that rounding twice does not change the shape.
    let (to_width, to_height) = if copy.square {
        copy_size(measured, measured, copy.size)
    } else {
        copy_size(width, height, copy.size)
    };
    if near.dimensions() == (to_width, to_height) {
        near.clone()
    } else {
        near.resize_exact(to_width, to_height, FilterType::Lanczos3)
    }
}

/// Puts a colour profile into a WebP file, which the encoder cannot: without it the vivid colours
/// of a phone's photo turn dull. See the WebP container's description, "Extended File Format".
pub(super) fn with_profile(
    webp: &[u8],
    profile: &[u8],
    (width, height): (u32, u32),
    see_through: bool,
) -> Vec<u8> {
    const HEAD: usize = 12;
    const EXTENDED: usize = 18;
    let (has_profile, has_alpha) = (0x20_u8, 0x10_u8);
    let body = webp.get(HEAD..).unwrap_or_default();
    // The encoder writes the extended head itself only for see-through pictures with loss.
    let (flags, body) = if body.starts_with(b"VP8X") {
        let flags = body.get(8).copied().unwrap_or(0);
        (flags, body.get(EXTENDED..).unwrap_or_default())
    } else {
        (if see_through { has_alpha } else { 0 }, body)
    };
    let mut chunks = Vec::with_capacity(body.len() + profile.len() + 64);
    chunks.extend_from_slice(b"WEBPVP8X\x0a\0\0\0");
    chunks.extend_from_slice(&[flags | has_profile, 0, 0, 0]);
    for side in [width, height] {
        chunks.extend_from_slice(&side.saturating_sub(1).to_le_bytes()[..3]);
    }
    chunks.extend_from_slice(b"ICCP");
    chunks.extend_from_slice(&len(profile));
    chunks.extend_from_slice(profile);
    if profile.len() % 2 == 1 {
        chunks.push(0);
    }
    chunks.extend_from_slice(body);
    let mut file = b"RIFF".to_vec();
    file.extend_from_slice(&len(&chunks));
    file.extend_from_slice(&chunks);
    file
}

fn len(bytes: &[u8]) -> [u8; 4] {
    u32::try_from(bytes.len()).unwrap_or(u32::MAX).to_le_bytes()
}
