//! HEIC where Apple's ImageIO does not exist (Linux): the system's libheif command-line tools do the work.
//!
//! The static musl binary cannot load shared libraries, and it contains no HEVC code. Instead, like gifsicle for
//! GIFs, it runs libheif's `heif-enc` and `heif-dec` (`heif-convert` before libheif 1.17) when they are installed;
//! the distribution's libheif and its x265 (encoder) and libde265 (decoder) plugins supply HEVC.
//!
//! - Encoding writes the (already policy-edited) pixels, ICC, EXIF and XMP to a temporary PNG, which heif-enc
//!   carries into the HEIC; `-b 10` needs a 16-bit PNG (an 8-bit one silently stays 8-bit).
//! - Decoding writes a temporary PNG with heif-dec. libheif applies the HEIF rotation/mirror properties itself,
//!   so the EXIF orientation that heif-dec copies into that PNG is ignored.
//! - Writing needs the decoder too: every result is verified by decoding it before the original is replaced.
//! - Each heif-enc runs x265 with its own thread pool inside our worker threads; that is not tuned here.
//!
//! What is installed is probed once per process (`tools()`).
use crate::meta::Carried;
use crate::pixels::{err, CResult, Decoded, Rgba};
use image::ImageDecoder;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

/// The docs page every "missing" message points to.
pub const DOCS_URL: &str = "https://nickv2002.github.io/ImageCompress/heic-linux/";

/// What `tools()` found on this system.
#[derive(Debug, Clone, Default)]
pub struct Tools {
    pub enc: Option<PathBuf>,
    /// heif-dec, or heif-convert on libheif < 1.17
    pub dec: Option<PathBuf>,
    pub info: Option<PathBuf>,
    /// libheif version, e.g. "1.21.2"
    pub version: Option<String>,
    /// ID of the HEVC encoder plugin heif-enc lists (e.g. "x265"); `None` = no HEVC encoder
    pub hevc_encoder: Option<String>,
    /// ID of the HEVC decoder plugin (e.g. "libde265"); `None` = no HEVC decoder
    pub hevc_decoder: Option<String>,
    /// A tool exists but does not run (e.g. a missing shared library): which, and its error
    pub broken: Option<String>,
}

impl Tools {
    pub fn installed(&self) -> bool {
        self.enc.is_some() || self.dec.is_some()
    }

    pub fn can_read(&self) -> bool {
        self.broken.is_none() && self.dec.is_some() && self.hevc_decoder.is_some()
    }

    /// Writing also needs the decoder: the pipeline decodes every result before keeping it.
    pub fn can_write(&self) -> bool {
        self.can_read() && self.enc.is_some() && self.hevc_encoder.is_some()
    }

    /// Why HEIC cannot be read (`write == false`) or read and written; `None` when it can. Names every missing piece.
    pub fn unavailable(&self, write: bool) -> Option<String> {
        if if write { self.can_write() } else { self.can_read() } {
            return None;
        }
        if !self.installed() {
            return Some(format!("HEIC needs libheif's command-line tools (heif-enc, heif-dec), which are not installed; see {DOCS_URL}"));
        }
        if let Some(b) = &self.broken {
            return Some(format!("HEIC: libheif's tools are installed but do not run ({b}); see {DOCS_URL}"));
        }
        let mut miss = vec![];
        if write && self.enc.is_none() {
            miss.push("heif-enc is not installed");
        } else if write && self.hevc_encoder.is_none() {
            miss.push("libheif has no HEVC encoder (the x265 plugin)");
        }
        if self.dec.is_none() {
            miss.push("heif-dec is not installed");
        } else if self.hevc_decoder.is_none() {
            miss.push("libheif has no HEVC decoder (the libde265 plugin)");
        }
        let what = if write { "Writing HEIC needs" } else { "Reading HEIC needs" };
        Some(format!("{what} HEVC support from libheif: {}; see {DOCS_URL}", miss.join(", and ")))
    }
}

/// The tools on this system, probed on first use.
pub fn tools() -> &'static Tools {
    static T: OnceLock<Tools> = OnceLock::new();
    T.get_or_init(|| {
        let find = crate::helper::find;
        probe(find("heif-enc"), find("heif-dec").or_else(|| find("heif-convert")), find("heif-info"))
    })
}

/// "<tool>: <why>", unless the message already names the tool (the loader's "error while loading shared libraries" does).
fn failure(bin: &Path, m: &str) -> String {
    let p = bin.display().to_string();
    if m.starts_with(&p) { m.to_string() } else { format!("{p}: {m}") }
}

fn probe(enc: Option<PathBuf>, dec: Option<PathBuf>, info: Option<PathBuf>) -> Tools {
    let mut t = Tools { enc, dec, info, ..Default::default() };
    if let Some(e) = t.enc.clone() {
        match run(&e, ["--list-encoders"]) {
            Ok(out) => t.hevc_encoder = first_codec(&out, "HEIC encoders:"),
            Err(m) => t.broken = Some(failure(&e, &m)),
        }
        t.version = version_of(&e);
    }
    if let Some(d) = t.dec.clone() {
        match run(&d, ["--list-decoders"]) {
            Ok(out) => t.hevc_decoder = first_codec(&out, "HEIC decoders:"),
            Err(m) => t.broken = t.broken.take().or_else(|| Some(failure(&d, &m))),
        }
        if t.version.is_none() {
            t.version = version_of(&d);
        }
    }
    t
}

/// Run a tool; stdout on success, otherwise its stderr (or exit status). x265 prints "[error]" lines even on
/// success, so stderr alone never means failure.
fn run<I: IntoIterator<Item = S>, S: AsRef<OsStr>>(bin: &Path, args: I) -> Result<String, String> {
    let out = Command::new(bin).args(args).stdin(Stdio::null()).output().map_err(|e| e.to_string())?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    let e = String::from_utf8_lossy(&out.stderr);
    let e: Vec<&str> = e.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("x265 [")).collect();
    let mut m = e.join("; ");
    if m.len() > 300 {
        m.truncate(m.char_indices().nth(300).map_or(m.len(), |(i, _)| i));
        m.push('…');
    }
    Err(if m.is_empty() { format!("{}", out.status) } else { m })
}

/// First codec ID listed under `header` in `heif-enc --list-encoders` / `heif-dec --list-decoders` output:
/// "HEIC encoders:\n- x265 = x265 HEVC encoder (4.1) [default]\n..." -> "x265".
pub(crate) fn first_codec(list: &str, header: &str) -> Option<String> {
    let mut lines = list.lines().skip_while(|l| l.trim() != header).skip(1);
    let l = lines.next()?.trim();
    let id = l.strip_prefix("- ")?.split(" = ").next()?.trim();
    (!id.is_empty()).then(|| id.to_string())
}

/// libheif version from `--version` ("1.21.2\nlibheif: 1.21.2") or, on libheif < 1.17 which lacks `--version`,
/// from the `--help` banner (" heif-enc  libheif version: 1.15.1").
fn version_of(bin: &Path) -> Option<String> {
    ["--version", "--help"].iter().find_map(|a| {
        let out = Command::new(bin).arg(a).stdin(Stdio::null()).output().ok()?;
        parse_version(&format!("{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
    })
}

pub(crate) fn parse_version(s: &str) -> Option<String> {
    s.lines().find_map(|l| {
        let i = l.find("libheif version:").map(|i| i + 16).or_else(|| l.find("libheif:").map(|i| i + 8))?;
        let v = l[i..].split_whitespace().next()?;
        v.chars().next()?.is_ascii_digit().then(|| v.to_string())
    })
}

/// Brands of the `ftyp` box (major brand first), if `data` starts with one.
pub(crate) fn brands(data: &[u8]) -> Vec<[u8; 4]> {
    if data.get(4..8) != Some(b"ftyp") {
        return vec![];
    }
    let len = data.get(0..4).map_or(0, |b| u32::from_be_bytes(b.try_into().unwrap()) as usize).min(data.len());
    let mut v = vec![];
    if let Some(m) = data.get(8..12) {
        v.push(m.try_into().unwrap());
    }
    v.extend(data.get(16..len.max(16)).unwrap_or(&[]).chunks_exact(4).map(|c| <[u8; 4]>::try_from(c).unwrap()));
    v
}

/// An image sequence (HEVC / AVC track, `msf1`), as opposed to still image items. libheif's tools decode only the
/// primary still of such a file (or refuse it), so it must be detected here, not by the decoder.
pub(crate) fn is_sequence(data: &[u8]) -> bool {
    brands(data).iter().any(|b| matches!(b, b"msf1" | b"hevc" | b"hevx" | b"hevs" | b"hevm" | b"avcs"))
}

/// Number of top-level images heif-info lists ("image: 64x48 (id=1), primary"), plus whether it shows a track.
pub(crate) fn info_counts(out: &str) -> (usize, bool) {
    (out.lines().filter(|l| l.starts_with("image: ")).count(), out.lines().any(|l| l.starts_with("track ")))
}

/// Images in a HEIC file: >1 for a sequence or a multi-image file (those are skipped, never flattened to one).
pub fn frame_count(data: &[u8]) -> u32 {
    if is_sequence(data) {
        return 2;
    }
    let Some(info) = tools().info.as_ref() else { return 1 };
    let Ok(dir) = tempfile::tempdir() else { return 1 };
    let p = dir.path().join("in.heic");
    if std::fs::write(&p, data).is_err() {
        return 1;
    }
    match run(info, [p.as_os_str()]) {
        Ok(out) => match info_counts(&out) {
            (_, true) => 2,
            (n, _) => n.max(1) as u32,
        },
        // a file heif-info cannot read fails in the decoder with a proper message
        Err(_) => 1,
    }
}

/// Bit depth of the first HEVC stream (from the `hvcC` box: bitDepthLumaMinus8).
pub fn bit_depth(heic: &[u8]) -> Option<u8> {
    let at = heic.windows(4).position(|w| w == b"hvcC")? + 4;
    heic.get(at + 17).map(|b| (b & 7) + 8)
}

/// An HEVC-coded HEIF still: never accept another codec (AV1, ...) under a .heic name.
pub(crate) fn is_hevc_heic(data: &[u8]) -> bool {
    let b = brands(data);
    b.iter().any(|b| matches!(b, b"heic" | b"heix")) && data.windows(4).any(|w| w == b"hvcC") && !data.windows(4).any(|w| w == b"av1C")
}

/// Samples for the temporary PNG; 16-bit is what makes heif-enc's `-b 10` produce Main10.
pub enum Pixels<'a> {
    Rgba8(&'a Rgba),
    /// straight-alpha RGBA, 16 bits per sample
    Rgba16 { w: u32, h: u32, px: &'a [u16] },
}

/// Write the temporary PNG heif-enc reads: pixels, ICC (iCCP), EXIF (eXIf, raw TIFF) and XMP (iTXt).
fn write_png(path: &Path, px: &Pixels, icc: Option<&[u8]>, meta: &Carried) -> CResult<()> {
    let (w, h, alpha, data, depth) = match px {
        Pixels::Rgba8(im) => {
            let a = im.has_alpha();
            (im.w, im.h, a, if a { im.px.clone() } else { im.rgb3() }, png::BitDepth::Eight)
        }
        Pixels::Rgba16 { w, h, px } => {
            let a = px.chunks_exact(4).any(|p| p[3] != u16::MAX);
            let n = if a { 4 } else { 3 };
            let d: Vec<u8> = px.chunks_exact(4).flat_map(|p| p[..n].iter().flat_map(|v| v.to_be_bytes())).collect();
            (*w, *h, a, d, png::BitDepth::Sixteen)
        }
    };
    let mut info = png::Info::with_size(w, h);
    info.color_type = if alpha { png::ColorType::Rgba } else { png::ColorType::Rgb };
    info.bit_depth = depth;
    info.icc_profile = icc.map(|i| i.to_vec().into());
    info.exif_metadata = meta.exif.as_ref().map(|e| e.clone().into());
    let f = std::io::BufWriter::new(std::fs::File::create(path).map_err(err)?);
    let mut enc = png::Encoder::with_info(f, info).map_err(err)?;
    enc.set_compression(png::Compression::Fast);
    if let Some(x) = meta.xmp.as_deref().and_then(|x| std::str::from_utf8(x).ok()) {
        enc.add_itxt_chunk("XML:com.adobe.xmp".into(), x.to_string()).map_err(err)?;
    }
    let mut wr = enc.write_header().map_err(err)?;
    wr.write_image_data(&data).map_err(err)?;
    wr.finish().map_err(err)
}

/// Encode to HEIC with heif-enc at `quality` (its own -q scale, 1-100). `depth >= 10` writes HEVC Main10.
pub fn encode(px: &Pixels, quality: u8, depth: u8, icc: Option<&[u8]>, meta: &Carried) -> CResult<(Vec<u8>, String)> {
    let t = tools();
    if let Some(why) = t.unavailable(true) {
        return Err(why);
    }
    let dir = tempfile::tempdir().map_err(err)?;
    let (src, dst) = (dir.path().join("in.png"), dir.path().join("out.heic"));
    let promoted;
    let px = match px {
        Pixels::Rgba8(im) if depth >= 10 => {
            promoted = im.px.iter().map(|&v| v as u16 * 257).collect::<Vec<u16>>();
            Pixels::Rgba16 { w: im.w, h: im.h, px: &promoted }
        }
        Pixels::Rgba8(im) => Pixels::Rgba8(im),
        Pixels::Rgba16 { w, h, px } => Pixels::Rgba16 { w: *w, h: *h, px },
    };
    write_png(&src, &px, icc, meta)?;
    let q = quality.clamp(1, 100).to_string();
    let mut args: Vec<&OsStr> = vec!["-q".as_ref(), q.as_ref()];
    if depth >= 10 {
        args.extend::<[&OsStr; 2]>(["-b".as_ref(), "10".as_ref()]);
    }
    args.extend([src.as_os_str(), "-o".as_ref(), dst.as_os_str()]);
    run(t.enc.as_ref().unwrap(), args).map_err(|e| format!("heif-enc: {e}"))?;
    let b = std::fs::read(&dst).map_err(|e| format!("heif-enc wrote no output: {e}"))?;
    if !is_hevc_heic(&b) {
        return Err("heif-enc did not produce an HEVC-coded HEIC".into());
    }
    let name = format!("libheif-{}{}", t.hevc_encoder.as_deref().unwrap_or("hevc"), if depth >= 10 { "-10bit" } else { "" });
    Ok((b, name))
}

/// Decode the primary image to RGBA8 + ICC (pixels upright: libheif applies irot/imir; EXIF orientation is not
/// applied again). 10/12-bit HEIC arrives as a 16-bit PNG and is rounded to 8 bits like every other decoder here.
pub fn decode(data: &[u8]) -> CResult<Decoded> {
    let t = tools();
    if let Some(why) = t.unavailable(false) {
        return Err(why);
    }
    let dir = tempfile::tempdir().map_err(err)?;
    let (src, dst) = (dir.path().join("in.heic"), dir.path().join("out.png"));
    std::fs::write(&src, data).map_err(err)?;
    run(t.dec.as_ref().unwrap(), [OsStr::new("--quiet"), src.as_os_str(), dst.as_os_str()]).map_err(|e| format!("heif-dec: {e}"))?;
    if !dst.exists() {
        // several top-level images are written as out-1.png, out-2.png, ...
        return Err(if dir.path().join("out-1.png").exists() { crate::anim::UNSUPPORTED.to_string() } else { "heif-dec wrote no output".into() });
    }
    let f = std::io::BufReader::new(std::fs::File::open(&dst).map_err(err)?);
    let mut dec = image::codecs::png::PngDecoder::new(f).map_err(err)?;
    let icc = dec.icc_profile().map_err(err)?;
    let rgba = image::DynamicImage::from_decoder(dec).map_err(err)?.into_rgba8();
    Ok(Decoded::new(Rgba { w: rgba.width(), h: rgba.height(), px: rgba.into_raw() }, icc))
}

/// 16-bit PNG/TIFF straight to 10-bit HEIC without squeezing through the 8-bit pipeline type (the Linux side of
/// `heic_codec::encode_16bit_source`). `Ok(None)` when the source is not 16-bit or pixel work (resize, sRGB
/// conversion) is asked for; the 8-bit route then still writes 10-bit HEIC from promoted samples.
pub fn encode_16bit_source(data: &[u8], fmt: image::ImageFormat, o: &crate::options::Options) -> CResult<Option<(Vec<u8>, String)>> {
    use crate::options::Metadata;
    if o.max_dimension.is_some() || o.scale.is_some() || o.convert_to_srgb {
        return Ok(None);
    }
    let mut dec = image::ImageReader::with_format(std::io::Cursor::new(data), fmt).into_decoder().map_err(err)?;
    if dec.original_color_type().bits_per_pixel() / dec.original_color_type().channel_count() as u16 != 16 {
        return Ok(None);
    }
    let icc = dec.icc_profile().map_err(err)?;
    let orient = dec.orientation().map_err(err)?;
    let tiff_exif = if fmt == image::ImageFormat::Tiff { dec.exif_metadata().ok().flatten() } else { None };
    let mut img = image::DynamicImage::from_decoder(dec).map_err(err)?;
    img.apply_orientation(orient);
    let rgba = img.into_rgba16();
    let mut icc = if o.metadata != Metadata::None { icc } else { None };
    if o.compact_icc && icc.as_deref().is_some_and(crate::color::is_srgb_equivalent) {
        icc = None;
    }
    // EXIF/XMP under the metadata policy, as the 8-bit route carries them
    let mut d = Decoded::new(Rgba { w: 0, h: 0, px: vec![] }, None);
    (d.exif, d.xmp) = if fmt == image::ImageFormat::Tiff { (tiff_exif, None) } else { crate::meta::extract(data, crate::convert::Fmt::Png) };
    let carried = crate::meta::carry(&d, o);
    let px = Pixels::Rgba16 { w: rgba.width(), h: rgba.height(), px: rgba.as_raw() };
    encode(&px, o.heic_quality, 10, icc.as_deref(), &carried).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fx(rel: &str) -> Vec<u8> {
        std::fs::read(format!("{}/../../fixtures/{rel}", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }

    // Real outputs captured from libheif 1.21.2 (Ubuntu 26.04) and 1.15.1 (Debian 12).
    const ENC_121_NO_X265: &str = "AVC encoders:\nAVIF encoders:\n- aom = AOMedia Project AV1 Encoder v3.13.1 [default]\nHEIC encoders:\nJPEG encoders:\nJPEG 2000 encoders:\nUncompressed encoders:\n- uncompressed = builtin [default]\nVVIC encoders:\n";
    const ENC_121: &str = "AVC encoders:\nAVIF encoders:\nHEIC encoders:\n- x265 = x265 HEVC encoder (4.1+1-1d117be) [default]\nJPEG encoders:\n";
    const ENC_115: &str = "HEIC encoders:\n- x265 = x265 HEVC encoder (3.5+1-f0c1022b6) [default]\nAVIF encoders:\n- aom = AOMedia Project AV1 Encoder v3.6.0 [default]\n";
    const DEC_121_NO_DE265: &str = "AVC decoders:\nAVIF decoders:\n- aom = AOMedia Project AV1 Decoder v3.13.1\nHEIC decoders:\nJPEG decoders:\nuncompressed:\n- uncompressed = builtin\n";
    const DEC_121: &str = "AVIF decoders:\n- aom = AOMedia Project AV1 Decoder v3.13.1\nHEIC decoders:\n- libde265 = libde265 HEVC decoder, version 1.0.16\nJPEG decoders:\n";
    const INFO_MULTI_115: &str = "MIME type: image/heic\nmain brand: heic\ncompatible brands: mif1, heic, miaf\n\nimage: 64x48 (id=2), primary\n  color profile: no\nmetadata:\n  none\nimage: 64x48 (id=4)\n  color profile: no\n";
    const INFO_STILL_121: &str = "MIME type: image/heic\nmain brand: heic\n\nimage: 64x48 (id=1), primary\n  colorspace: YCbCr, 4:2:0\n  bit depth: 8\n  thumbnail: 16x12\n  color profile: nclx\nMIME items:\n";
    const INFO_SEQ_121: &str = "MIME type: image/heic-sequence\nmain brand: hevx\n\nimage: 160x120 (id=1), primary\n  bit depth: 10\n\nsequence time scale: 30 Hz\ntrack 1\n  handler: 'pict' = image sequence\n";

    #[test]
    fn parses_codec_lists() {
        assert_eq!(first_codec(ENC_121, "HEIC encoders:").as_deref(), Some("x265"));
        assert_eq!(first_codec(ENC_115, "HEIC encoders:").as_deref(), Some("x265"));
        // without the x265 plugin heif-enc only has AV1 / uncompressed: no HEVC encoder, never a fallback
        assert_eq!(first_codec(ENC_121_NO_X265, "HEIC encoders:"), None);
        assert_eq!(first_codec(DEC_121, "HEIC decoders:").as_deref(), Some("libde265"));
        assert_eq!(first_codec(DEC_121_NO_DE265, "HEIC decoders:"), None);
        assert_eq!(first_codec("", "HEIC decoders:"), None);
    }

    #[test]
    fn parses_versions() {
        assert_eq!(parse_version("1.21.2\nlibheif: 1.21.2\nplugin path: /usr/lib").as_deref(), Some("1.21.2"));
        assert_eq!(parse_version(" heif-enc  libheif version: 1.15.1\n------\nUsage: heif-enc").as_deref(), Some("1.15.1"));
        assert_eq!(parse_version("heif-enc: unrecognized option '--version'"), None);
    }

    #[test]
    fn counts_images_from_heif_info() {
        assert_eq!(info_counts(INFO_MULTI_115), (2, false));
        assert_eq!(info_counts(INFO_STILL_121), (1, false));
        assert_eq!(info_counts(INFO_SEQ_121), (1, true));
    }

    #[test]
    fn sequences_are_detected_from_the_brands() {
        assert!(is_sequence(&fx("anim/sequence.heic")));
        assert!(!is_sequence(&fx("modern/photo.heic")));
        assert!(!is_sequence(&fx("modern/photo.avif")));
        assert!(is_hevc_heic(&fx("modern/photo.heic")));
        assert!(!is_hevc_heic(&fx("modern/photo.avif")));
        assert_eq!(bit_depth(&fx("modern/photo.heic")), Some(8));
        assert_eq!(bit_depth(&fx("anim/sequence.heic")), Some(10));
    }

    #[test]
    fn failures_name_the_tool_once() {
        let p = Path::new("/usr/bin/heif-enc");
        let loader = "/usr/bin/heif-enc: error while loading shared libraries: libpng16.so.16: cannot open";
        assert_eq!(failure(p, loader), loader);
        assert_eq!(failure(p, "exit status: 1"), "/usr/bin/heif-enc: exit status: 1");
    }

    #[test]
    fn missing_messages_name_every_missing_piece() {
        let none = Tools::default();
        assert!(none.unavailable(false).unwrap().contains("not installed"));
        let p = Some(PathBuf::from("/x"));
        // Ubuntu with libheif-examples only (AV1 plugins): neither HEVC encoder nor decoder
        let bare = Tools { enc: p.clone(), dec: p.clone(), info: p.clone(), ..Default::default() };
        let m = bare.unavailable(true).unwrap();
        assert!(m.contains("x265") && m.contains("libde265") && m.contains(DOCS_URL), "{m}");
        assert!(!bare.unavailable(false).unwrap().contains("x265"));
        // Alpine libheif-tools: reads, cannot write
        let dec_only = Tools { hevc_decoder: Some("libde265".into()), ..bare.clone() };
        assert_eq!(dec_only.unavailable(false), None);
        let m = dec_only.unavailable(true).unwrap();
        assert!(m.contains("x265") && !m.contains("libde265"), "{m}");
        // x265 without libde265: results could not be verified, so writing is unavailable too
        let enc_only = Tools { hevc_encoder: Some("x265".into()), ..bare.clone() };
        assert!(enc_only.unavailable(true).unwrap().contains("libde265"));
        let all = Tools { hevc_encoder: Some("x265".into()), hevc_decoder: Some("libde265".into()), ..bare.clone() };
        assert_eq!(all.unavailable(true), None);
        let broken = Tools { broken: Some("heif-enc: libtiff.so.6: cannot open".into()), ..all };
        assert!(broken.unavailable(false).unwrap().contains("do not run"));
    }

    /// The tool-based paths themselves; skipped (with a message) where libheif's tools or HEVC plugins are absent.
    #[test]
    fn roundtrip_with_the_installed_tools() {
        if let Some(why) = tools().unavailable(true) {
            eprintln!("skipping heic_tools roundtrip: {why}");
            return;
        }
        let d = decode(&fx("modern/photo.heic")).unwrap();
        assert_eq!((d.img.w, d.img.h), (1200, 800));
        for depth in [8, 10] {
            let (b, name) = encode(&Pixels::Rgba8(&d.img), 50, depth, None, &Carried::default()).unwrap();
            assert_eq!(bit_depth(&b), Some(depth), "{name}");
            assert!(name.starts_with("libheif-") && name.ends_with("-10bit") == (depth == 10), "{name}");
            let back = decode(&b).unwrap();
            assert_eq!((back.img.w, back.img.h), (1200, 800));
        }
        assert_eq!(frame_count(&fx("modern/photo.heic")), 1);
        assert!(frame_count(&fx("anim/sequence.heic")) > 1);
    }
}
