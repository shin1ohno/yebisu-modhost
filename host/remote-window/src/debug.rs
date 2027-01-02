//! The debug protocol: one JSON object per line, for tools and test campaigns.
//! A client speaks it when its first byte is `{`.
//!
//! What a tool sees went through the encoder and the decoder of the wire, so
//! every run of a tool also tests the wire. Outlines are sent as masks.
//!
//! In: `size {w, h, s, dark, notes}` in logical points, `down`, `up`, `move`,
//! `leave`, `scroll {dx, dy}`, `touch {id, p}`, `key {key, char, mods}` for both
//! halves of a key, `keydown {key, held, mods}`, `keyup`, `modifiers {mods}`,
//! `text {s}`, `ping`, and every control message of the wire. Events of the
//! pointer have `mods` too. `win` may be left out: the front window. Out: frames `{f, win, w, h, s, tiles, drop, ops, notes}`
//! as [`Frame::to_json`] makes them, `ime`, and the control messages.

use std::collections::{HashMap, HashSet};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use yebisu_scene_wire::{
    Area, ClientControl, Frame, FrameDecoder, FrameEncoder, HostControl, Paint, Rect, Update,
    Viewport, limits::MAX_WINDOW_SIDE, read_message,
};

use crate::{
    Result, coverage,
    outbox::{Restart, Shot},
    protocol::{Protocol, Sent, encode},
};

/// Masks of outlines share the numbers of tiles; this bit tells them apart.
const MASK_BIT: u32 = 1 << 31;

/// Window number that means the front one.
pub(crate) const FRONT: u32 = 0;

/// A finger as the tool reports it, for GPUI's own gesture recognition.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Finger {
    pub win: u32,
    pub id: u64,
    pub phase: FingerPhase,
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FingerPhase {
    Down,
    Moved,
    Up,
    Cancelled,
}

/// One line of the client.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Line {
    Size {
        viewport: Viewport,
        dark: Option<bool>,
        notes: Option<bool>,
    },
    Controls(Vec<ClientControl>),
    Finger(Finger),
}

/// Reads one line. Numbers that are missing are 0.
pub(crate) fn read_line(line: &[u8]) -> Result<Line> {
    let mut value: Value = serde_json::from_slice(line)?;
    let number = |value: &Value, name: &str| value[name].as_f64().unwrap_or(0.0) as f32;
    let win = value["win"].as_u64().and_then(|win| win.try_into().ok());
    let win: u32 = win.unwrap_or(FRONT);
    let kind = value["t"].as_str().unwrap_or_default().to_owned();
    match kind.as_str() {
        "size" => {
            let scale = number(&value, "s").clamp(1.0, 4.0);
            let side = |name| {
                let pixels = number(&value, name).clamp(200.0, 4096.0) * scale;
                pixels.round().min(MAX_WINDOW_SIDE.into()) as u16
            };
            let viewport = Viewport {
                width: side("w"),
                height: side("h"),
                scale,
            };
            return Ok(Line::Size {
                viewport,
                dark: value["dark"].as_bool(),
                notes: value["notes"].as_bool(),
            });
        }
        "touch" => {
            let phase = match value["p"].as_str() {
                Some("start") => FingerPhase::Down,
                Some("end") => FingerPhase::Up,
                Some("cancel") => FingerPhase::Cancelled,
                _ => FingerPhase::Moved,
            };
            return Ok(Line::Finger(Finger {
                win,
                id: value["id"].as_u64().unwrap_or(0),
                phase,
                x: number(&value, "x"),
                y: number(&value, "y"),
            }));
        }
        "key" => {
            let key = value["key"].as_str().unwrap_or_default().to_owned();
            let text = value["char"].as_str().map(str::to_owned);
            let mods = serde_json::from_value(value["mods"].take()).unwrap_or_default();
            return Ok(Line::Controls(vec![
                ClientControl::KeyDown {
                    win,
                    key: key.clone(),
                    text,
                    repeat: false,
                    mods,
                },
                ClientControl::KeyUp { win, key, mods },
            ]));
        }
        _ => {}
    }
    let Some(fields) = value.as_object_mut() else {
        return Ok(Line::Controls(Vec::new()));
    };
    let renamed = match kind.as_str() {
        "down" => Some("press"),
        "up" => Some("release"),
        "keydown" => Some("key_down"),
        "keyup" => Some("key_up"),
        "text" => Some("commit"),
        "mark" => Some("marked"),
        _ => None,
    };
    if let Some(renamed) = renamed {
        fields.insert("t".to_owned(), json!(renamed));
    }
    for (old, new) in [
        ("b", "button"),
        ("n", "clicks"),
        ("s", "text"),
        ("char", "text"),
        ("held", "repeat"),
    ] {
        if kind != "ping"
            && !fields.contains_key(new)
            && let Some(value) = fields.remove(old)
        {
            fields.insert(new.to_owned(), value);
        }
    }
    let defaults = [
        ("win", json!(win)),
        ("x", json!(0)),
        ("y", json!(0)),
        ("dx", json!(0)),
        ("dy", json!(0)),
        ("phase", json!("moved")),
        ("mods", json!({})),
    ];
    for (name, value) in defaults {
        fields.entry(name).or_insert(value);
    }
    Ok(Line::Controls(vec![serde_json::from_value(value)?]))
}

/// The host's half.
pub(crate) struct Lines {
    encoder: FrameEncoder,
    decoder: FrameDecoder,
    frame: u32,
    /// Tiles a window was sent; tools keep them by window and number.
    tiles: HashSet<(u32, u32)>,
    /// Outlines of the last frame: which part of which is which mask.
    masks: HashMap<(u32, Rect), u32>,
    last_mask: u32,
    with_notes: bool,
    caret: HashMap<u32, Value>,
}

impl Lines {
    pub fn new(viewport: Viewport, with_notes: bool) -> Result<Self> {
        let decoder = FrameDecoder::new(viewport)?;
        Ok(Self {
            encoder: FrameEncoder::new(decoder.epoch(), viewport)?,
            decoder,
            frame: 0,
            tiles: HashSet::new(),
            masks: HashMap::new(),
            last_mask: 0,
            with_notes,
            caret: HashMap::new(),
        })
    }

    /// What the client's half makes of these bytes.
    fn receive(&mut self, mut bytes: &[u8]) -> Result<Option<Frame>> {
        let mut frame = None;
        while let Some(message) = read_message(&mut bytes)? {
            match self.decoder.apply(&message)? {
                Update::Frame(new) => frame = Some(new),
                Update::Dropped { tiles, .. } => {
                    self.tiles.retain(|(_, tile)| !tiles.contains(tile));
                }
                _ => {}
            }
        }
        Ok(frame)
    }

    fn frame_line(&mut self, frame: &Frame) -> Value {
        let window = frame.scene.window;
        let mut line = frame.to_json(|tile| self.tiles.insert((window, tile)));
        let mut shown = HashMap::new();
        let mut fresh = Vec::new();
        let ops = line["ops"].as_array_mut();
        let scene = &frame.scene;
        for (json, op) in ops.into_iter().flatten().zip(&scene.ops) {
            let Paint::Path { path, x, y, .. } = op.paint else {
                continue;
            };
            let Some(shape) = scene.paths.get(&path) else {
                continue;
            };
            let area = visible(op.clip, shape.bounds(), [x, y]);
            let part = Rect {
                x: area.x - x,
                y: area.y - y,
                ..area
            };
            let known = self.masks.get(&(path, part)).or(shown.get(&(path, part)));
            let id = known.copied().unwrap_or_else(|| {
                self.last_mask = (self.last_mask + 1) & !MASK_BIT;
                let id = self.last_mask | MASK_BIT;
                let mask = coverage::mask(shape.contours(), shape.even_odd(), part);
                fresh.push(json!([id, "m", part.w, part.h, STANDARD.encode(mask)]));
                id
            });
            shown.insert((path, part), id);
            let (clip, background) = (json[5].take(), json[7].take());
            let bounds = json[8].take();
            *json = json!([
                "p", area.x, area.y, area.w, area.h, clip, id, background, bounds
            ]);
        }
        let gone = |(part, id): (&(u32, Rect), &u32)| (!shown.contains_key(part)).then_some(*id);
        line["drop"] = self.masks.iter().filter_map(gone).collect();
        self.masks = shown;
        if let Some(tiles) = line["tiles"].as_array_mut() {
            tiles.extend(fresh);
        }
        if let Some(fields) = line.as_object_mut() {
            fields.remove("paths");
            if !self.with_notes {
                fields.insert("notes".to_owned(), Value::Null);
            }
        }
        line
    }
}

/// The pixels a path at `origin` can touch inside its clip.
fn visible(clip: Area, [left, top, width, height]: [f32; 4], origin: [i32; 2]) -> Rect {
    let [x, y] = origin.map(|value| value as f32);
    let edges = [
        (x + left).floor(),
        (y + top).floor(),
        (x + left + width).ceil(),
        (y + top + height).ceil(),
    ];
    let [left, top, right, bottom] = edges.map(|edge| edge as i32);
    clip.crop(Rect::from_edges(left, top, right, bottom)).rect()
}

fn put_line(value: &Value, bytes: &mut Vec<u8>) {
    bytes.extend(value.to_string().into_bytes());
    bytes.push(b'\n');
}

impl Protocol for Lines {
    fn is_ready(&self) -> bool {
        self.encoder.is_ready()
    }

    fn restart(&mut self, restart: Restart) -> Result<()> {
        let epoch = self.decoder.begin(restart.viewport)?;
        self.encoder.restart(epoch, restart.viewport)?;
        self.tiles.clear();
        self.masks.clear();
        self.frame = 0;
        Ok(())
    }

    /// The client does not acknowledge; see [`written`](Self::written).
    fn acknowledge(&mut self, _epoch: u32, _frame: u32) -> Result<()> {
        Ok(())
    }

    fn set_main(&mut self, window: u32) {
        self.encoder.set_main(window);
    }

    fn close(&mut self, window: u32) {
        self.encoder.close(window);
        self.tiles.retain(|(owner, _)| *owner != window);
        self.caret.remove(&window);
    }

    /// Under the names the tools know.
    fn control(&mut self, control: &HostControl, bytes: &mut Vec<u8>) -> Result<()> {
        self.receive(&control.to_bytes(self.encoder.epoch())?)?;
        let line = match control {
            HostControl::OpenFile { path, reveal } => {
                json!({"t": if *reveal { "reveal" } else { "open_path" }, "path": path})
            }
            HostControl::ClipboardWrite { text } => json!({"t": "clipboard", "text": text}),
            control => serde_json::to_value(control)?,
        };
        put_line(&line, bytes);
        Ok(())
    }

    fn frame(&mut self, shot: &Shot, bytes: &mut Vec<u8>) -> Result<Sent> {
        let (sent, encoded) = encode(&mut self.encoder, shot)?;
        let Some(encoded) = encoded else {
            return Ok(sent);
        };
        self.frame = encoded.frame.unwrap_or(self.frame);
        let Some(frame) = self.receive(&encoded.bytes)? else {
            return Ok(sent);
        };
        let line = self.frame_line(&frame);
        put_line(&line, bytes);
        let window = frame.scene.window;
        let mut caret = json!({"t": "ime", "win": window, "on": frame.notes.accepts_text});
        if let Some(area) = frame.notes.caret {
            for (name, value) in [("x", area.x), ("y", area.y), ("w", area.w), ("h", area.h)] {
                caret[name] = json!(f32::from(value) / frame.scene.scale);
            }
        }
        if self.caret.get(&window) != Some(&caret) {
            put_line(&caret, bytes);
            self.caret.insert(window, caret);
        }
        Ok(sent)
    }

    fn written(&mut self) -> Result<()> {
        Ok(self.encoder.acknowledge(self.encoder.epoch(), self.frame)?)
    }
}

#[cfg(test)]
#[path = "debug_tests.rs"]
mod tests;
