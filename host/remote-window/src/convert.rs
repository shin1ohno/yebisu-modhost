//! Turns GPUI's finished scene into the wire's: device pixels, straight
//! alpha, one list in paint order. Joining what GPUI split, leaving out what
//! paints nothing and comparing with the last picture is the encoder's work.

use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    sync::Arc,
};

use gpui::{
    AtlasTile, BorderStyle, Bounds, ContentMask, Corners, Hsla, PaintedPath, PolychromeSprite,
    PrimitiveBatch, Quad, ScaledPixels, Shadow, TransformationMatrix, Underline,
};
use serde::Deserialize;
use yebisu_scene_wire::{
    Area, Background, Fix, Inset, Matrix, Op, Paint, PathShape, Rect, Rgba, Scene, Stop, Tile,
    TileFormat, limits::MAX_OPERATIONS,
};

use crate::{
    atlas::{Found, Pixels, RemoteAtlas},
    coverage, outline,
};

/// Outlines and their segments in one scene. The client holds 1,024 of them
/// over the scenes that are on their way; what is above goes as masks.
const MAX_SHAPES: usize = 300;
const MAX_SHAPE_SEGMENTS: usize = 60_000;
/// Numbers of masks made here; the atlas counts from below.
const FIRST_MASK: u32 = 1 << 31;

/// Remembers the outlines of the last scene, so that equal ones stay one thing.
#[derive(Default)]
pub(crate) struct Converter {
    shapes: HashMap<u64, (u32, Arc<PathShape>)>,
    last_path: u32,
}

/// The window a scene is for, in device pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Canvas {
    pub window: u32,
    pub width: u16,
    pub height: u16,
    pub scale: f32,
}

/// One scene in the making.
struct Conversion<'a> {
    scene: Scene,
    area: Area,
    atlas: &'a RemoteAtlas,
    group: bool,
    missing: bool,
    shapes: HashMap<u64, (u32, Arc<PathShape>)>,
    segments: usize,
    next_mask: u32,
}

impl Converter {
    /// The scene, and whether pixels were missing that GPUI has to make again.
    pub fn convert(
        &mut self,
        canvas: Canvas,
        scene: &gpui::Scene,
        atlas: &RemoteAtlas,
    ) -> (Scene, bool) {
        let mut to = Conversion {
            scene: Scene {
                window: canvas.window,
                width: canvas.width,
                height: canvas.height,
                scale: canvas.scale,
                ..Scene::default()
            },
            area: Area::window(canvas.width, canvas.height),
            atlas,
            group: true,
            missing: false,
            shapes: HashMap::new(),
            segments: 0,
            next_mask: FIRST_MASK,
        };
        atlas.begin_scene();
        for batch in scene.batches() {
            // Kinds are sorted within a batch only.
            to.group = true;
            self.batch(batch, scene, &mut to);
        }
        atlas.end_scene();
        self.shapes = to.shapes;
        to.scene.ops.truncate(MAX_OPERATIONS);
        (to.scene, to.missing)
    }

    fn batch(&mut self, batch: PrimitiveBatch, scene: &gpui::Scene, to: &mut Conversion<'_>) {
        fn part<T>(all: &[T], range: std::ops::Range<usize>) -> &[T] {
            all.get(range).unwrap_or_default()
        }
        match batch {
            PrimitiveBatch::Shadows(range) => {
                for shadow in part(&scene.shadows, range) {
                    to.shadow(shadow);
                }
            }
            PrimitiveBatch::Quads(range) => {
                for quad in part(&scene.quads, range) {
                    to.quad(quad);
                }
            }
            PrimitiveBatch::Paths(range) => {
                for path in part(&scene.paths, range) {
                    self.path(path, to);
                }
            }
            PrimitiveBatch::Underlines(range) => {
                for underline in part(&scene.underlines, range) {
                    to.underline(underline);
                }
            }
            PrimitiveBatch::MonochromeSprites { range, .. } => {
                let mut order = None;
                for sprite in part(&scene.monochrome_sprites, range) {
                    to.next_order(&mut order, sprite.order);
                    to.mask(
                        sprite.tile,
                        sprite.bounds,
                        &sprite.content_mask,
                        sprite.color,
                        sprite.transformation,
                    );
                }
            }
            PrimitiveBatch::PolychromeSprites { range, .. } => {
                let mut order = None;
                for sprite in part(&scene.polychrome_sprites, range) {
                    to.next_order(&mut order, sprite.order);
                    to.image(sprite);
                }
            }
            // Never made: the window says it cannot show them.
            PrimitiveBatch::SubpixelSprites { .. } => {}
            PrimitiveBatch::Surfaces(range) => {
                for surface in part(&scene.surfaces, range) {
                    let paint = Paint::Hole {
                        rect: rect(surface.bounds),
                        color: Rgba::new(0, 0, 0, 255),
                        id: 0,
                    };
                    to.push(&surface.content_mask, paint);
                }
            }
            PrimitiveBatch::NativeViews(range) => {
                for view in part(&scene.native_views, range) {
                    let paint = Paint::Hole {
                        rect: rect(view.bounds),
                        color: color(view.background),
                        id: 0,
                    };
                    to.push(&view.content_mask, paint);
                }
            }
        }
    }

    fn path(&mut self, path: &PaintedPath, to: &mut Conversion<'_>) {
        let (mut paints, mut curves, mut tiles) = (Vec::new(), Vec::new(), Vec::new());
        path.append_to(&mut paints, &mut curves, &mut tiles);
        let Some(paint) = paints.first() else {
            return;
        };
        let clip = to.clip(&paint.content_mask);
        if tiles.is_empty() || clip.is_empty() {
            return;
        }
        let [left, top, right, bottom] = edges(paint.bounds);
        let origin = [left.floor(), top.floor()];
        let [x, y] = origin.map(|value| value as i32);
        let contours = outline::contours(&curves, &tiles, origin);
        let even_odd = paint.even_odd.as_bool();
        let background = background(&paint.color);
        let bounds = [
            left - origin[0],
            top - origin[1],
            right - left,
            bottom - top,
        ];
        let bounds = bounds.map(|value| (value * 256.0).round() / 256.0);
        let segments: usize = contours.iter().map(|contour| contour.segments.len()).sum();
        let fits = to.shapes.len() < MAX_SHAPES && to.segments + segments <= MAX_SHAPE_SEGMENTS;
        // Above a limit of the wire, or somewhere absurd: as pixels.
        let shape = if fits {
            PathShape::new(even_odd, bounds, contours)
        } else {
            to.path_mask(&contours, even_odd, clip, [x, y], bounds, background);
            return;
        };
        let Ok(shape) = shape else {
            let contours = outline::contours(&curves, &tiles, origin);
            to.path_mask(&contours, even_odd, clip, [x, y], bounds, background);
            return;
        };
        let mut hasher = DefaultHasher::new();
        (even_odd, bounds.map(f32::to_bits)).hash(&mut hasher);
        shape.hash(&mut hasher);
        let hash = hasher.finish();
        let known = to.shapes.get(&hash).or_else(|| self.shapes.get(&hash));
        let known = known.filter(|(_, known)| **known == shape).cloned();
        let (id, shape) = known.unwrap_or_else(|| {
            self.last_path += 1;
            (self.last_path, Arc::new(shape))
        });
        if to.shapes.insert(hash, (id, shape.clone())).is_none() {
            to.segments += segments;
        }
        to.scene.paths.insert(id, shape);
        to.push_clipped(
            clip,
            Paint::Path {
                path: id,
                x,
                y,
                background,
            },
        );
    }
}

impl Conversion<'_> {
    fn clip(&self, mask: &ContentMask<ScaledPixels>) -> Area {
        Area::snapped(edges(mask.bounds), self.area)
    }

    fn push(&mut self, mask: &ContentMask<ScaledPixels>, paint: Paint) {
        self.push_clipped(self.clip(mask), paint);
    }

    fn push_clipped(&mut self, clip: Area, paint: Paint) {
        let group = std::mem::take(&mut self.group);
        self.scene.ops.push(Op { clip, group, paint });
    }

    /// Sprites are sorted by texture within an order.
    fn next_order(&mut self, last: &mut Option<u32>, order: u32) {
        self.group |= last.replace(order).is_some_and(|last| last != order);
    }

    fn quad(&mut self, quad: &Quad) {
        let widths = &quad.border_widths;
        let paint = Paint::Quad {
            rect: rect(quad.bounds),
            background: background(&quad.background),
            border: color(quad.border_color),
            radii: corners(&quad.corner_radii),
            widths: [widths.top, widths.right, widths.bottom, widths.left].map(fix),
            dashed: quad.border_style == BorderStyle::Dashed,
        };
        self.push(&quad.content_mask, paint);
    }

    fn shadow(&mut self, shadow: &Shadow) {
        let inset = shadow.inset.as_bool().then(|| Inset {
            rect: rect(shadow.bounds),
            radii: corners(&shadow.corner_radii),
        });
        let paint = Paint::Shadow {
            shape: rect(shadow.shape_bounds),
            radii: corners(&shadow.shape_corner_radii),
            sigma: fix(shadow.blur_radius),
            color: color(shadow.color),
            inset,
        };
        self.push(&shadow.content_mask, paint);
    }

    fn underline(&mut self, underline: &Underline) {
        let line = rect(underline.bounds);
        let paint = Paint::Line {
            x: line.x,
            y: line.y,
            width: line.w,
            thickness: underline.thickness.as_f32().round().max(1.0) as u16,
            color: color(underline.color),
            wavy: underline.wavy.as_bool(),
        };
        self.push(&underline.content_mask, paint);
    }

    fn pixels(&mut self, tile: AtlasTile, least: u32) -> Option<Pixels> {
        match self.atlas.pixels(tile.tile_id, least) {
            Found::Pixels(pixels) => Some(pixels),
            Found::NoPicture => None,
            Found::Unknown => {
                self.missing = true;
                None
            }
        }
    }

    fn mask(
        &mut self,
        tile: AtlasTile,
        bounds: Bounds<ScaledPixels>,
        mask: &ContentMask<ScaledPixels>,
        tint: Hsla,
        transformation: TransformationMatrix,
    ) {
        let Some(pixels) = self.pixels(tile, 1) else {
            return;
        };
        let rect = rect(bounds);
        let matrix = (transformation != TransformationMatrix::unit()).then(|| {
            let [[xx, xy], [yx, yy]] = transformation.rotation_scale;
            let origin = [rect.x, rect.y];
            Matrix::from_window([xx, xy, yx, yy], transformation.translation, origin)
        });
        self.scene.tiles.insert(pixels.id, pixels.tile);
        let paint = Paint::Mask {
            tile: pixels.id,
            rect,
            color: color(tint),
            matrix,
        };
        self.push(mask, paint);
    }

    fn image(&mut self, sprite: &PolychromeSprite) {
        let rect = rect(sprite.bounds);
        let part = sprite.tile.bounds;
        let side = |value: gpui::DevicePixels| u32::try_from(value.0).unwrap_or(0);
        let (width, height) = (side(part.size.width), side(part.size.height));
        // A photo shown as a thumbnail need not be sent whole.
        let least = (width / rect.w.max(1)).min(height / rect.h.max(1));
        let Some(pixels) = self.pixels(sprite.tile, least) else {
            return;
        };
        let by = pixels.divided_by;
        let whole = Area::window(pixels.tile.width(), pixels.tile.height());
        let source = Area {
            x: small(side(part.origin.x) / by),
            y: small(side(part.origin.y) / by),
            w: small(width.div_ceil(by)),
            h: small(height.div_ceil(by)),
        };
        let source = whole.crop(source.rect());
        self.scene.tiles.insert(pixels.id, pixels.tile);
        let paint = Paint::Image {
            tile: pixels.id,
            rect,
            source: (source != whole).then_some(source),
            radii: corners(&sprite.corner_radii),
            opacity: (sprite.opacity * 255.0).round() as u8,
            gray: sprite.grayscale.as_bool(),
        };
        self.push(&sprite.content_mask, paint);
    }

    /// What a client sees of a path that cannot be sent as an outline.
    fn path_mask(
        &mut self,
        contours: &[yebisu_scene_wire::Contour],
        even_odd: bool,
        clip: Area,
        [x, y]: [i32; 2],
        bounds: [f32; 4],
        background: Background,
    ) {
        let [left, top, width, height] = bounds;
        let extent = Rect::from_edges(
            x.saturating_add(left.floor() as i32),
            y.saturating_add(top.floor() as i32),
            x.saturating_add((left + width).ceil() as i32),
            y.saturating_add((top + height).ceil() as i32),
        );
        let shown = clip.crop(extent);
        let mut part = shown.rect();
        (part.x, part.y) = (part.x.saturating_sub(x), part.y.saturating_sub(y));
        let bytes = coverage::mask(contours, even_odd, part);
        let (width, height) = (shown.w.into(), shown.h.into());
        let Ok((tile, _)) = Tile::shrunk(TileFormat::Coverage, width, height, &bytes) else {
            return;
        };
        let color = match background {
            Background::Solid(color)
            | Background::Slash { color, .. }
            | Background::Checker { color, .. } => color,
            Background::Linear { stops, .. } => stops[0].color,
        };
        let id = self.next_mask;
        self.next_mask += 1;
        self.scene.tiles.insert(id, Arc::new(tile));
        let paint = Paint::Mask {
            tile: id,
            rect: shown.rect(),
            color,
            matrix: None,
        };
        self.push_clipped(clip, paint);
    }
}

fn small(value: u32) -> u16 {
    u16::try_from(value).unwrap_or(u16::MAX)
}

/// Left, top, right, bottom.
fn edges(bounds: Bounds<ScaledPixels>) -> [f32; 4] {
    let [x, y] = [bounds.origin.x, bounds.origin.y].map(ScaledPixels::as_f32);
    let [w, h] = [bounds.size.width, bounds.size.height].map(ScaledPixels::as_f32);
    [x, y, x + w, y + h]
}

/// GPUI snapped these to whole pixels already.
fn rect(bounds: Bounds<ScaledPixels>) -> Rect {
    let [left, top, right, bottom] = edges(bounds).map(|edge| edge.round() as i32);
    Rect::from_edges(left, top, right, bottom)
}

fn fix(value: ScaledPixels) -> Fix {
    Fix::from_px(value.as_f32())
}

fn corners(corners: &Corners<ScaledPixels>) -> [Fix; 4] {
    [
        corners.top_left,
        corners.top_right,
        corners.bottom_right,
        corners.bottom_left,
    ]
    .map(fix)
}

fn color(color: Hsla) -> Rgba {
    let gpui::Rgba { r, g, b, a } = color.into();
    Rgba::from_unit([r, g, b, a])
}

/// GPUI's background as it serializes itself; its fields are private.
#[derive(Deserialize)]
struct RawBackground {
    tag: Tag,
    color_space: Space,
    solid: Hsla,
    gradient_angle_or_pattern_height: f32,
    colors: [gpui::LinearColorStop; 2],
}

#[derive(Deserialize)]
enum Tag {
    Solid,
    LinearGradient,
    PatternSlash,
    Checkerboard,
}

#[derive(Deserialize, PartialEq)]
enum Space {
    Srgb,
    Oklab,
}

fn background(background: &gpui::Background) -> Background {
    if let Some(solid) = background.as_solid() {
        return Background::Solid(color(solid));
    }
    let raw = serde_json::to_value(background).and_then(serde_json::from_value::<RawBackground>);
    let Ok(raw) = raw else {
        return Background::Solid(Rgba::default());
    };
    let value = raw.gradient_angle_or_pattern_height;
    let solid = color(raw.solid);
    match raw.tag {
        Tag::Solid => Background::Solid(solid),
        Tag::LinearGradient => Background::Linear {
            oklab: raw.color_space == Space::Oklab,
            angle: value,
            stops: raw.colors.map(|stop| Stop {
                color: color(stop.color),
                at: stop.percentage,
            }),
        },
        // Two numbers in one float, as `pattern_slash` packs them.
        Tag::PatternSlash => Background::Slash {
            color: solid,
            width: value / 65_535.0 / 255.0,
            interval: value.rem_euclid(65_535.0) / 255.0,
        },
        Tag::Checkerboard => Background::Checker {
            color: solid,
            cell: value,
        },
    }
}

#[cfg(test)]
#[path = "convert_tests.rs"]
mod tests;
