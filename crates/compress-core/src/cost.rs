//! What compressing one file is expected to take, for the job queue: read from the file's header and the options, without
//! decoding. The numbers are measured peak memory per pixel (24 and 48 MP photos one at a time; small ones in a batch) plus
//! at least a fifth.
use crate::convert::Fmt;
use crate::discover::ext_of;
use crate::options::{AnimTo, JpegEncoder, Options};
use crate::queue::Need;
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

const MB: u64 = 1 << 20;
/// Enough of a file for its size, and for whether it is animated.
const HEAD: u64 = 64 << 10;

pub fn estimate(p: &Path, o: &Options) -> Need {
    let len = std::fs::metadata(p).map_or(0, |m| m.len());
    let Some(src) = ext_of(p).and_then(|e| Fmt::from_ext(&e)) else {
        // SVG: small, except for the odd huge drawing
        return Need { bytes: 64 * MB + 20 * len, helper: false };
    };
    let head = head(p);
    // Without a size in the header, assume a well compressed photo of up to 100 MP.
    let (w, h) = dimensions(p, src, &head).unwrap_or_else(|| ((len * 4).clamp(1_000_000, 100_000_000) as u32, 1));
    let target = match (Fmt::from_format(o.format), src, o.anim_to) {
        (Some(t), ..) => t,
        (None, Fmt::Gif, AnimTo::Webp) => Fmt::Webp,
        (None, Fmt::Gif, AnimTo::Avif) => Fmt::Avif,
        _ => src,
    };
    let frames = frames(p, src, &head);
    // A corrupt header can claim any size: capped, so the sums below cannot overflow.
    let from = (w as u64 * h as u64).min(1 << 36);
    let frames = frames.min(1 << 16);
    let to = crate::resize::target_size(w, h, o).map_or(from, |(w, h)| (w as u64 * h as u64).min(from));
    let pixels = if frames > 1 {
        // The frames are held uncompressed, by gifsicle with a byte per pixel.
        from * frames * if target == Fmt::Gif { 2 } else { 6 } + to * 50
    } else {
        // A resize holds the full-size picture next to a 16-bit copy.
        encode(target, src, to, o) + if to < from { from * 20 } else { 0 }
    };
    let helper = [src, target].iter().any(|f| *f == Fmt::Gif || (*f == Fmt::Heic && cfg!(not(target_os = "macos"))));
    Need { bytes: 30 * MB + 2 * len + pixels, helper }
}

/// Peak memory of decoding, encoding and checking `px` pixels.
fn encode(target: Fmt, src: Fmt, px: u64, o: &Options) -> u64 {
    let search = o.target_quality.is_some() && crate::quality_search::supports(target) && !(src == target && matches!(src, Fmt::Png | Fmt::Gif));
    if search {
        let two = target == Fmt::Jpeg && o.jpeg_encoder == JpegEncoder::Auto;
        return match px {
            // Many full-size probes; automatic JPEG runs two searches at once. Alone, a 2 MP file takes up to 580 bytes per
            // pixel, most of it freed memory not yet given back; 14 at once share that and take 180 each.
            ..=crate::quality_search::PROXY_ABOVE => px * if two { 300 } else { 250 },
            // The search runs on a 1.8 MP sample, then a few full-size checks follow.
            _ => (px * 180).max(600 * MB),
        };
    }
    px * match target {
        Fmt::Jpeg => 22,
        Fmt::Png if o.png_optimize_level >= 5 => 65,
        // libheif's tools are separate processes with their own copies.
        Fmt::Heic if cfg!(not(target_os = "macos")) => 150,
        _ => 50,
    }
}

fn head(p: &Path) -> Vec<u8> {
    let mut v = vec![];
    let _ = File::open(p).and_then(|f| f.take(HEAD).read_to_end(&mut v));
    v
}

fn frames(p: &Path, src: Fmt, head: &[u8]) -> u64 {
    let rest = || std::fs::read(p).unwrap_or_default(); // only for files known to be animated, which are few
    match src {
        Fmt::Png => crate::anim::png_frames(head) as u64,
        Fmt::Gif => gif_frames(&rest()),
        Fmt::Webp if crate::webp_codec::is_animated(head) => crate::anim::frame_count(&rest(), src) as u64,
        Fmt::Avif if head.get(8..12) == Some(b"avis") => crate::anim::frame_count(&rest(), src) as u64,
        _ => 1,
    }
}

/// Counts the pictures in a GIF by stepping over its blocks; decoding them (`anim::frame_count`) can take seconds.
fn gif_frames(d: &[u8]) -> u64 {
    let table = |flags: u8| if flags & 0x80 != 0 { 3usize << ((flags & 7) + 1) } else { 0 };
    let mut n = 0;
    let mut step = || -> Option<()> {
        let mut i = 13 + table(*d.get(10)?);
        loop {
            i += match d.get(i)? {
                0x21 => 2,
                0x2C => {
                    n += 1;
                    11 + table(*d.get(i + 9)?)
                }
                _ => return None,
            };
            // the block's data, in pieces of up to 255 bytes that end with an empty one
            while *d.get(i)? != 0 {
                i += 1 + d[i] as usize;
            }
            i += 1;
        }
    };
    step();
    n.max(1)
}

fn dimensions(p: &Path, src: Fmt, head: &[u8]) -> Option<(u32, u32)> {
    let format = match src {
        Fmt::Jpeg => return jpeg_dimensions(&mut BufReader::new(File::open(p).ok()?)),
        Fmt::Avif | Fmt::Heic => return largest_ispe(head),
        Fmt::Jxl => return crate::jxl_codec::dimensions(head),
        Fmt::Png => image::ImageFormat::Png,
        Fmt::Gif => image::ImageFormat::Gif,
        Fmt::Tiff => image::ImageFormat::Tiff,
        Fmt::Webp => image::ImageFormat::WebP,
    };
    image::ImageReader::with_format(BufReader::new(File::open(p).ok()?), format).into_dimensions().ok()
}

/// The size in a JPEG's frame header, stepping over the segments before it (the `image` crate would read the whole file).
fn jpeg_dimensions(r: &mut (impl Read + Seek)) -> Option<(u32, u32)> {
    let mut b = [0u8; 9];
    r.read_exact(&mut b[..2]).ok()?;
    (b[..2] == [0xFF, 0xD8]).then_some(())?;
    loop {
        r.read_exact(&mut b[..1]).ok()?;
        (b[0] == 0xFF).then_some(())?;
        while b[0] == 0xFF {
            r.read_exact(&mut b[..1]).ok()?; // any number of FFs may come before the marker
        }
        let marker = b[0];
        r.read_exact(&mut b[..2]).ok()?;
        let len = u16::from_be_bytes([b[0], b[1]]) as i64;
        if matches!(marker, 0xC0..=0xCF) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
            r.read_exact(&mut b[..5]).ok()?;
            return Some((u16::from_be_bytes([b[3], b[4]]) as u32, u16::from_be_bytes([b[1], b[2]]) as u32));
        }
        (marker != 0xDA && len >= 2).then_some(())?;
        r.seek(SeekFrom::Current(len - 2)).ok()?;
    }
}

/// AVIF and HEIC list the size of every part (tiles, thumbnail, whole picture) in `ispe` boxes; the whole is the largest.
fn largest_ispe(head: &[u8]) -> Option<(u32, u32)> {
    let be = |b: &[u8]| u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
    head.windows(16).filter(|w| w.starts_with(b"ispe")).map(|w| (be(&w[8..]), be(&w[12..]))).max_by_key(|&(w, h)| w as u64 * h as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fx(rel: &str) -> std::path::PathBuf {
        format!("{}/../../fixtures/{rel}", env!("CARGO_MANIFEST_DIR")).into()
    }

    #[test]
    fn header_sizes_match_the_decoded_ones() {
        for f in ["jpeg/baseline.jpg", "jpeg/progressive.jpg", "jpeg/exif_gps_orient6.jpg", "jpeg/cmyk.jpg", "png/rgb16.png", "png/palette.png", "gif/static.gif",
                  "modern/photo.webp", "modern/photo.avif", "modern/photo.jxl", "modern/photo.tiff", "anim/animated.avif"] {
            let fmt = Fmt::from_ext(&ext_of(&fx(f)).unwrap()).unwrap();
            let d = crate::convert::decode_any(&std::fs::read(fx(f)).unwrap(), fmt).unwrap().img;
            let (w, h) = dimensions(&fx(f), fmt, &head(&fx(f))).unwrap_or_else(|| panic!("{f}: no size"));
            assert!((w, h) == (d.w, d.h) || (h, w) == (d.w, d.h), "{f}: {w}x{h}, decoded {}x{}", d.w, d.h);
        }
        // HEIC pictures may be padded to whole blocks
        let (w, h) = dimensions(&fx("modern/photo.heic"), Fmt::Heic, &head(&fx("modern/photo.heic"))).unwrap();
        assert!(w > 0 && h > 0);
    }

    #[test]
    fn frames_are_counted_without_decoding() {
        for (f, n) in [("gif/animated.gif", 8), ("gif/static.gif", 1), ("anim/animated.png", 8), ("anim/animated.webp", 8), ("anim/animated.avif", 8), ("modern/photo.webp", 1), ("png/palette.png", 1)] {
            let fmt = Fmt::from_ext(&ext_of(&fx(f)).unwrap()).unwrap();
            assert_eq!(frames(&fx(f), fmt, &head(&fx(f))), n, "{f}");
        }
    }

    #[test]
    fn broken_or_missing_files_still_get_an_estimate() {
        let o = Options::default();
        for f in ["edge/corrupt_truncated.jpg", "edge/zero_byte.jpg", "edge/notes.txt", "no/such.gif", "no/such.heic", "other/logo.svg"] {
            assert!(estimate(&fx(f), &o).bytes >= 30 * MB, "{f}");
        }
        assert_eq!(gif_frames(b"GIF89a"), 1);
        assert_eq!(jpeg_dimensions(&mut std::io::Cursor::new([0xFF, 0xD8, 0xFF, 0xE0, 0, 0])), None);
    }

    /// Against measured peaks (see the module's comment): never below, and not wastefully above.
    #[test]
    fn estimates_cover_the_measured_peaks() {
        let search = |e| Options { target_quality: Some(88.0), jpeg_encoder: e, ..Default::default() };
        let mp = 1_000_000;
        for (o, target, px, measured_mb) in [
            (search(JpegEncoder::Auto), Fmt::Jpeg, 48 * mp, 5890),
            (search(JpegEncoder::Auto), Fmt::Jpeg, 24 * mp, 3650),
            (search(JpegEncoder::Jpegli), Fmt::Avif, 24 * mp, 3583),
            (search(JpegEncoder::Auto), Fmt::Jpeg, 188 * mp / 100, 342),
            (Options::default(), Fmt::Jpeg, 24 * mp, 411),
            (Options::default(), Fmt::Webp, 24 * mp, 993),
            (Options::default(), Fmt::Png, 24 * mp, 860),
        ] {
            let need = encode(target, Fmt::Tiff, px, &o) + 30 * MB;
            let measured = measured_mb * 1_000_000;
            assert!(need > measured && need < measured * 2, "{target:?} {px}: {need} for {measured}");
        }
    }
}
