//! The pictures of people and workspaces that are on this device, and the abstract shapes that
//! workspaces without one wear.
use std::{cell::RefCell, collections::HashMap, fmt::Write as _, sync::Arc};

use domain::{PictureId, WORKSPACE_LOOKS, workspace_look};
use gpui_kit::{
    Div, ImageSource, ObjectFit, RenderImage, div, img, linear_color_stop, linear_gradient,
    prelude::*, rgb, svg, white,
};
use image::{Frame, ImageFormat, RgbaImage, imageops::FilterType};

use crate::scale::px;

/// Drawn smaller than this, a picture is taken from its small copy: shrunk by a lot at once it
/// would look rough.
const SMALL_UNDER: f32 = 40.;
const SMALL_SIDE: u32 = 80;

pub(crate) struct Sizes {
    whole: Arc<RenderImage>,
    small: Arc<RenderImage>,
}

thread_local! {
    /// `None` for one that was asked for.
    static HERE: RefCell<HashMap<PictureId, Option<Sizes>>> = RefCell::default();
}

/// Whether `id` still has to be fetched; it is only said once.
pub(crate) fn wanted(id: PictureId) -> bool {
    HERE.with_borrow_mut(|here| {
        let new = !here.contains_key(&id);
        here.entry(id).or_default();
        new
    })
}

/// Those that did not come are wanted again.
pub(crate) fn want_again() {
    HERE.with_borrow_mut(|here| here.retain(|_, sizes| sizes.is_some()));
}

/// Unpacks a picture for [`put`]; `None` for something else.
pub(crate) fn unpack(bytes: &[u8]) -> Option<Sizes> {
    let picture = image::load_from_memory_with_format(bytes, ImageFormat::WebP).ok()?;
    let small = picture.resize(SMALL_SIDE, SMALL_SIDE, FilterType::Lanczos3);
    Some(Sizes {
        whole: drawn(picture.into_rgba8()),
        small: drawn(small.into_rgba8()),
    })
}

pub(crate) fn put(id: PictureId, sizes: Sizes) {
    HERE.with_borrow_mut(|here| here.insert(id, Some(sizes)));
}

/// A picture as the window draws it: blue first.
pub(crate) fn drawn(mut picture: RgbaImage) -> Arc<RenderImage> {
    for pixel in picture.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![Frame::new(picture)]))
}

/// The picture numbered `id` to draw `size` px wide, once it is here.
pub(crate) fn image(id: PictureId, size: f32) -> Option<Arc<RenderImage>> {
    HERE.with_borrow(|here| {
        let sizes = here.get(&id)?.as_ref()?;
        Some(Arc::clone(if size < SMALL_UNDER {
            &sizes.small
        } else {
            &sizes.whole
        }))
    })
}

/// The picture numbered `id`, `size` px wide with corners of `round` px, once it is here.
pub(crate) fn picture(id: Option<PictureId>, size: f32, round: f32) -> Option<Div> {
    let image = image(id?, size)?;
    let image = img(ImageSource::Render(image))
        .size_full()
        .rounded(px(round))
        .object_fit(ObjectFit::Cover);
    Some(div().absolute().inset_0().child(image))
}

/// The look numbered `look`, `size` px wide with corners of `round` px. One that only a newer
/// version knows is shown as another.
pub(crate) fn look(look: u8, size: f32, round: f32) -> Div {
    let look = look % WORKSPACE_LOOKS;
    let ground = workspace_look(look).map_or((0, 0), |look| look.ground);
    let ground = linear_gradient(
        135.,
        linear_color_stop(rgb(ground.0), 0.),
        linear_color_stop(rgb(ground.1), 1.),
    );
    let layer = |form: &str, strength: f32| {
        svg()
            .absolute()
            .inset_0()
            .size_full()
            .path(format!("{LOOKS}{look}{form}"))
            .text_color(white().opacity(strength))
    };
    div()
        .relative()
        .flex_none()
        .size(px(size))
        .rounded(px(round))
        .bg(ground)
        .child(layer(BACK, 0.5))
        .child(layer(FRONT, 1.))
}

const LOOKS: &str = "looks/";
const BACK: &str = "-back.svg";
const FRONT: &str = "-front.svg";

/// One form of a look as a file, by the path [`look`] gives it.
pub(crate) fn look_svg(path: &str) -> Option<Vec<u8>> {
    let name = path.strip_prefix(LOOKS)?;
    let (number, back) = match name.strip_suffix(BACK) {
        Some(number) => (number, true),
        None => (name.strip_suffix(FRONT)?, false),
    };
    let look = workspace_look(number.parse().ok()?)?;
    let form = if back { look.back } else { look.front };
    let mut file = String::from(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">"#);
    write!(file, r#"<path d="{form}"/></svg>"#).ok()?;
    Some(file.into_bytes())
}

#[cfg(test)]
mod tests;
