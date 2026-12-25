//! How long a sound file lasts. A player runs as long as its sound, and mods
//! count on it: some play again as soon as the last one has ended.

use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

/// Enough for the headers, and for the last page of an Ogg file.
const PART: u64 = 64 << 10;
/// Where the file does not say: the usual 128 kbit/s.
const BYTES_PER_SECOND: f64 = 16_000.0;
const MAX_SECONDS: f64 = 3600.0;

/// An estimate where the format is unknown; 0 for what cannot be read.
pub fn seconds(path: &Path) -> f32 {
    let Some((head, tail, bytes)) = parts(path) else {
        return 0.0;
    };
    let known = match head.get(..4) {
        Some(b"RIFF") => wave(&head, bytes),
        Some(b"FORM") => aiff(&head),
        Some(b"OggS") => ogg(&head, &tail),
        Some(b"fLaC") => flac(&head),
        _ => mpeg(&head, bytes),
    };
    let known = known.filter(|seconds| seconds.is_finite() && *seconds >= 0.0);
    let seconds = known.unwrap_or(bytes as f64 / BYTES_PER_SECOND);
    seconds.min(MAX_SECONDS) as f32
}

fn parts(path: &Path) -> Option<(Vec<u8>, Vec<u8>, u64)> {
    let mut file = File::open(path).ok()?;
    let bytes = file.metadata().ok()?.len();
    let (mut head, mut tail) = (Vec::new(), Vec::new());
    file.by_ref().take(PART).read_to_end(&mut head).ok()?;
    let last = bytes.saturating_sub(PART);
    file.seek(SeekFrom::Start(last)).ok()?;
    file.take(PART).read_to_end(&mut tail).ok()?;
    Some((head, tail, bytes))
}

fn bytes<const N: usize>(from: &[u8], at: usize) -> Option<[u8; N]> {
    from.get(at..at.checked_add(N)?)?.try_into().ok()
}

fn little(from: &[u8], at: usize) -> Option<u32> {
    bytes(from, at).map(u32::from_le_bytes)
}

fn big(from: &[u8], at: usize) -> Option<u32> {
    bytes(from, at).map(u32::from_be_bytes)
}

/// Where the chunk `name` of a RIFF or AIFF file has its contents.
fn chunk(head: &[u8], name: &[u8; 4], number: fn(&[u8], usize) -> Option<u32>) -> Option<usize> {
    let mut at = 12;
    while head.get(at..at + 4)? != name {
        let size = number(head, at + 4)? as usize;
        at = at
            .checked_add(8)?
            .checked_add(size)?
            .checked_add(size % 2)?;
    }
    Some(at + 8)
}

fn wave(head: &[u8], bytes: u64) -> Option<f64> {
    let rate = little(head, chunk(head, b"fmt ", little)? + 8)?;
    let data = chunk(head, b"data", little)?;
    // A recorder that was piped does not know the size.
    let size = u64::from(little(head, data - 4)?).min(bytes.saturating_sub(data as u64));
    Some(size as f64 / f64::from(rate))
}

fn aiff(head: &[u8]) -> Option<f64> {
    let common = chunk(head, b"COMM", big)?;
    let frames = big(head, common + 2)?;
    // The rate is a number of 80 bits: an exponent, then 64 bits of value.
    let exponent = u16::from_be_bytes(bytes(head, common + 8)?) & 0x7fff;
    let value = big(head, common + 10)?;
    let rate = f64::from(value) * 2_f64.powi(i32::from(exponent) - 16_383 - 31);
    Some(f64::from(frames) / rate)
}

fn ogg(head: &[u8], tail: &[u8]) -> Option<f64> {
    let find = |name: &[u8]| head.windows(name.len()).position(|part| part == name);
    let rate = match find(b"OpusHead") {
        Some(_) => 48_000,
        None => little(head, find(b"\x01vorbis")? + 12)?,
    };
    let last = tail.windows(4).rposition(|part| part == b"OggS")?;
    let samples = u64::from_le_bytes(bytes(tail, last + 6)?);
    Some(samples as f64 / f64::from(rate))
}

fn flac(head: &[u8]) -> Option<f64> {
    // 20 bits of rate, 8 of others, 36 of samples.
    let packed = u64::from_be_bytes(bytes(head, 18)?);
    let rate = packed >> 44;
    let samples = packed & 0xf_ffff_ffff;
    Some(samples as f64 / rate as f64)
}

/// MPEG audio, layer III: by its Xing header, or as if every frame were as
/// large as the first.
fn mpeg(head: &[u8], size: u64) -> Option<f64> {
    const KBITS: [[u32; 15]; 2] = [
        [
            0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
        ],
        [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
    ];
    const RATES: [u32; 3] = [44_100, 48_000, 32_000];
    let mut start = 0;
    if head.starts_with(b"ID3") {
        // Seven bits per byte.
        let size = bytes::<4>(head, 6)?;
        start = 10
            + size
                .iter()
                .fold(0, |sum, byte| sum << 7 | usize::from(byte & 0x7f));
    }
    if start >= head.len() {
        // A large picture stands before the sound.
        let sound = size.saturating_sub(start as u64);
        return Some(sound as f64 / BYTES_PER_SECOND);
    }
    let frames = head.get(start..)?;
    let first = frames
        .windows(2)
        .position(|pair| pair[0] == 0xff && pair[1] & 0xe6 == 0xe2)?;
    let [_, kind, rates, mode] = bytes::<4>(frames, first)?;
    let (is_one, is_mono) = (kind & 0x18 == 0x18, mode >> 6 == 3);
    let kbits = KBITS
        .get(usize::from(!is_one))?
        .get(usize::from(rates >> 4))?;
    let halved = match kind & 0x18 {
        0x18 => 1,
        0x10 => 2,
        _ => 4,
    };
    let rate = RATES.get(usize::from(rates >> 2 & 3))? / halved;
    let xing = first
        + 4
        + match (is_one, is_mono) {
            (true, false) => 32,
            (false, true) => 9,
            _ => 17,
        };
    let has_count = matches!(frames.get(xing..xing + 4), Some(b"Xing" | b"Info"))
        && big(frames, xing + 4).is_some_and(|flags| flags & 1 != 0);
    if has_count {
        let samples = if is_one { 1152.0 } else { 576.0 };
        let count = big(frames, xing + 8)?;
        return Some(f64::from(count) * samples / f64::from(rate));
    }
    let sound = size.saturating_sub((start + first) as u64);
    Some(sound as f64 * 8.0 / (f64::from(*kbits) * 1000.0))
}

#[cfg(test)]
#[path = "sound_tests.rs"]
mod tests;
