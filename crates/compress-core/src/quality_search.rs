//! Perceptual quality search: find, per image, the lowest encoder quality whose SSIMULACRA2 score
//! (fast-ssim2) against the source pixels still reaches `target_quality`.
//!
//! The score is monotone in the encoder quality, so the search is a bracketed secant/regula-falsi
//! over integer qualities. Each probe is one encode, one decode and one SSIMULACRA2 compare against a
//! precomputed reference. For large images the probes run on a mosaic of native-resolution tiles
//! (downscaled copies were tried first and hide artefacts by a quality-dependent amount); the
//! winning quality is then confirmed on the full image and nudged up if it falls short.
use crate::convert::{self, Fmt};
use crate::events::{Contest, Entry};
use crate::options::{JpegEncoder, Options, Subsampling};
use crate::pixels::{over, CResult, Decoded, Rgba};
use butteraugli::{ButteraugliParams, ButteraugliReference};
use fast_ssim2::{compute_ssimulacra2_with_config, PixelDescriptor, PixelSlice, Ssimulacra2Config, Ssimulacra2Reference};

/// Images above this many pixels are searched on a tile mosaic instead of in full.
pub(crate) const PROXY_ABOVE: u64 = 2_500_000;
/// Tile edge (multiple of 64 so tiles keep the JPEG/AV1/WebP block grid) and mosaic grid.
const TILE: u32 = 448;
const GRID: u32 = 3;
/// JPEG with automatic chroma (measured, scripts/jpeg_encoder_report.py): below this target 4:2:0 is nearly always the
/// smaller way to reach it, so it is searched first and 4:4:4 only when 4:2:0 struggles (`struggles_from`). From this
/// target up it depends on the image, so both are searched: 4:4:4 first, because it is sure to get there.
const BOTH_CHROMA_TARGET: f64 = 80.0;
/// A closer picture may win over a smaller file, but not if it is more than this many times the size (`prefer_second`).
const MAX_EXTRA_SIZE: f64 = 1.1;

/// The quality from which 4:2:0 needing it means the detail is in the colour. The two encoders' scales differ.
fn struggles_from(e: JpegEncoder) -> u8 {
    match e {
        JpegEncoder::Jpegli | JpegEncoder::Auto => 80,
        JpegEncoder::Mozjpeg => 85,
    }
}

/// (min, max, default start, typical SSIM2 points per quality step)
fn range(f: Fmt) -> Option<(u8, u8, u8, f64)> {
    Some(match f {
        Fmt::Jpeg => (10, 99, 85, 0.7),
        Fmt::Webp => (10, 99, 80, 0.7),
        Fmt::Avif => (10, 95, 60, 0.7),
        Fmt::Jxl => (10, 99, 80, 0.7),
        _ => return None,
    })
}

/// Where a JPEG search starts: the middle quality that reached `target` over 153 images (both encoders and chroma sizes land
/// close together). Starting there instead of at one fixed quality saves 14 to 30% of the encodes.
fn jpeg_start(target: f64) -> u8 {
    let (t0, q0, t1, q1) = if target < 70.0 { (50.0, 28.0, 70.0, 68.0) } else { (70.0, 68.0, 88.0, 94.0) };
    (q0 + (target - t0) * (q1 - q0) / (t1 - t0)).round().clamp(10.0, 97.0) as u8
}

pub fn supports(f: Fmt) -> bool {
    range(f).is_some()
}

/// Composite onto mid grey (as scripts/bench.py does) and drop alpha. Damage to alpha shows up as a colour change.
fn flatten_grey(im: &Rgba) -> Vec<u8> {
    let mut v = Vec::with_capacity(im.px.len() / 4 * 3);
    im.px.chunks_exact(4).for_each(|p| v.extend(over(p, 128)));
    v
}

/// The picture a result in format `f` can be compared with. JPEG has no alpha, so there the original is put on the
/// backdrop it is encoded on: against any other, the transparent parts never match, whatever the quality.
fn as_encoded(im: &Rgba, f: Fmt) -> Option<Rgba> {
    (f == Fmt::Jpeg && im.has_alpha()).then(|| im.flattened(convert::NO_ALPHA_BACKDROP))
}

struct Scorer {
    reference: Reference,
    dims: (u32, u32),
}

enum Reference {
    /// Everything about the original worked out once: fast for many probes, but about 50 bytes per pixel, held throughout.
    Whole(Box<Ssimulacra2Reference>),
    /// Only the original's flattened pixels: a little slower per score, but about a quarter less memory at the peak.
    Pixels(Vec<u8>),
}

fn slice(rgb: &[u8], w: u32, h: u32) -> CResult<PixelSlice<'_>> {
    PixelSlice::new(rgb, w, h, w as usize * 3, PixelDescriptor::RGB8_SRGB).map_err(|e| format!("ssim2: {e:?}"))
}

impl Scorer {
    fn new(src: &Rgba) -> CResult<Scorer> {
        let rgb = flatten_grey(src);
        let reference = Ssimulacra2Reference::new(&slice(&rgb, src.w, src.h)?).map_err(|e| format!("ssim2: {e:?}"))?;
        Ok(Scorer { reference: Reference::Whole(Box::new(reference)), dims: (src.w, src.h) })
    }

    /// For the one to three full-size checks of a big image. The strip code works on one colour channel at a time, which
    /// saves the memory. It gets the whole image as one strip: real strips are leaner still, but were measured to score a
    /// 24 MP photo up to 1 point too high.
    fn lean(src: &Rgba) -> Scorer {
        Scorer { reference: Reference::Pixels(flatten_grey(src)), dims: (src.w, src.h) }
    }

    fn score(&self, cand: &Rgba) -> CResult<f64> {
        if (cand.w, cand.h) != self.dims {
            return Err("quality search: decoded size differs from source".into());
        }
        let rgb = flatten_grey(cand);
        let cand = slice(&rgb, cand.w, cand.h)?;
        match &self.reference {
            Reference::Whole(r) => r.compare(&cand),
            Reference::Pixels(src) => compute_ssimulacra2_with_config(&slice(src, self.dims.0, self.dims.1)?, &cand, &Ssimulacra2Config::strips(self.dims.1 as usize)),
        }
        .map_err(|e| format!("ssim2: {e:?}"))
    }
}

/// SSIMULACRA2 of `cand` against `src`: 100 means identical; about 90 is hard to tell apart even up close,
/// 70 shows small differences on close inspection, 50 and below is clearly different.
pub fn score_pair(src: &Rgba, cand: &Rgba) -> CResult<f64> {
    if (src.w, src.h) != (cand.w, cand.h) {
        return Err(format!("the images are different sizes ({}×{} and {}×{})", src.w, src.h, cand.w, cand.h));
    }
    Scorer::new(src)?.score(cand)
}

/// Butteraugli distance (libjxl's 3-norm) of `cand` from `src`: 0 means identical, lower is closer. A second opinion next
/// to SSIMULACRA2: it helps choose between encoders, but is never the search's target.
pub fn butteraugli(src: &Rgba, cand: &Rgba) -> CResult<f64> {
    if (src.w, src.h) != (cand.w, cand.h) {
        return Err("butteraugli: the images are different sizes".into());
    }
    butteraugli_from(&butteraugli_reference(src)?, cand)
}

/// The original's half of the work, to compare several results with it.
fn butteraugli_reference(src: &Rgba) -> CResult<ButteraugliReference> {
    ButteraugliReference::new(&flatten_grey(src), src.w as usize, src.h as usize, ButteraugliParams::default()).map_err(|e| format!("butteraugli: {e}"))
}

fn butteraugli_from(reference: &ButteraugliReference, cand: &Rgba) -> CResult<f64> {
    Ok(reference.compare(&flatten_grey(cand)).map_err(|e| format!("butteraugli: {e}"))?.pnorm_3)
}

/// How close one image looks to another, by both measures.
pub struct Similarity {
    /// SSIMULACRA2, see `score_pair`.
    pub score: f64,
    pub butteraugli: f64,
}

/// Decodes two image files (EXIF orientation applied) and scores the second against the first.
pub fn score_files(src: &std::path::Path, cand: &std::path::Path) -> CResult<Similarity> {
    let load = |p: &std::path::Path| -> CResult<(Rgba, Fmt)> {
        let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        let fmt = convert::Fmt::from_ext(&ext).ok_or_else(|| format!("{}: not a supported image", p.display()))?;
        let data = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
        Ok((convert::decode_any(&data, fmt).map_err(|e| format!("{}: {e}", p.display()))?.img, fmt))
    };
    let ((src, _), (cand, fmt)) = (load(src)?, load(cand)?);
    let src = as_encoded(&src, fmt).unwrap_or(src);
    Ok(Similarity { score: score_pair(&src, &cand)?, butteraugli: butteraugli(&src, &cand)? })
}

fn is_big(d: &Decoded) -> bool {
    d.img.w as u64 * d.img.h as u64 > PROXY_ABOVE
}

/// GRID x GRID native-resolution tiles sampled across the image, stitched into one small image.
fn mosaic(im: &Rgba) -> Rgba {
    let tw = TILE.min(im.w);
    let th = TILE.min(im.h);
    let (mw, mh) = (tw * GRID, th * GRID);
    let mut px = vec![0u8; (mw * mh * 4) as usize];
    for gy in 0..GRID {
        for gx in 0..GRID {
            // tile centres at 1/6, 3/6, 5/6 of the image, origin snapped down to a multiple of 64
            let cx = im.w as u64 * (2 * gx as u64 + 1) / (2 * GRID as u64);
            let cy = im.h as u64 * (2 * gy as u64 + 1) / (2 * GRID as u64);
            let ox = ((cx.saturating_sub(tw as u64 / 2)) as u32 / 64 * 64).min(im.w - tw);
            let oy = ((cy.saturating_sub(th as u64 / 2)) as u32 / 64 * 64).min(im.h - th);
            for row in 0..th {
                let s = (((oy + row) * im.w + ox) * 4) as usize;
                let d = (((gy * th + row) * mw + gx * tw) * 4) as usize;
                px[d..d + (tw * 4) as usize].copy_from_slice(&im.px[s..s + (tw * 4) as usize]);
            }
        }
    }
    Rgba { w: mw, h: mh, px }
}

struct Probe {
    q: u8,
    bytes: Vec<u8>,
    name: String,
    score: f64,
    /// JPEG's chroma as asked for; `find_chroma` never leaves it on automatic.
    subsampling: Subsampling,
}

fn debug() -> bool {
    std::env::var_os("IMGCOMPRESS_QS_DEBUG").is_some()
}

fn with_quality(o: &Options, f: Fmt, q: u8) -> Options {
    let mut o2 = o.clone();
    o2.target_quality = None;
    match f {
        Fmt::Jpeg => o2.jpeg_quality = Some(q),
        Fmt::Webp => o2.webp_quality = Some(q),
        Fmt::Avif => o2.avif_quality = q,
        Fmt::Jxl => o2.jxl_quality = Some(q),
        _ => {}
    }
    o2
}

fn probe(d: &Decoded, f: Fmt, o: &Options, scorer: &Scorer, q: u8) -> CResult<Probe> {
    let o = with_quality(o, f, q);
    let (bytes, name) = convert::encode_fixed(d, f, &o, &|_| {})?;
    let dec = convert::decode_any(&bytes, f)?;
    let score = scorer.score(&dec.img)?;
    if debug() {
        eprintln!("  qs {:?} q={q} {}x{} bytes={} score={score:.2}", f, d.img.w, d.img.h, bytes.len());
    }
    Ok(Probe { q, bytes, name, score, subsampling: o.jpeg_subsampling })
}

/// Bracketed secant search on `d`. Returns every probe plus the slope (SSIM2 points per quality step).
fn search(d: &Decoded, f: Fmt, o: &Options, target: f64, tol: f64, budget: usize, start: Option<u8>) -> CResult<(Vec<Probe>, f64)> {
    let (qmin, qmax, qstart, slope0) = range(f).expect("supported");
    let qstart = if f == Fmt::Jpeg { jpeg_start(target) } else { qstart };
    let scorer = Scorer::new(&d.img)?;
    let mut probes: Vec<Probe> = Vec::new();
    // aim for the middle of [target, target + tol]
    let aim = target + tol * 0.5;
    let mut lo: Option<(u8, f64)> = None; // highest quality known to miss the target
    let mut hi: Option<(u8, f64)> = None; // lowest quality known to reach it
    let mut q = start.unwrap_or(qstart).clamp(qmin, qmax);
    let mut slope = slope0;
    for _ in 0..budget {
        if probes.iter().any(|p| p.q == q) {
            break;
        }
        let p = probe(d, f, o, &scorer, q)?;
        let s = p.score;
        probes.push(p);
        if s >= target {
            if hi.is_none_or(|(hq, _)| q < hq) {
                hi = Some((q, s));
            }
            if s <= target + tol {
                break;
            }
        } else if lo.is_none_or(|(lq, _)| q > lq) {
            lo = Some((q, s));
        }
        if let (Some((lq, ls)), Some((hq, hs))) = (lo, hi) {
            if hq - lq <= 1 {
                break;
            }
            let sl = (hs - ls) / (hq - lq) as f64;
            if sl > 0.05 {
                slope = sl;
            }
            let est = lq as f64 + (aim - ls) / slope;
            q = (est.round() as i64).clamp(lq as i64 + 1, hq as i64 - 1) as u8;
        } else {
            // one-sided: extrapolate with the typical slope, moving at least 1 and at most 25 steps
            let delta = (aim - s) / slope;
            let step = delta.abs().clamp(1.0, 25.0).round() as i32 * if delta >= 0.0 { 1 } else { -1 };
            let nq = (q as i32 + step).clamp(qmin as i32, qmax as i32) as u8;
            if nq == q {
                break; // pinned at a bound
            }
            q = nq;
        }
    }
    Ok((probes, slope))
}

/// Smallest passing probe, else the best-scoring one.
fn pick(probes: &[Probe], target: f64) -> Option<usize> {
    probes
        .iter()
        .enumerate()
        .filter(|(_, p)| p.score >= target)
        .min_by_key(|(_, p)| p.bytes.len())
        .map(|(i, _)| i)
        .or_else(|| probes.iter().enumerate().max_by(|a, b| a.1.score.total_cmp(&b.1.score)).map(|(i, _)| i))
}

/// Returns `Ok(None)` when the search does not apply (no target set, or a format without a lossy
/// quality knob), so the caller falls back to the fixed-quality encode.
pub fn try_search(d: &Decoded, f: Fmt, o: &Options, stage: &dyn Fn(&str)) -> CResult<Option<convert::Encoded>> {
    let Some(target) = o.target_quality else { return Ok(None) };
    if !supports(f) || d.img.w < 8 || d.img.h < 8 {
        return Ok(None);
    }
    stage("quality-search");
    // Once, up front, so tiles, both encoders and both measures all see the same picture.
    let flat = as_encoded(&d.img, f).map(|img| Decoded { img, icc: d.icc.clone(), exif: d.exif.clone(), xmp: d.xmp.clone() });
    let d = flat.as_ref().unwrap_or(d);
    let target = target as f64;
    let budget = o.max_encodes.max(1) as usize;
    let run = |d: &Decoded, o: &Options| {
        if f == Fmt::Jpeg && o.jpeg_subsampling == Subsampling::Auto {
            find_chroma(d, o, target, budget)
        } else {
            find(d, f, o, target, budget, None)
        }
    };
    let (win, encodes, contest) = if f == Fmt::Jpeg && o.jpeg_encoder == JpegEncoder::Auto {
        // A big image picks its encoder on sample tiles, then only the winner works on the whole image: full-size decodes
        // and scores of a 48 MP photo take gigabytes.
        let tiles = is_big(d).then(|| Decoded::new(mosaic(&d.img), None));
        let on = tiles.as_ref().unwrap_or(d);
        // Each encoder gets the full budget: a search cut short lands further above the target.
        let with = |e| Options { jpeg_encoder: e, ..o.clone() };
        let (jpegli, mozjpeg) = (with(JpegEncoder::Jpegli), with(JpegEncoder::Mozjpeg));
        // Side by side if this file has CPUs to itself. Not with rayon: a thread of its pool that waits for one search
        // takes on another file's meanwhile, and this file is held up until that is done too.
        let (a, b) = if crate::pipeline::codec_threads() > 1 {
            std::thread::scope(|s| {
                let b = s.spawn(|| run(on, &mozjpeg));
                (run(on, &jpegli), b.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
            })
        } else {
            (run(on, &jpegli), run(on, &mozjpeg))
        };
        let ((a, n), (b, m)) = (a?, b?);
        let (second, distances) = prefer_second(on, &a, &b, target)?;
        let contest = distances.map(|ba| Contest {
            sampled: tiles.is_some(),
            entries: [(&a, ba[0], JpegEncoder::Jpegli, !second), (&b, ba[1], JpegEncoder::Mozjpeg, second)].map(|(p, ba, encoder, kept)| Entry {
                encoder,
                kept,
                bytes: p.bytes.len() as u64,
                score: (p.score * 10.0).round() / 10.0,
                butteraugli: (ba * 100.0).round() / 100.0,
                quality: p.q,
                subsampling: p.subsampling,
            }),
        });
        if tiles.is_some() {
            let (win, k) = run(d, if second { &mozjpeg } else { &jpegli })?;
            (win, n + m + k, contest)
        } else {
            (if second { b } else { a }, n + m, contest)
        }
    } else {
        let (win, n) = run(d, o)?;
        (win, n, None)
    };
    stage(&format!("quality-search q={} ssim2={:.1} encodes={encodes}", win.q, win.score));
    Ok(Some((win.bytes, win.name, contest)))
}

/// Whether `new` should replace `old`: reaching the target comes first, then size, or score if neither reaches it.
fn improves(new: &Probe, old: &Probe, target: f64) -> bool {
    match (old.score >= target, new.score >= target) {
        (false, true) => true,
        (false, false) => new.score > old.score,
        (true, reached) => reached && new.bytes.len() < old.bytes.len(),
    }
}

/// Which of two encoders' results to keep. Reaching the target comes first. When both do, each file is judged by its size
/// times its distance from the original, by SSIMULACRA2 and Butteraugli with equal say (their geometric mean). Near any one
/// quality, 1% less distance costs about 1% more bytes by either measure, so this compares sizes as if at equal quality.
/// Also returns both Butteraugli distances, which are worth showing even where they do not decide.
fn prefer_second(d: &Decoded, a: &Probe, b: &Probe, target: f64) -> CResult<(bool, Option<[f64; 2]>)> {
    let distances = butteraugli_reference(&d.img).and_then(|r| {
        let distance = |p: &Probe| butteraugli_from(&r, &convert::decode_any(&p.bytes, Fmt::Jpeg)?.img);
        Ok([distance(a)?, distance(b)?])
    });
    let (x, y) = (a.bytes.len() as f64, b.bytes.len() as f64);
    if a.score < target || b.score < target || x.max(y) > MAX_EXTRA_SIZE * x.min(y) {
        return Ok((improves(b, a, target), distances.ok()));
    }
    let distances = distances?;
    let cost = |p: &Probe, ba: f64| p.bytes.len() as f64 * ((100.0 - p.score).max(0.01) * ba.max(0.001)).sqrt();
    Ok((cost(b, distances[1]) < cost(a, distances[0]), Some(distances)))
}

/// JPEG with automatic chroma: the smaller of 4:4:4 and 4:2:0 that reaches the target. The fixed-quality rule
/// (`jpeg_pipeline::subsampling`) switches at one quality, and a switch in mid-search overshoots the target.
fn find_chroma(d: &Decoded, o: &Options, target: f64, budget: usize) -> CResult<(Probe, usize)> {
    let run = |s, budget, start| find(d, Fmt::Jpeg, &Options { jpeg_subsampling: s, ..o.clone() }, target, budget, start);
    let both = target >= BOTH_CHROMA_TARGET;
    let (one, two) = if both { (Subsampling::S444, Subsampling::S420) } else { (Subsampling::S420, Subsampling::S444) };
    let (first, used) = run(one, budget, None)?;
    let missed = first.score < target;
    // Stay within the encode budget, unless the first chroma cannot reach the target at all.
    let left = if missed { budget } else { budget.saturating_sub(used) };
    if left == 0 || !(missed || both || first.q >= struggles_from(o.jpeg_encoder)) {
        return Ok((first, used));
    }
    let start = (!missed).then_some(first.q);
    let (second, more) = run(two, left, start)?;
    Ok((if improves(&second, &first, target) { second } else { first }, used + more))
}

/// One search over the quality with everything else fixed: the winning full-image encode and how many encodes it took.
fn find(d: &Decoded, f: Fmt, o: &Options, target: f64, budget: usize, start: Option<u8>) -> CResult<(Probe, usize)> {
    let (_, qmax, _, _) = range(f).expect("supported");
    let tol = (o.target_tolerance as f64).max(0.0);
    let big = is_big(d);

    let (mut probes, slope) = if big {
        let proxy = Decoded::new(mosaic(&d.img), None);
        search(&proxy, f, o, target, tol, budget, start)?
    } else {
        search(d, f, o, target, tol, budget, start)?
    };
    let Some(bi) = pick(&probes, target) else { return Err("quality search produced no candidate".into()) };
    let mut encodes = probes.len();
    let mut win = probes.swap_remove(bi);

    if big {
        // Confirm on the full image; raise quality while it falls short (at most twice).
        let scorer = Scorer::lean(&d.img);
        let mut q = win.q;
        for attempt in 0..3 {
            let p = probe(d, f, o, &scorer, q)?;
            encodes += 1;
            let ok = p.score >= target;
            let miss = target + tol * 0.5 - p.score;
            win = p;
            if ok || attempt == 2 || q >= qmax {
                break;
            }
            q = (q as f64 + (miss / slope).ceil().max(1.0)).min(qmax as f64) as u8;
        }
    }
    Ok((win, encodes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synth(w: u32, h: u32) -> Rgba {
        let mut px = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let n = ((x * 7919 + y * 104729) % 31) as u8;
                px.extend_from_slice(&[(x * 255 / w) as u8 ^ n, (y * 255 / h) as u8, ((x + y) % 64 * 4) as u8, 255]);
            }
        }
        Rgba { w, h, px }
    }

    #[test]
    fn search_meets_target_and_beats_fixed() {
        let d = Decoded::new(synth(256, 256), None);
        let mut o = Options::default();
        o.target_quality = Some(70.0);
        o.max_encodes = 8;
        let (b, ..) = try_search(&d, Fmt::Jpeg, &o, &|_| {}).unwrap().unwrap();
        let dec = convert::decode_any(&b, Fmt::Jpeg).unwrap();
        let s = Scorer::new(&d.img).unwrap().score(&dec.img).unwrap();
        assert!(s >= 70.0, "score {s}");
        o.target_quality = Some(50.0);
        let (b2, ..) = try_search(&d, Fmt::Jpeg, &o, &|_| {}).unwrap().unwrap();
        assert!(b2.len() <= b.len());
    }

    #[test]
    fn no_target_means_no_search() {
        let d = Decoded::new(synth(64, 64), None);
        assert!(try_search(&d, Fmt::Jpeg, &Options::default(), &|_| {}).unwrap().is_none());
        let mut o = Options::default();
        o.target_quality = Some(70.0);
        assert!(try_search(&d, Fmt::Png, &o, &|_| {}).unwrap().is_none(), "png has no quality knob");
    }

    #[test]
    fn webp_search_runs() {
        let d = Decoded::new(synth(128, 96), None);
        let mut o = Options::default();
        o.target_quality = Some(60.0);
        let (b, ..) = try_search(&d, Fmt::Webp, &o, &|_| {}).unwrap().unwrap();
        assert!(convert::decode_any(&b, Fmt::Webp).is_ok());
    }

    #[test]
    fn large_image_uses_mosaic_and_confirms_full() {
        let d = Decoded::new(synth(1920, 1400), None); // 2.7 MP > PROXY_ABOVE
        let m = mosaic(&d.img);
        assert_eq!((m.w, m.h), (TILE * GRID, TILE * GRID));
        let mut o = Options::default();
        o.target_quality = Some(70.0);
        let (b, ..) = try_search(&d, Fmt::Jpeg, &o, &|_| {}).unwrap().unwrap();
        let dec = convert::decode_any(&b, Fmt::Jpeg).unwrap();
        let s = Scorer::new(&d.img).unwrap().score(&dec.img).unwrap();
        assert!(s >= 70.0, "full-res score {s}");
    }

    #[test]
    fn the_lean_score_matches_the_usual_one() {
        let d = Decoded::new(synth(900, 1700), None);
        for q in [20, 60, 90] {
            let (b, _) = convert::encode_fixed(&d, Fmt::Jpeg, &with_quality(&Options::default(), Fmt::Jpeg, q), &|_| {}).unwrap();
            let cand = convert::decode_any(&b, Fmt::Jpeg).unwrap().img;
            let (whole, lean) = (score_pair(&d.img, &cand).unwrap(), Scorer::lean(&d.img).score(&cand).unwrap());
            assert!((whole - lean).abs() < 1e-6, "q{q}: {whole} {lean}");
        }
    }

    #[test]
    fn score_pair_identical_and_mismatched() {
        let px: Vec<u8> = (0..64 * 64).flat_map(|i| [(i % 251) as u8, (i * 7 % 256) as u8, (i / 64 * 4) as u8, 255]).collect();
        let a = Rgba { w: 64, h: 64, px };
        assert!(score_pair(&a, &a.clone()).unwrap() > 99.0);
        let b = Rgba { w: 32, h: 64, px: a.px[..32 * 64 * 4].to_vec() };
        assert!(score_pair(&a, &b).unwrap_err().contains("different sizes"));
    }

    #[test]
    fn auto_encoder_keeps_one_of_both() {
        let px = (0..128u32 * 128).flat_map(|i| { let (x, y) = (i % 128, i / 128); [(x * 2) as u8, (y * 2) as u8, ((x * y) % 256) as u8, 255] }).collect();
        let d = Decoded::new(Rgba { w: 128, h: 128, px }, None);
        for target in [50.0, 88.0] {
            let run = |e| try_search(&d, Fmt::Jpeg, &Options { target_quality: Some(target), jpeg_encoder: e, ..Default::default() }, &|_| {}).unwrap().unwrap();
            let (a, b, auto) = (run(JpegEncoder::Jpegli), run(JpegEncoder::Mozjpeg), run(JpegEncoder::Auto));
            assert!(auto.0 == a.0 || auto.0 == b.0);
            assert!(auto.0.len() as f64 <= a.0.len().min(b.0.len()) as f64 * MAX_EXTRA_SIZE);
        }
    }

    #[test]
    fn a_closer_picture_beats_a_slightly_smaller_file() {
        let px: Vec<u8> = (0..64u32 * 64).flat_map(|i| { let (x, y) = (i % 64, i / 64); [(x * 4) as u8, (y * 4) as u8, ((x * y) % 256) as u8, 255] }).collect();
        let d = Decoded::new(Rgba { w: 64, h: 64, px }, None);
        let at = |q, pad: usize| {
            let (mut bytes, name) = convert::encode_fixed(&d, Fmt::Jpeg, &Options { jpeg_quality: Some(q), ..Default::default() }, &|_| {}).unwrap();
            bytes.resize(pad, 0); // sizes are set by hand; decoders ignore what follows the image
            Probe { q, bytes, name, score: 80.0, subsampling: Subsampling::S420 }
        };
        let (rough, fine) = (at(30, 20_000), at(95, 21_000));
        assert!(prefer_second(&d, &rough, &fine, 70.0).unwrap().0, "5% larger but much closer wins");
        assert!(!prefer_second(&d, &rough, &at(95, 23_000), 70.0).unwrap().0, "15% larger does not");
        assert_eq!(butteraugli(&d.img, &d.img).unwrap(), 0.0);
    }

    /// Fine red and blue stripes: 4:2:0 averages them away, so only 4:4:4 can reach the target.
    #[test]
    fn auto_chroma_falls_back_to_full_when_colour_carries_the_detail() {
        let px = (0..256u32 * 256).flat_map(|i| if (i % 256) % 2 == 0 { [220, 30, 30, 255] } else { [30, 30, 220, 255] }).collect();
        let d = Decoded::new(Rgba { w: 256, h: 256, px }, None);
        let run = |s| {
            let o = Options { target_quality: Some(70.0), jpeg_subsampling: s, ..Default::default() };
            let (b, ..) = try_search(&d, Fmt::Jpeg, &o, &|_| {}).unwrap().unwrap();
            Scorer::new(&d.img).unwrap().score(&convert::decode_any(&b, Fmt::Jpeg).unwrap().img).unwrap()
        };
        assert!(run(Subsampling::S420) < 70.0, "the image must defeat 4:2:0 for this test to mean anything");
        assert!(run(Subsampling::Auto) >= 70.0);
    }

    /// JPEG puts transparency on white. Scored on any other backdrop, no quality is ever good enough.
    #[test]
    fn transparent_source_reaches_the_target_as_jpeg() {
        let clear = |w, h| {
            let mut im = synth(w, h);
            // left third transparent, then a soft edge
            im.px.chunks_exact_mut(4).enumerate().for_each(|(i, p)| p[3] = ((i as u32 % w) as i32 - w as i32 / 3).clamp(0, 255) as u8);
            Decoded::new(im, None)
        };
        // the second is over PROXY_ABOVE, so it goes through the tiles
        for d in [clear(256, 256), clear(1920, 1400)] {
            for jpeg_encoder in [JpegEncoder::Jpegli, JpegEncoder::Auto] {
                let o = Options { target_quality: Some(70.0), jpeg_encoder, ..Default::default() };
                let (b, ..) = try_search(&d, Fmt::Jpeg, &o, &|_| {}).unwrap().unwrap();
                let (best, _) = convert::encode_fixed(&d, Fmt::Jpeg, &with_quality(&o, Fmt::Jpeg, 99), &|_| {}).unwrap();
                assert!(b.len() < best.len() / 2, "ran to the top quality: {} of {} bytes", b.len(), best.len());
                let dir = tempfile::tempdir().unwrap();
                let (src, out) = (dir.path().join("a.png"), dir.path().join("a.jpg"));
                image::save_buffer(&src, &d.img.px, d.img.w, d.img.h, image::ColorType::Rgba8).unwrap();
                std::fs::write(&out, &b).unwrap();
                let s = score_files(&src, &out).unwrap();
                assert!(s.score >= 69.9 && s.butteraugli < 5.0, "score {} butteraugli {}", s.score, s.butteraugli);
            }
        }
    }

    /// Formats that keep alpha are still scored with it: losing it must cost points.
    #[test]
    fn damage_to_alpha_lowers_the_score() {
        let mut a = synth(128, 128);
        a.px.chunks_exact_mut(4).enumerate().for_each(|(i, p)| p[3] = if i % 128 < 64 { 0 } else { 255 });
        assert!(score_pair(&a, &a.flattened(convert::NO_ALPHA_BACKDROP)).unwrap() < 50.0);
        assert!(as_encoded(&a, Fmt::Webp).is_none() && as_encoded(&synth(16, 16), Fmt::Jpeg).is_none());
    }
}
