//! Keeps the pixels GPUI makes: glyphs, icons and pictures. There is no
//! texture on this side; the wire's encoder decides what the client holds.
//!
//! GPUI itself never lets go of a glyph. When too much is kept, what has not
//! been on screen for longest goes, but never what the last scene used: GPUI
//! may repeat a part of that scene without asking for its tiles again.

use std::{
    borrow::Cow,
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use gpui::{
    AtlasKey, AtlasTextureId, AtlasTextureKind, AtlasTile, Bounds, DevicePixels, PlatformAtlas,
    Point, Size, TileId,
};
use yebisu_scene_wire::{Tile, TileFormat};

/// How much a window keeps: a client holds at most 32,768 tiles and 192 MiB.
const MAX_TILES: usize = 32_768;
const MAX_BYTES: usize = 192 << 20;

/// Pixels under a number that is never used for others.
#[derive(Clone)]
pub(crate) struct Pixels {
    pub id: u32,
    pub tile: Arc<Tile>,
    /// How many of the original's pixels are one of these, on each side.
    pub divided_by: u32,
}

/// What the atlas knows about a tile.
pub(crate) enum Found {
    Pixels(Pixels),
    /// It never had pixels that can be shown.
    NoPicture,
    /// It is gone; GPUI has to paint it again.
    Unknown,
}

struct Entry {
    atlas_tile: AtlasTile,
    /// As made, then smaller copies for where it is shown small. Empty when
    /// the pixels were no picture.
    sizes: Vec<Pixels>,
    /// The scene that used it last.
    used: u64,
}

impl Entry {
    fn bytes(&self) -> usize {
        let bytes = self.sizes.iter().map(|size| size.tile.bytes().len());
        bytes.sum()
    }
}

#[derive(Default)]
struct Kept {
    entries: HashMap<AtlasKey, Entry>,
    keys: HashMap<u32, AtlasKey>,
    last_id: u32,
    bytes: usize,
    /// Counts scenes.
    now: u64,
}

impl Kept {
    fn next_id(&mut self) -> u32 {
        self.last_id += 1;
        self.last_id
    }

    fn remove(&mut self, key: &AtlasKey) {
        if let Some(entry) = self.entries.remove(key) {
            self.keys.remove(&entry.atlas_tile.tile_id.0);
            self.bytes -= entry.bytes();
        }
    }
}

#[derive(Default)]
pub(crate) struct RemoteAtlas(Mutex<Kept>);

impl RemoteAtlas {
    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Begins a scene, whose tiles then stay.
    pub fn begin_scene(&self) {
        self.kept().now += 1;
    }

    /// The pixels of a tile, or a copy that is up to `least` times smaller.
    pub fn pixels(&self, tile: TileId, least: u32) -> Found {
        let mut kept = self.kept();
        let kept = &mut *kept;
        let key = kept.keys.get(&tile.0);
        let Some(entry) = key.and_then(|key| kept.entries.get_mut(key)) else {
            return Found::Unknown;
        };
        entry.used = kept.now;
        let Some(whole) = entry.sizes.first() else {
            return Found::NoPicture;
        };
        let least = least / whole.divided_by;
        let wanted = least * whole.divided_by;
        let known = entry.sizes.iter().find(|size| size.divided_by == wanted);
        if let Some(known) = known.or((least <= 1).then_some(whole)) {
            return Found::Pixels(known.clone());
        }
        let full = &whole.tile;
        let (width, height) = (full.width().into(), full.height().into());
        let small = Tile::divided(full.format(), width, height, full.bytes(), least);
        let Ok((small, by)) = small else {
            return Found::Pixels(whole.clone());
        };
        kept.last_id += 1;
        let small = Pixels {
            id: kept.last_id,
            divided_by: by * whole.divided_by,
            tile: Arc::new(small),
        };
        kept.bytes += small.tile.bytes().len();
        entry.sizes.push(small.clone());
        Found::Pixels(small)
    }

    /// Ends a scene and lets go of what is too much.
    pub fn end_scene(&self) {
        let mut kept = self.kept();
        if kept.entries.len() <= MAX_TILES && kept.bytes <= MAX_BYTES {
            return;
        }
        let now = kept.now;
        let mut unused: Vec<_> = kept
            .entries
            .iter()
            .filter(|(_, entry)| entry.used < now)
            .map(|(key, entry)| (entry.used, entry.atlas_tile.tile_id.0, key.clone()))
            .collect();
        unused.sort_unstable_by_key(|(used, id, _)| (*used, *id));
        for (_, _, key) in unused {
            // A quarter more, so this is not needed for every scene.
            if kept.entries.len() <= MAX_TILES / 4 * 3 && kept.bytes <= MAX_BYTES / 4 * 3 {
                break;
            }
            kept.remove(&key);
        }
    }

    #[cfg(test)]
    pub fn len_and_bytes(&self) -> (usize, usize) {
        let kept = self.kept();
        (kept.entries.len(), kept.bytes)
    }
}

impl PlatformAtlas for RemoteAtlas {
    fn get_or_insert_with<'a>(
        &self,
        key: AtlasKey,
        build: &mut dyn FnMut() -> anyhow::Result<Option<(Size<DevicePixels>, Cow<'a, [u8]>)>>,
    ) -> anyhow::Result<Option<AtlasTile>> {
        let mut kept = self.kept();
        if let Some(entry) = kept.entries.get(&key) {
            return Ok(Some(entry.atlas_tile));
        }
        let Some((size, bytes)) = build()? else {
            return Ok(None);
        };
        let kind = key.texture_kind();
        let id = kept.next_id();
        let atlas_tile = AtlasTile {
            texture_id: AtlasTextureId { index: 0, kind },
            tile_id: TileId(id),
            padding: 0,
            bounds: Bounds {
                origin: Point::default(),
                size,
            },
        };
        let format = match kind {
            AtlasTextureKind::Monochrome => TileFormat::Coverage,
            AtlasTextureKind::Polychrome | AtlasTextureKind::Subpixel => TileFormat::Bgra,
        };
        let side = |side: DevicePixels| u32::try_from(side.0).unwrap_or(0);
        let pixels = Tile::shrunk(format, side(size.width), side(size.height), &bytes);
        let sizes = match pixels {
            Ok((tile, divided_by)) => vec![Pixels {
                id,
                tile: Arc::new(tile),
                divided_by,
            }],
            Err(_) => Vec::new(),
        };
        let entry = Entry {
            atlas_tile,
            sizes,
            // Made for the scene that comes next.
            used: kept.now + 1,
        };
        kept.bytes += entry.bytes();
        kept.keys.insert(id, key.clone());
        kept.entries.insert(key, entry);
        Ok(Some(atlas_tile))
    }

    fn remove(&self, key: &AtlasKey) {
        self.kept().remove(key);
    }

    fn remove_svg(&self, path: &str) {
        let mut kept = self.kept();
        let below = |key: &AtlasKey| match key {
            AtlasKey::Svg(params) => std::path::Path::new(params.path.as_ref()).starts_with(path),
            _ => false,
        };
        let keys: Vec<_> = kept
            .entries
            .keys()
            .filter(|key| below(key))
            .cloned()
            .collect();
        for key in keys {
            kept.remove(&key);
        }
    }
}

#[cfg(test)]
#[path = "atlas_tests.rs"]
mod tests;
