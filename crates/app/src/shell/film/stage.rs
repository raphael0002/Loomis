//! Drawing on the tilted wall: the camera's view of it, shapes and words laid on it.
use gpui_kit::{
    App, Bounds, Hsla, PathBuilder, Pixels, Point, Rgba, SharedString, TransformationMatrix,
    Window, point, px, size,
};

use super::{
    letters::{self, Face, Label, label},
    score::{Area, Shot, area},
};

/// `perspective(2400px) rotateX(30deg) rotateZ(-24deg)` (`SignIn.dc.html:29`).
const DEPTH: f32 = 2400.;
/// The design's panel, and how much of the tilt a close shot has lost.
const WIDE: f32 = 660.;
const CLOSE: f32 = 0.7;
const PITCH: f32 = 30.;
const TURN: f32 = -24.;

/// The wall as the camera sees it.
#[derive(Clone, Copy)]
pub(super) struct Lens {
    shot: Shot,
    /// The middle of the picture in the window, in window pixels.
    middle: (f32, f32),
    zoom: f32,
    depth: f32,
    turn: (f32, f32),
    pitch: (f32, f32),
}

impl Lens {
    /// `scale` is the interface's: the panel grows with it, and the film with the panel. A close
    /// shot shows the same part of the wall in a panel of any width; the whole wall is cut by it,
    /// as in the design.
    pub(super) fn new(shot: Shot, panel: Bounds<Pixels>, scale: f32) -> Self {
        let room = f32::from(panel.size.width) / (WIDE * scale);
        let close = (1. - shot.tilt).clamp(0., 1.) / CLOSE;
        Self {
            shot,
            middle: (
                f32::from(panel.center().x),
                f32::from(panel.top()) + f32::from(panel.size.height) * shot.middle,
            ),
            zoom: shot.zoom * scale * room.powf(close.min(1.)),
            depth: DEPTH * scale,
            turn: (TURN * shot.tilt).to_radians().sin_cos(),
            pitch: (PITCH * shot.tilt).to_radians().sin_cos(),
        }
    }

    /// Where a place on the wall is in the window.
    pub(super) fn place(&self, (x, y): (f32, f32)) -> (f32, f32) {
        let (x, y) = ((x - self.shot.x) * self.zoom, (y - self.shot.y) * self.zoom);
        let (across, down) = (
            x * self.turn.1 - y * self.turn.0,
            x * self.turn.0 + y * self.turn.1,
        );
        let near = self.depth / (self.depth - down * self.pitch.0);
        (
            self.middle.0 + across * near,
            self.middle.1 + down * self.pitch.1 * near,
        )
    }
}

/// Words on the wall: where their line starts, how large, in which face.
#[derive(Clone, Copy)]
pub(super) struct Words {
    pub(super) at: (f32, f32),
    pub(super) size: f32,
    pub(super) face: Face,
}

/// Something held off the wall: turned and grown around a point.
#[derive(Clone, Copy)]
struct Held {
    around: (f32, f32),
    turn: (f32, f32),
    grow: f32,
}

/// How a corner of a rounded box bends, as a share of its radius.
const BEND: f32 = 0.5523;
/// Sizes a word's drawing is made in, in screen pixels to its height; it is drawn at twice that.
const MADE: [f32; 5] = [8., 16., 24., 40., 64.];

pub(super) struct Stage<'a> {
    pub(super) window: &'a mut Window,
    pub(super) cx: &'a App,
    lens: Lens,
    panel: Bounds<Pixels>,
    held: Option<Held>,
    fade: f32,
    /// Shapes of one layer and colour are one path: a window is a dozen paths, not a hundred.
    shapes: Vec<(u8, Rgba, PathBuilder)>,
}

impl<'a> Stage<'a> {
    pub(super) fn new(
        lens: Lens,
        panel: Bounds<Pixels>,
        window: &'a mut Window,
        cx: &'a App,
    ) -> Self {
        Self {
            window,
            cx,
            lens,
            panel,
            held: None,
            fade: 1.,
            shapes: Vec::new(),
        }
    }

    /// Whether any of `part` can be in the picture.
    pub(super) fn sees(&self, part: Area) -> bool {
        let corners = [
            (part.x, part.y),
            (part.x + part.w, part.y),
            (part.x, part.y + part.h),
            (part.x + part.w, part.y + part.h),
        ]
        .map(|corner| self.place(corner));
        let span = |of: fn(&(f32, f32)) -> f32| {
            corners
                .iter()
                .map(of)
                .fold((f32::MAX, f32::MIN), |(low, high), value| {
                    (low.min(value), high.max(value))
                })
        };
        let ((left, right), (top, bottom)) = (span(|c| c.0), span(|c| c.1));
        right > f32::from(self.panel.left())
            && left < f32::from(self.panel.right())
            && bottom > f32::from(self.panel.top())
            && top < f32::from(self.panel.bottom())
    }

    /// Draws with everything turned by `degrees` and grown around a point.
    pub(super) fn held(
        &mut self,
        around: (f32, f32),
        degrees: f32,
        grow: f32,
        draw: impl FnOnce(&mut Self),
    ) {
        self.flush();
        let before = self.held.replace(Held {
            around,
            turn: degrees.to_radians().sin_cos(),
            grow,
        });
        draw(self);
        self.flush();
        self.held = before;
    }

    /// Draws with `share` of everything's strength.
    pub(super) fn faded(&mut self, share: f32, draw: impl FnOnce(&mut Self)) {
        if share <= 0.004 {
            return;
        }
        self.flush();
        let before = self.fade;
        self.fade *= share;
        draw(self);
        self.flush();
        self.fade = before;
    }

    fn place(&self, (x, y): (f32, f32)) -> (f32, f32) {
        let on_wall = self.held.map_or((x, y), |held| {
            let (dx, dy) = (
                (x - held.around.0) * held.grow,
                (y - held.around.1) * held.grow,
            );
            (
                held.around.0 + dx * held.turn.1 - dy * held.turn.0,
                held.around.1 + dx * held.turn.0 + dy * held.turn.1,
            )
        });
        self.lens.place(on_wall)
    }

    fn at(&self, x: f32, y: f32) -> Point<Pixels> {
        let (x, y) = self.place((x, y));
        point(px(x), px(y))
    }

    fn path(&mut self, layer: u8, colour: Rgba) -> &mut PathBuilder {
        let known = self
            .shapes
            .iter()
            .position(|(l, c, _)| *l == layer && *c == colour);
        let index = known.unwrap_or_else(|| {
            self.shapes.push((layer, colour, PathBuilder::fill()));
            self.shapes.len() - 1
        });
        &mut self.shapes[index].2
    }

    pub(super) fn round(&mut self, layer: u8, part: Area, radius: f32, colour: Rgba) {
        if !self.sees(part) {
            return;
        }
        let r = radius.min(part.w / 2.).min(part.h / 2.).max(0.);
        let (left, top, right, bottom) = (part.x, part.y, part.x + part.w, part.y + part.h);
        let bend = r * (1. - BEND);
        // Each side's end, then the corner after it: two handles and where it lands.
        let sides = [
            [
                (right - r, top),
                (right - bend, top),
                (right, top + bend),
                (right, top + r),
            ],
            [
                (right, bottom - r),
                (right, bottom - bend),
                (right - bend, bottom),
                (right - r, bottom),
            ],
            [
                (left + r, bottom),
                (left + bend, bottom),
                (left, bottom - bend),
                (left, bottom - r),
            ],
            [
                (left, top + r),
                (left, top + bend),
                (left + bend, top),
                (left + r, top),
            ],
        ]
        .map(|side| side.map(|(x, y)| self.at(x, y)));
        let start = self.at(left + r, top);
        let path = self.path(layer, colour);
        path.move_to(start);
        for [end, first, second, landing] in sides {
            path.line_to(end);
            if r > 0. {
                path.cubic_bezier_to(landing, first, second);
            }
        }
        path.close();
    }

    /// A box's edge, `wide` thick, inside it.
    pub(super) fn edge(&mut self, layer: u8, part: Area, radius: f32, wide: f32, colour: Rgba) {
        // The same path twice leaves only what lies between.
        self.round(layer, part, radius, colour);
        self.round(layer, part.grown(-wide), radius - wide, colour);
    }

    pub(super) fn disc(&mut self, layer: u8, (x, y): (f32, f32), radius: f32, colour: Rgba) {
        let part = area(x - radius, y - radius, 2. * radius, 2. * radius);
        self.round(layer, part, radius, colour);
    }

    pub(super) fn shape(&mut self, layer: u8, points: &[(f32, f32)], colour: Rgba) {
        let points: Vec<_> = points.iter().map(|&(x, y)| self.at(x, y)).collect();
        self.path(layer, colour).add_polygon(&points, true);
    }

    /// A line through `points`, `wide` wall units thick, over what is drawn so far.
    pub(super) fn line(&mut self, points: &[(f32, f32)], wide: f32, dash: Option<f32>, to: Rgba) {
        self.flush();
        let mut path = PathBuilder::stroke(px(wide * self.lens.zoom));
        if let Some(dash) = dash {
            path = path.dash_array(&[px(dash * self.lens.zoom)]);
        }
        for (index, &(x, y)) in points.iter().enumerate() {
            let at = self.at(x, y);
            if index == 0 {
                path.move_to(at);
            } else {
                path.line_to(at);
            }
        }
        // A line of one point has no shape to draw.
        if let Ok(path) = path.build() {
            let colour = to.opacity(self.fade);
            self.window.paint_path(path, colour);
        }
    }

    /// Paints the shapes gathered so far, layer by layer.
    pub(super) fn flush(&mut self) {
        let mut shapes = std::mem::take(&mut self.shapes);
        shapes.sort_by_key(|(layer, ..)| *layer);
        for (_, colour, path) in shapes {
            if let Ok(path) = path.build() {
                self.window.paint_path(path, colour.opacity(self.fade));
            }
        }
    }

    /// Words over what is drawn so far; returns how far they reach.
    pub(super) fn words(&mut self, words: Words, text: &'static str, colour: Rgba) -> f32 {
        self.flush();
        let label = label(words.face, text);
        let (x, y) = words.at;
        let part = area(
            x - Label::LEFT * words.size,
            y - (letters::RISE - 1005.) / 1000. * words.size,
            label.wide * words.size,
            letters::TALL / 1000. * words.size,
        );
        let reach = label.advance * words.size;
        if !self.sees(part) {
            return reach;
        }
        let made = {
            let height = words.size * self.lens.zoom * self.window.scale_factor();
            let sharp = |size: &&f32| **size * 2. >= height * 1.2;
            MADE.iter().find(sharp).copied().unwrap_or(MADE[4])
        };
        self.drawing(&label.name, &label.drawing, part, label.wide * made, colour);
        reach
    }

    /// An SVG laid over `part` of the wall, made `wide` screen pixels wide.
    pub(super) fn drawing(
        &mut self,
        name: &SharedString,
        drawing: &str,
        part: Area,
        wide: f32,
        colour: Rgba,
    ) {
        let middle = part.center();
        let here = self.place(middle);
        let (right, down) = (
            self.place((middle.0 + 1., middle.1)),
            self.place((middle.0, middle.1 + 1.)),
        );
        let tall = wide * part.h / part.w;
        let (by_x, by_y) = (part.w / wide, part.h / tall);
        let turned = [
            [(right.0 - here.0) * by_x, (down.0 - here.0) * by_y],
            [(right.1 - here.1) * by_x, (down.1 - here.1) * by_y],
        ];
        self.paint(name, drawing, here, (wide, tall), turned, colour);
    }

    /// A drawing `wide` by `tall` screen pixels, laid by `turned` around a place in the window.
    fn paint(
        &mut self,
        name: &SharedString,
        drawing: &str,
        here: (f32, f32),
        (wide, tall): (f32, f32),
        turned: [[f32; 2]; 2],
        colour: Rgba,
    ) {
        let factor = self.window.scale_factor();
        let (x, y) = (here.0 * factor, here.1 * factor);
        let (left, top) = ((x - wide / 2.).round(), (y - tall / 2.).round());
        let (middle_x, middle_y) = (left + wide / 2., top + tall / 2.);
        let turned = turned.map(|row| row.map(|value| value * factor));
        let [[xx, xy], [yx, yy]] = turned;
        let laid = TransformationMatrix {
            rotation_scale: turned,
            translation: [
                x - xx * middle_x - xy * middle_y,
                y - yx * middle_x - yy * middle_y,
            ],
        };
        let bounds = Bounds::new(
            point(px(left / factor), px(top / factor)),
            size(px(wide / factor), px(tall / factor)),
        );
        let colour = Hsla::from(colour.opacity(self.fade));
        // A label that cannot be made is left out; the film says nothing the page needs.
        let _ = self.window.paint_svg(
            bounds,
            name.clone(),
            Some(drawing.as_bytes()),
            laid,
            colour,
            self.cx,
        );
    }

    /// A drawing stretched over the whole panel, upright.
    pub(super) fn cover(&mut self, name: &SharedString, drawing: &str, wide: f32, colour: Rgba) {
        self.flush();
        let (middle, whole) = (self.panel.center(), self.panel.size);
        let turned = [
            [f32::from(whole.width) / wide, 0.],
            [0., f32::from(whole.height) / wide],
        ];
        let here = (f32::from(middle.x), f32::from(middle.y));
        self.paint(name, drawing, here, (wide, wide), turned, colour);
    }
}
