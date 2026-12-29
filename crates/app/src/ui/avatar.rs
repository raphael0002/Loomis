//! The one avatar: a person's initials in their colours, and the sign of their status on it. Each
//! status has its own shape, so that none needs its colour to be told from the others.
use domain::{PictureId, Presence};
use gpui_kit::{Div, FontWeight, Rgba, Svg, div, prelude::*};

use super::{icon, pictures, tokens};
use crate::{
    icons::Icon,
    scale::px,
    theme::{self, Mode, Palette},
};

/// Under this width a sign would cover the initials.
const SIGNED_FROM: f32 = 20.;

/// What an avatar shows of someone besides their name. Sorts by when they joined.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Face {
    /// Which of the avatar colours: by the order people joined (UX-06 D10).
    pub(crate) slot: usize,
    pub(crate) presence: Presence,
    pub(crate) picture: Option<PictureId>,
}

/// `name`'s avatar with the sign of their status, on a card. Someone without a `face` is no
/// longer here: plain colours and no sign.
pub(crate) fn avatar(name: &str, face: Option<Face>, size: f32, p: &Palette) -> Div {
    avatar_on(name, face, size, tokens::page(p.mode).card, p)
}

/// [`avatar`] on something that is not a card: the sign is cut out of `behind`.
pub(crate) fn avatar_on(
    name: &str,
    face: Option<Face>,
    size: f32,
    behind: Rgba,
    p: &Palette,
) -> Div {
    let sign = face.filter(|_| size >= SIGNED_FROM).map(|face| {
        let glyph = sign_size(size);
        let ring = if glyph < 10. { 1.5 } else { 2. };
        div()
            .absolute()
            .right(px(-ring - 1.))
            .bottom(px(-ring - 1.))
            .p(px(ring))
            .rounded_full()
            .bg(behind)
            .child(sign(face.presence, glyph, p.mode))
    });
    avatar_plain(name, face, size, p).children(sign)
}

/// An avatar without a sign: where others overlap it, or something else has the sign's corner.
pub(crate) fn avatar_plain(name: &str, face: Option<Face>, size: f32, p: &Palette) -> Div {
    let (fill, ink) = face.map_or((p.avatar, p.avatar_text), |face| {
        tokens::avatar(face.slot, p.mode)
    });
    let picture = pictures::picture(face.and_then(|face| face.picture), size, size / 2.);
    let initials = picture.is_none().then(|| theme::initials(name));
    div()
        .relative()
        .size(px(size))
        .flex_none()
        .rounded_full()
        .bg(fill)
        .text_color(ink)
        .text_size(px(size.mul_add(0.3, 2.)))
        .font_weight(FontWeight::SEMIBOLD)
        .flex()
        .items_center()
        .justify_center()
        .children(initials)
        .children(picture)
}

/// How large the sign is on an avatar `size` px wide.
fn sign_size(size: f32) -> f32 {
    (size * 0.32).clamp(8., 14.).round()
}

/// The sign of a status alone, as before its name.
pub(crate) fn sign(presence: Presence, size: f32, mode: Mode) -> Svg {
    icon(shape(presence), size, tokens::presence(presence, mode))
}

const fn shape(presence: Presence) -> Icon {
    match presence {
        Presence::Online => Icon::Dot,
        Presence::Away => Icon::PresenceAway,
        Presence::InCall => Icon::PresenceInCall,
        Presence::DoNotDisturb => Icon::PresenceBusy,
        Presence::Offline => Icon::PresenceOffline,
    }
}

#[cfg(test)]
mod tests;
