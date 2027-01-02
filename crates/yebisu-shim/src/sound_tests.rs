//! Headers written by hand, as the formats describe them.

use super::*;

type Outcome = Result<(), Box<dyn std::error::Error>>;

fn length(name: &str, bytes: &[u8]) -> std::io::Result<f32> {
    let name = format!("yebisu-shim-length-{name}-{}", std::process::id());
    let path = std::env::temp_dir().join(name);
    std::fs::write(&path, bytes)?;
    let length = seconds(&path);
    std::fs::remove_file(path)?;
    Ok(length)
}

fn join(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}

#[test]
fn a_wave_file() -> Outcome {
    let format = join(&[
        &1_u16.to_le_bytes(),
        &1_u16.to_le_bytes(),
        &8000_u32.to_le_bytes(),
        &16_000_u32.to_le_bytes(),
        &[2, 0, 16, 0],
    ]);
    let file = |size: u32| {
        join(&[
            b"RIFF\0\0\0\0WAVELIST\x03\0\0\0abc\0fmt \x10\0\0\0",
            &format,
            b"data",
            &size.to_le_bytes(),
            &[0; 24_000],
        ])
    };
    assert_eq!(length("wav", &file(24_000))?, 1.5);
    // Written into a pipe, so the size is only what the header had room for.
    assert_eq!(length("piped", &file(u32::MAX))?, 1.5);
    Ok(())
}

#[test]
fn an_aiff_file() -> Outcome {
    // 44,100 Hz as a number of 80 bits.
    let rate = [0x40, 0x0e, 0xac, 0x44, 0, 0, 0, 0, 0, 0];
    let file = join(&[
        b"FORM\0\0\0\0AIFFCOMM\0\0\0\x12\0\x02",
        &88_200_u32.to_be_bytes(),
        &[0, 16],
        &rate,
    ]);
    assert_eq!(length("aiff", &file)?, 2.0);
    Ok(())
}

#[test]
fn ogg_and_flac() -> Outcome {
    let page =
        |samples: u64, body: &[u8]| join(&[b"OggS\0\0", &samples.to_le_bytes(), &[0; 14], body]);
    let vorbis = join(&[b"\x01vorbis\0\0\0\0\x02", &22_050_u32.to_le_bytes()]);
    let file = join(&[&page(0, &vorbis), &[7; 100_000], &page(66_150, b"")]);
    assert_eq!(length("vorbis", &file)?, 3.0);
    let file = join(&[&page(0, b"OpusHead"), &page(24_000, b"")]);
    assert_eq!(length("opus", &file)?, 0.5);
    let packed = 48_000_u64 << 44 | 0xff << 36 | 96_000;
    let file = join(&[b"fLaC\0\0\0\x22", &[0; 10], &packed.to_be_bytes()]);
    assert_eq!(length("flac", &file)?, 2.0);
    Ok(())
}

#[test]
fn mpeg_audio() -> Outcome {
    // MPEG 1, layer III, 128 kbit/s, 44,100 Hz, stereo.
    let frame = [0xff, 0xfb, 0x90, 0x00];
    let tag = b"ID3\x04\0\0\0\0\x01\x00";
    let file = join(&[tag, &[0; 128], &frame, &[0; 31_996]]);
    assert_eq!(length("mp3", &file)?, 2.0);
    let counted = join(&[&frame, &[0; 32], b"Xing\0\0\0\x01", &1000_u32.to_be_bytes()]);
    let expected = 1000.0 * 1152.0 / 44_100.0;
    assert!((length("counted", &counted)? - expected).abs() < 0.001);
    Ok(())
}

#[test]
fn what_is_no_sound_still_has_a_length() -> Outcome {
    assert_eq!(length("empty", b"")?, 0.0);
    assert_eq!(length("unknown", &[1; 8000])?, 0.5);
    assert_eq!(seconds(Path::new("/no/such/file")), 0.0);
    for start in [
        &b"RIFF"[..],
        b"FORM",
        b"OggS",
        b"fLaC",
        b"ID3",
        &[0xff, 0xfb],
    ] {
        for rest in [0, 0xff] {
            for size in [0, 1, 7, 8, 9, 20, 40, 200] {
                let file = join(&[start, &vec![rest; size]]);
                let length = length("broken", &file)?;
                assert!(
                    (0.0..=3600.0).contains(&length),
                    "{start:?} {rest} {size}: {length}"
                );
            }
        }
    }
    Ok(())
}
