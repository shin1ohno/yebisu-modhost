//! Numbers are never used twice, and what is on screen never leaves.

use gpui::RenderSvgParams;

use super::*;

type Outcome = Result<(), Box<dyn std::error::Error>>;

fn icon(name: &str) -> AtlasKey {
    AtlasKey::Svg(RenderSvgParams {
        path: name.to_owned().into(),
        size: size(8, 8),
    })
}

fn size(width: i32, height: i32) -> Size<DevicePixels> {
    Size {
        width: DevicePixels(width),
        height: DevicePixels(height),
    }
}

fn add(atlas: &RemoteAtlas, name: &str, side: i32) -> anyhow::Result<AtlasTile> {
    let bytes = vec![7; (side * side) as usize];
    let mut build = || Ok(Some((size(side, side), Cow::Borrowed(bytes.as_slice()))));
    let tile = atlas.get_or_insert_with(icon(name), &mut build)?;
    tile.ok_or_else(|| anyhow::anyhow!("no tile"))
}

fn is_known(atlas: &RemoteAtlas, tile: AtlasTile) -> bool {
    matches!(atlas.pixels(tile.tile_id, 1), Found::Pixels(_))
}

#[test]
fn a_tile_is_made_once_and_its_number_never_comes_back() -> Outcome {
    let atlas = RemoteAtlas::default();
    let first = add(&atlas, "icons/a.svg", 8)?;
    assert_eq!(add(&atlas, "icons/a.svg", 8)?, first);
    atlas.remove(&icon("icons/a.svg"));
    assert!(matches!(atlas.pixels(first.tile_id, 1), Found::Unknown));
    let second = add(&atlas, "icons/a.svg", 8)?;
    assert_ne!(first.tile_id, second.tile_id);
    add(&atlas, "icons/b.svg", 8)?;
    let other = add(&atlas, "iconsets/c.svg", 8)?;
    atlas.remove_svg("icons");
    assert_eq!(atlas.len_and_bytes(), (1, 64));
    assert!(is_known(&atlas, other));
    Ok(())
}

#[test]
fn a_tile_without_pixels_is_no_reason_to_paint_again() -> Outcome {
    let atlas = RemoteAtlas::default();
    let empty = add(&atlas, "a", 0)?;
    assert!(matches!(atlas.pixels(empty.tile_id, 1), Found::NoPicture));
    let mut nothing = || Ok(None);
    assert!(atlas.get_or_insert_with(icon("b"), &mut nothing)?.is_none());
    Ok(())
}

#[test]
fn a_picture_shown_small_is_sent_small() -> Outcome {
    let atlas = RemoteAtlas::default();
    let tile = add(&atlas, "a", 100)?.tile_id;
    let sizes = [(0, 100, 1), (1, 100, 1), (2, 50, 2), (3, 34, 3), (2, 50, 2)];
    let mut ids = Vec::new();
    for (least, side, by) in sizes {
        let Found::Pixels(pixels) = atlas.pixels(tile, least) else {
            return Err("gone".into());
        };
        assert_eq!((pixels.tile.width(), pixels.divided_by), (side, by));
        ids.push(pixels.id);
    }
    // One number per size, and the same one for the same size.
    assert_eq!(ids[0], ids[1]);
    assert_eq!(ids[2], ids[4]);
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), 3);
    let (count, bytes) = atlas.len_and_bytes();
    assert_eq!((count, bytes), (1, 100 * 100 + 50 * 50 + 34 * 34));
    Ok(())
}

#[test]
fn what_was_not_seen_for_longest_leaves_first() -> Outcome {
    let atlas = RemoteAtlas::default();
    let side = 4096 / 2;
    let most = MAX_BYTES / (side * side) as usize;
    let mut tiles = Vec::new();
    for at in 0..most {
        atlas.begin_scene();
        tiles.push(add(&atlas, &at.to_string(), side)?);
        // The first one stays on screen.
        assert!(is_known(&atlas, tiles[0]));
        assert!(is_known(&atlas, tiles[at]));
        atlas.end_scene();
    }
    assert_eq!(atlas.len_and_bytes().0, most);
    atlas.begin_scene();
    let last = add(&atlas, "last", side)?;
    assert!(is_known(&atlas, tiles[0]));
    assert!(is_known(&atlas, last));
    atlas.end_scene();
    assert!(atlas.len_and_bytes().1 <= MAX_BYTES / 4 * 3);
    assert!(is_known(&atlas, tiles[0]) && is_known(&atlas, last));
    assert!(!is_known(&atlas, tiles[1]));
    assert!(is_known(&atlas, tiles[most - 1]));
    Ok(())
}
