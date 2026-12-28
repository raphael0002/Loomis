//! PDF: its pages as pictures, and the words on them, in the helper process.
use std::{
    fs,
    time::{Duration, Instant},
};

use domain::square_of;
use hayro::{
    PixmapSettings, RenderCache, RenderSettings,
    hayro_interpret::{
        BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps,
        InterpreterCache, InterpreterSettings, SoftMask,
        font::{Glyph, GlyphRun},
        hayro_cmap::BfString,
        interpret_page,
        util::TransformExt,
    },
    hayro_syntax::{Pdf, page::Page},
    kurbo::{BezPath, Point, Rect},
    vello_cpu::color::palette::css::WHITE,
};
use image::{DynamicImage, RgbaImage};

use super::{
    helper::{Answer, Job, Passage, copy_name},
    pictures::{Picture, is_drawing, webp},
    reader::{
        Trouble::{self, Unreadable},
        keep, load,
    },
    words::Kept,
};

/// Longest side a page is drawn at, however narrow it is.
const SIDE_MAX: f32 = 8_000.0;
/// Reading stops here and keeps what it has, well before the server ends the helper.
const READING: Duration = Duration::from_secs(40);

pub(super) fn read(job: &Job) -> Result<Answer, Trouble> {
    let pdf = Pdf::new(load(job)?).map_err(|_| Unreadable)?;
    let pages = pdf.pages();
    let first = pages.first().ok_or(Unreadable)?;
    for &copy in &job.copies {
        let number = usize::try_from(copy.page.unwrap_or(1)).map_err(|_| Unreadable)?;
        let page = number
            .checked_sub(1)
            .and_then(|at| pages.get(at))
            .ok_or(Unreadable)?;
        let picture = Picture::page(draw(page, copy.size.pixels(), copy.square)?);
        let drawing = is_drawing(&picture.image);
        let bytes = webp(&picture, copy, job.quality, drawing)?;
        fs::write(job.out.join(copy_name(copy, job.quality)), bytes)?;
    }
    let (width, height) = size(first)?;
    Ok(Answer {
        width: Some(whole(width)),
        height: Some(whole(height)),
        pages: u32::try_from(pages.len()).ok(),
        located: false,
        words: job.words.then(|| keep(job, Ok(words(&pdf)))).transpose()?,
    })
}

fn size(page: &Page<'_>) -> Result<(f32, f32), Trouble> {
    let (width, height) = page.render_dimensions();
    let real = |side: f32| side.is_finite() && side >= 1.0;
    if real(width) && real(height) {
        Ok((width, height))
    } else {
        Err(Unreadable)
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a page's side is at least 1, and `as` stops at the largest number"
)]
fn whole(side: f32) -> u32 {
    side.round() as u32
}

/// Draws a page so that the side that counts has `pixels`.
fn draw(page: &Page<'_>, pixels: u32, square: bool) -> Result<DynamicImage, Trouble> {
    let (width, height) = size(page)?;
    let measured = if square {
        width.min(height)
    } else {
        width.max(height)
    };
    let pixels = f32::from(u16::try_from(pixels).map_err(|_| Unreadable)?);
    // A little more than asked for, so that rounding never leaves a page a pixel short.
    let scale = ((pixels + 0.5) / measured).min(SIDE_MAX / width.max(height));
    // The library makes no page from less than one pixel.
    if width * scale < 1.0 || height * scale < 1.0 {
        return Err(Unreadable);
    }
    let drawn = hayro::render(
        page,
        &RenderCache::new(),
        &InterpreterSettings::default(),
        &RenderSettings::default(),
        &PixmapSettings {
            x_scale: scale,
            y_scale: scale,
            bg_color: WHITE,
        },
    );
    let (width, height) = (u32::from(drawn.width()), u32::from(drawn.height()));
    // On white nothing is see-through, so these are ordinary colours.
    let image = RgbaImage::from_raw(width, height, drawn.data_as_u8_slice().to_vec())
        .map(DynamicImage::ImageRgba8)
        .ok_or(Unreadable)?;
    if !square {
        return Ok(image);
    }
    let (left, top, side) = square_of(width, height, true);
    Ok(image.crop_imm(left, top, side, side))
}

/// The words on every page, and whether some were left out.
fn words(pdf: &Pdf) -> (Vec<Passage>, bool) {
    let until = Instant::now() + READING;
    let cache = InterpreterCache::new();
    let mut kept = Kept::default();
    for page in pdf.pages().iter() {
        if Instant::now() > until {
            kept.cut = true;
        }
        if kept.cut {
            break;
        }
        let (width, height) = page.render_dimensions();
        let mut context = Context::new(
            page.initial_transform(true).to_kurbo(),
            Rect::new(0.0, 0.0, f64::from(width), f64::from(height)),
            &cache,
            page.xref(),
            InterpreterSettings::default(),
        );
        let mut listener = Listener::default();
        interpret_page(page, &mut context, &mut listener);
        kept.page(&listener.text);
    }
    (kept.passages, kept.cut)
}

/// Hears which letters a page draws and where, and puts them together to words and lines.
#[derive(Default)]
struct Listener {
    text: String,
    /// Where the next letter stands if it belongs to the same word, and the direction of the line
    /// as long as its letters are high.
    next: Option<(Point, Point)>,
}

impl Listener {
    fn letter(&mut self, text: &str, at: Point, end: Point, up: Point) {
        if let Some((expected, line)) = self.next {
            let high = line.to_vec2().hypot().max(f64::EPSILON);
            let gap = at - expected;
            let along = gap.dot(line.to_vec2()) / high;
            let across = gap.cross(line.to_vec2()).abs() / high;
            if across > high * 0.5 || along < -high {
                self.text.push('\n');
            } else if along > high * 0.15 && !self.text.ends_with(' ') && !text.starts_with(' ') {
                self.text.push(' ');
            }
        }
        self.text.push_str(text);
        self.next = Some((end, up));
    }
}

impl<'a> Device<'a> for Listener {
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, _: DrawProps<'a>, _: &DrawMode) {
        for glyph in run.glyphs() {
            let wide = match &**glyph {
                Glyph::Outline(outline) => outline.advance_width().unwrap_or(500.0),
                Glyph::Type3(drawn) => drawn.advance_width().unwrap_or(500.0),
            };
            let place = glyph.transform();
            let at = place * Point::ZERO;
            let end = place * Point::new(f64::from(wide), 0.0);
            // A letter is 1,000 units high.
            let line = (place * Point::new(1_000.0, 0.0) - at).to_point();
            match glyph.as_unicode() {
                Some(BfString::Char(letter)) => {
                    self.letter(letter.encode_utf8(&mut [0; 4]), at, end, line);
                }
                Some(BfString::String(letters)) => self.letter(&letters, at, end, line),
                None => {}
            }
        }
    }

    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<SoftMask<'a>>,
        _: BlendMode,
        _: bool,
        _: bool,
    ) {
    }
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}
