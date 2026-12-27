use crate::convert::{self, Conv, Fmt};
use crate::discover::{discover, ext_of};
use crate::events::{Contest, JobEvent};
use crate::options::{Options, Originals, ReplaceIf};
use crate::outputs::{self, Plan};
use crate::png_codec;
use crate::queue;
use crate::undo::{self, Undo};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::cell::RefCell;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

pub struct Outcome {
    pub processed: usize,
    pub skipped: usize,
    pub failed: usize,
}

enum Res {
    Done { output: PathBuf, in_b: u64, out_b: u64, encoder: String, trace: Vec<(String, u64)>, undo: Option<Undo>, note: Option<String>, contest: Option<Contest> },
    Skip(String),
}

/// Run a job. `emit` is called for every event (possibly from worker threads).
pub fn run(paths: &[PathBuf], o: &Options, cancel: &AtomicBool, emit: &(dyn Fn(JobEvent) + Sync)) -> Outcome {
    let files = discover(paths, o);
    emit(JobEvent::Queued { files: files.len() });
    let plan = Plan::build(&files, o);
    let tot = Mutex::new((0usize, 0usize, 0usize, 0u64, 0u64));
    let sharing = Arc::new(AtomicUsize::new(1));
    let mut machine = crate::machine::Machine::default();
    // A decoder that panics on a broken file: `process` meets the same file again and reports it.
    let need = |i: usize| catch_unwind(AssertUnwindSafe(|| crate::cost::estimate(&files[i], o))).unwrap_or_default();
    queue::run(files.len(), o.jobs, ncpu(), cancel, &sharing, &mut || machine.read(), &need, &|i| {
        let p = &files[i];
        SHARING.set(Some(sharing.clone()));
        emit(JobEvent::Started { path: p.clone() });
        let r = catch_unwind(AssertUnwindSafe(|| process(p, o, &plan, emit))).unwrap_or_else(|e| Err(panic_message(e)));
        let mut t = tot.lock().unwrap();
        match r {
            Ok(Res::Done { output, in_b, out_b, encoder, trace, undo, note, contest }) => {
                t.0 += 1;
                t.3 += in_b;
                t.4 += out_b;
                emit(JobEvent::Finished { path: p.clone(), output, in_bytes: in_b, out_bytes: out_b, encoder, trace, undo, note, contest });
            }
            Ok(Res::Skip(reason)) => {
                t.1 += 1;
                emit(JobEvent::Skipped { path: p.clone(), reason });
            }
            Err(error) => {
                t.2 += 1;
                emit(JobEvent::Failed { path: p.clone(), error });
            }
        }
    });
    let t = tot.into_inner().unwrap();
    emit(JobEvent::Totals { processed: t.0, skipped: t.1, failed: t.2, in_bytes: t.3, out_bytes: t.4 });
    Outcome { processed: t.0, skipped: t.1, failed: t.2 }
}

thread_local! {
    /// On a thread that is compressing a file: how many files share the CPUs right now (kept by `queue::run`).
    static SHARING: RefCell<Option<Arc<AtomicUsize>>> = const { RefCell::new(None) };
}

fn panic_message(e: Box<dyn std::any::Any + Send>) -> String {
    let why = e.downcast_ref::<String>().map(String::as_str).or_else(|| e.downcast_ref::<&str>().copied());
    format!("internal error: {}", why.unwrap_or("panic"))
}

fn ncpu() -> usize {
    std::thread::available_parallelism().map_or(4, |n| n.get())
}

/// Threads for each codec instance when `files` files run at once: the CPUs split among them. Codec pools of ncpu
/// threads per file oversubscribe a batch, which costs 10-20% on SMT x86; a lone file still gets every CPU.
fn codec_budget(ncpu: usize, files: usize) -> usize {
    (ncpu / files.max(1)).max(1)
}

/// The threads a codec (libaom/dav1d, libjxl) started on this thread may use: the running file's share inside `run`, which
/// grows as other files finish, and all CPUs elsewhere.
pub(crate) fn codec_threads() -> usize {
    let files = SHARING.with_borrow(|s| s.as_ref().map_or(1, |n| n.load(Ordering::Relaxed)));
    codec_budget(ncpu(), files)
}

fn process(p: &Path, o: &Options, plan: &Plan, emit: &(dyn Fn(JobEvent) + Sync)) -> Result<Res, String> {
    // the output name is taken and `overwrite = skip`: decided before any work is done
    if let Some(Err(reason)) = plan.get(p).map(|e| &e.dest) {
        return Ok(Res::Skip(reason.clone()));
    }
    let data = fs::read(p).map_err(|e| e.to_string())?;
    let in_b = data.len() as u64;
    if in_b == 0 {
        return Ok(Res::Skip("empty file".into()));
    }
    if in_b < o.min_size {
        return Ok(Res::Skip("below min size".into()));
    }
    let ext = ext_of(p).unwrap_or_default();
    let stage = |s: &str| emit(JobEvent::Stage { path: p.to_path_buf(), stage: s.into() });
    let mut trace = vec![("original".to_string(), in_b)];
    let src_fmt = Fmt::from_ext(&ext);
    // --anim-to webp|avif also moves a still GIF to that format; animated inputs are routed by `anim::route` below
    let gif_still_to = match (src_fmt, o.anim_to) {
        (Some(Fmt::Gif), crate::options::AnimTo::Webp) => Some(Fmt::Webp),
        (Some(Fmt::Gif), crate::options::AnimTo::Avif) => Some(Fmt::Avif),
        _ => None,
    };
    let target = Fmt::from_format(o.format).or(gif_still_to).or(src_fmt);
    let converting = match (src_fmt, target) {
        (Some(s), Some(t)) => s != t || !matches!(s, Fmt::Jpeg | Fmt::Png | Fmt::Gif) || crate::extras::pixel_changes_requested(&data, s, o),
        _ => false,
    };
    let mut out_ext = ext.clone();
    // Animated inputs must never reach a still decoder/encoder (they would silently keep frame 1).
    let frames_in = src_fmt.map_or(1, |f| crate::anim::frame_count(&data, f));
    let mut animated_native = false;
    let mut anim = None;
    let mut contest = None;
    if frames_in > 1 {
        match crate::anim::route(&data, src_fmt.unwrap(), o, &stage)? {
            crate::anim::Route::Skip(r) => return Ok(Res::Skip(r)),
            crate::anim::Route::Native => animated_native = true,
            crate::anim::Route::Encoded { bytes, ext, encoder } => anim = Some((bytes, ext, encoder)),
        }
    }
    let converting = converting && !animated_native;
    let (bytes, encoder) = if let Some((b, ext, name)) = anim {
        out_ext = ext.into();
        trace.push((name.clone(), b.len() as u64));
        (b, name)
    } else if converting {
        let (s, t) = (src_fmt.unwrap(), target.unwrap());
        if matches!(s, Fmt::Tiff) && s == t {
            return Ok(Res::Skip("unsupported format: .tiff (no recompression)".into()));
        }
        if s != t {
            out_ext = t.ext().to_string();
        }
        // HEIC through libheif's tools (Linux): a HEIC input that cannot be handled is skipped with the reason;
        // writing HEIC from another format without them fails (the CLI reports that once, before the run)
        if s == Fmt::Heic || t == Fmt::Heic {
            if let Some(why) = convert::heic_unavailable(t == Fmt::Heic) {
                return if s == Fmt::Heic { Ok(Res::Skip(why)) } else { Err(why) };
            }
        }
        match convert::convert(&data, s, t, o, &stage)? {
            Conv::Done(b, n, c) => {
                contest = c;
                trace.push((n.clone(), b.len() as u64));
                (b, n)
            }
            Conv::Skip(r) => return Ok(Res::Skip(r)),
        }
    } else {
        match ext.as_str() {
        "png" => {
            let mut best: Option<(Vec<u8>, &str)> = None;
            // quantizing re-encodes pixels as a single still: never for an APNG
            if let Some(q) = o.png_quantize.filter(|_| frames_in <= 1) {
                stage("quantize");
                if let Some(b) = png_codec::quantize_then_optimize(&data, o, q).map_err(|e| e.to_string())? {
                    trace.push(("imagequant+oxipng".into(), b.len() as u64));
                    best = Some((b, "imagequant+oxipng"));
                }
            }
            if best.is_none() {
                stage("optimize");
                let b = png_codec::optimize_lossless(&data, o).map_err(|e| e.to_string())?;
                trace.push(("oxipng".into(), b.len() as u64));
                best = Some((b, "oxipng"));
            }
            let (b, n) = best.unwrap();
            (b, n.to_string())
        }
        "jpg" | "jpeg" => {
            let tail = data.iter().rposition(|&b| b != 0).map(|i| &data[..=i]).unwrap_or(&[]);
            if !tail.ends_with(&[0xFF, 0xD9]) {
                return Err("corrupt input: truncated JPEG (no EOI marker)".into());
            }
            image::load_from_memory_with_format(&data, image::ImageFormat::Jpeg).map_err(|e| format!("corrupt input: {e}"))?;
            let (b, n) = crate::jpeg_pipeline::process(&data, o, &stage)?;
            trace.push((n.clone(), b.len() as u64));
            (b, n)
        }
        "gif" => {
            stage("gifsicle");
            match crate::gif_codec::optimize(&data, o)? {
                Some(b) => {
                    trace.push(("gifsicle".into(), b.len() as u64));
                    (b, "gifsicle".to_string())
                }
                None => return Err("gifsicle helper not found".into()),
            }
        }
        "svg" | "svgz" => {
            // same-format only: --format does not apply to vector input
            stage("svg");
            match crate::svg_codec::optimize(&data, ext == "svgz", o)? {
                crate::svg_codec::Svg::Done(b, n) => {
                    trace.push((n.clone(), b.len() as u64));
                    (b, n)
                }
                crate::svg_codec::Svg::Skip(r) => return Ok(Res::Skip(r)),
            }
        }
        other => return Ok(Res::Skip(format!("unsupported format: .{other}"))),
        }
    };
    let reencoded = converting || o.jpeg_quality.is_some();
    let encoded = bytes.len() as u64;
    let bytes = crate::extras::finalize(&data, bytes, src_fmt, &out_ext, o, reencoded);
    if let Some(c) = contest.as_mut().filter(|c| !c.sampled) {
        // The metadata just added (or dropped) is the same for either file, and part of its size.
        c.entries.iter_mut().for_each(|e| e.bytes = (e.bytes + bytes.len() as u64).saturating_sub(encoded));
    }
    let format_changed = Fmt::from_ext(&out_ext) != src_fmt;
    if !size_ok(o.replace_if, bytes.len() as u64, in_b, format_changed) {
        return Ok(Res::Skip("not smaller".into()));
    }
    if o.dry_run {
        return Ok(Res::Skip("dry run".into()));
    }
    // verify the candidate decodes before touching the original
    match Fmt::from_ext(&out_ext) {
        // an animated input must come out with all its frames (animated WebP also needs WebPAnimDecoder, not WebPDecodeRGBA)
        Some(f) if frames_in > 1 => crate::anim::verify(&bytes, f, frames_in)?,
        Some(f @ (Fmt::Webp | Fmt::Avif | Fmt::Jxl | Fmt::Heic)) => {
            convert::decode_any(&bytes, f).map_err(|e| format!("output failed verification: {e}"))?;
        }
        // svg/svgz: the codec's render guard already parsed and rasterised the result
        None if matches!(out_ext.as_str(), "svg" | "svgz") => {}
        _ => {
            image::load_from_memory(&bytes).map_err(|e| format!("output failed verification: {e}"))?;
        }
    }
    let (out_path, undo) = commit(p, &bytes, o, &out_ext, plan)?;
    // the palette was asked for but could not reach its quality floor (photos): the PNG is lossless instead
    let note = (o.png_quantize.is_some() && out_ext == "png" && encoder == "oxipng" && frames_in <= 1).then(|| PNG_NO_PALETTE.to_string());
    Ok(Res::Done { output: out_path, in_b, out_b: bytes.len() as u64, encoder, trace, undo, note, contest })
}

/// Note on a PNG that was written lossless because a colour palette would have changed it visibly.
pub const PNG_NO_PALETTE: &str = "no colour palette: it would visibly change this image, so the PNG is lossless. Photos are smaller as JPEG, WebP or JPEG XL";

/// The `replace-if` size guard: may a result of `out_b` bytes made from `in_b` bytes be kept?
fn size_ok(r: ReplaceIf, out_b: u64, in_b: u64, format_changed: bool) -> bool {
    match r {
        ReplaceIf::Always => true,
        ReplaceIf::SmallerOrConverted if format_changed => true,
        ReplaceIf::Smaller | ReplaceIf::SmallerOrConverted => out_b < in_b,
    }
}

fn commit(src: &Path, bytes: &[u8], o: &Options, ext: &str, plan: &Plan) -> Result<(PathBuf, Option<Undo>), String> {
    let (dest, in_place, replaces) = match plan.get(src) {
        Some(e) if e.ext.eq_ignore_ascii_case(ext) => (e.dest.clone().map_err(|r| format!("{r}; not overwriting"))?, e.own, e.replaces),
        // the plan assumed another extension (the input changed since planning): never overwrite anything
        _ => {
            let d = outputs::dest_for(src, ext, o, None);
            let own = d == src;
            (d, own, false)
        }
    };
    let dir = dest.parent().unwrap_or(Path::new(".")).to_path_buf();
    if !in_place && !matches!(o.destination.as_str(), "in-place" | "alongside") {
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    }
    // tempfile's error names the random temp path; say which folder failed instead
    let mut tmp = tempfile::Builder::new().prefix(".imgcompress-").tempfile_in(&dir).map_err(|e| folder_error(&dir, &e))?;
    tmp.write_all(bytes).map_err(|e| folder_error(&dir, &e))?;
    let src_meta = fs::metadata(src).ok();
    let mtime = src_meta.as_ref().and_then(|m| m.modified().ok());
    // tempfiles are created 0600; keep the source's permission bits so compressing a file doesn't make it private
    if let Some(m) = &src_meta {
        let _ = tmp.as_file().set_permissions(m.permissions());
    }
    // Keep what this job is about to replace or remove; if that is not possible the file is left alone.
    let mut restore = vec![];
    if let Some(bd) = &o.backup_dir {
        if in_place || replaces {
            restore.push(undo::Restore { path: dest.clone(), backup: undo::backup(bd, &dest).map_err(|e| format!("{e}; original left untouched"))? });
        }
        if !in_place && !matches!(o.originals, Originals::Keep) {
            restore.push(undo::Restore { path: src.to_path_buf(), backup: undo::backup(bd, src).map_err(|e| format!("{e}; original left untouched"))? });
        }
    }
    undo::copy_xattrs(src, tmp.path());
    if in_place && matches!(o.originals, Originals::Trash) {
        // The original goes to the Trash under its own name (so the Finder's Put Back works), then the result
        // takes the freed name.
        replace_via_trash(src, tmp, &restore, move_to_trash)?;
    } else if in_place || replaces {
        // atomic rename over the one file this job may replace
        tmp.persist(&dest).map_err(|e| e.to_string())?;
    } else {
        // atomic and refuses to replace: a file that appeared after planning is never overwritten
        undo::persist_new(tmp, &dest).map_err(|e| match e.kind() {
            std::io::ErrorKind::AlreadyExists => format!("{} appeared during the run; not overwriting", dest.display()),
            _ => e.to_string(),
        })?;
    }
    if o.preserve_dates {
        if let (Some(t), Ok(f)) = (mtime, fs::OpenOptions::new().write(true).open(&dest)) {
            let _ = f.set_modified(t);
        }
    }
    if !in_place {
        match o.originals {
            Originals::Keep => {}
            Originals::Trash => {
                if move_to_trash(src).is_err() {
                    // Leave nothing changed: take the new file back out (or put back the one it replaced)
                    // and drop the now unused backup of the original.
                    match restore.iter().find(|r| r.path == dest) {
                        Some(r) => { let _ = undo::place(&r.backup, &dest, true); }
                        None if !replaces => { let _ = fs::remove_file(&dest); }
                        None => {}
                    }
                    for r in restore.iter().filter(|r| r.path == src) {
                        let _ = fs::remove_file(&r.backup);
                        if let Some(slot) = r.backup.parent() { let _ = fs::remove_dir(slot); }
                    }
                    return Err(NO_TRASH.into());
                }
            }
            Originals::Delete => fs::remove_file(src).map_err(|e| e.to_string())?,
        }
    }
    let undo = o.backup_dir.is_some().then(|| Undo { output: dest.clone(), out_size: bytes.len() as u64, out_hash: undo::hash_bytes(bytes), restore });
    Ok((dest, undo))
}

/// The whole error when `originals = trash` cannot reach a Trash. It never falls back to keeping or deleting:
/// the file fails and the message says how to choose. The app matches the text up to " Choose" and gives its
/// own advice instead of the flags (`JobStore.appWording`), so keep that start in step with it.
pub const NO_TRASH: &str = "could not move the original to the Trash (network shares often have none), so nothing was changed. \
    Choose another option for originals: --originals keep or --originals delete, or change your default with \
    `imgcompress defaults set --originals keep`";

/// Same-name replacement with `originals = trash`: `trash` the original, then move `tmp` to its path. A hard
/// link of `src` is held beside it meanwhile, so a failed rename can put the original back under its name.
/// If the Trash refuses, nothing is changed and the unused backups in `restore` are dropped.
fn replace_via_trash(src: &Path, tmp: tempfile::NamedTempFile, restore: &[undo::Restore], trash: impl Fn(&Path) -> Result<(), String>) -> Result<(), String> {
    let dir = src.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    // best effort: some volumes have no hard links (and those rarely have a Trash either)
    let hold = tempfile::Builder::new().prefix(".imgcompress-orig-").make_in(dir, |p| fs::hard_link(src, p)).ok().map(|t| t.into_temp_path());
    if trash(src).is_err() {
        drop(hold);   // removes only the extra link; `src` is untouched
        for r in restore {
            let _ = fs::remove_file(&r.backup);
            if let Some(slot) = r.backup.parent() { let _ = fs::remove_dir(slot); }
        }
        return Err(NO_TRASH.into());
    }
    if let Err(e) = tmp.persist(src) {
        // the held link goes back under the original name (the Trash copy is then a duplicate)
        let back = hold.as_ref().is_some_and(|h| fs::rename(h, src).is_ok());
        return Err(format!("{}; {}", e.error, if back { "the original was left in place" } else { "the original is in the Trash" }));
    }
    drop(hold);
    Ok(())
}

/// Trash via NSFileManager on macOS (the default Finder/AppleScript path times out
/// when the caller isn't allowed to automate Finder).
pub(crate) fn move_to_trash(p: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        use trash::macos::{DeleteMethod, TrashContextExtMacos};
        let mut ctx = trash::TrashContext::default();
        ctx.set_delete_method(DeleteMethod::NsFileManager);
        ctx.delete(p).map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "macos"))]
    {
        trash::delete(p).map_err(|e| e.to_string())
    }
}

/// "cannot write to /some/folder: permission denied", without the internal temp file name.
fn folder_error(dir: &Path, e: &std::io::Error) -> String {
    let why = match e.kind() {
        std::io::ErrorKind::PermissionDenied => "permission denied".to_string(),
        std::io::ErrorKind::NotFound => "the folder does not exist".to_string(),
        std::io::ErrorKind::ReadOnlyFilesystem => "the volume is read-only".to_string(),
        std::io::ErrorKind::StorageFull => "the disk is full".to_string(),
        _ => match e.raw_os_error() {
            Some(n) => std::io::Error::from_raw_os_error(n).to_string(),
            None => e.kind().to_string(),
        },
    };
    format!("cannot write to {}: {why}", dir.display())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn codec_threads_follow_the_files_that_run() {
        assert_eq!(codec_budget(16, 1), 16); // a lone file (preview) gets every CPU
        assert_eq!(codec_budget(16, 8), 2);
        assert_eq!(codec_budget(6, 4), 1); // rounds down, never 0
        assert_eq!(codec_budget(8, 16), 1); // more jobs than CPUs
        assert_eq!(codec_threads(), ncpu());
        let sharing = Arc::new(AtomicUsize::new(ncpu()));
        SHARING.set(Some(sharing.clone()));
        assert_eq!(codec_threads(), 1);
        sharing.store(1, Ordering::Relaxed); // the others are done
        assert_eq!(codec_threads(), ncpu());
        SHARING.set(None);
    }

    /// A panic inside one file (a codec bug) is that file's failure; the others still run.
    #[test]
    fn a_panic_fails_one_file_only() {
        let d = tempfile::tempdir().unwrap();
        for n in ["a", "b", "c"] {
            fs::write(d.path().join(format!("{n}.png")), fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/png/palette.png")).unwrap()).unwrap();
        }
        let failed = Mutex::new(vec![]);
        let o = Options { destination: d.path().join("out").to_string_lossy().into(), replace_if: ReplaceIf::Always, originals: Originals::Keep, ..Default::default() };
        let out = run(&[d.path().into()], &o, &AtomicBool::new(false), &|e| match e {
            JobEvent::Stage { path, .. } if path.ends_with("b.png") => panic!("codec bug"),
            JobEvent::Failed { path, error } => failed.lock().unwrap().push((path, error)),
            _ => {}
        });
        assert_eq!((out.processed, out.failed), (2, 1));
        assert_eq!(failed.into_inner().unwrap(), [(d.path().join("b.png"), "internal error: codec bug".to_string())]);
    }

    fn staged() -> (tempfile::TempDir, PathBuf, tempfile::NamedTempFile) {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("photo.png");
        fs::write(&src, b"original").unwrap();
        let mut tmp = tempfile::Builder::new().prefix(".imgcompress-").tempfile_in(d.path()).unwrap();
        tmp.write_all(b"smaller").unwrap();
        (d, src, tmp)
    }

    fn names(d: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(d).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }

    /// A stand-in for the real Trash (tests never touch the user's).
    fn fake_trash(bin: PathBuf) -> impl Fn(&Path) -> Result<(), String> {
        move |p: &Path| fs::rename(p, bin.join(p.file_name().unwrap())).map_err(|e| e.to_string())
    }

    #[test]
    fn same_name_replace_trashes_the_original_under_its_name() {
        let (d, src, tmp) = staged();
        let bin = tempfile::tempdir().unwrap();
        replace_via_trash(&src, tmp, &[], fake_trash(bin.path().into())).unwrap();
        assert_eq!(fs::read(&src).unwrap(), b"smaller");
        assert_eq!(fs::read(bin.path().join("photo.png")).unwrap(), b"original");
        assert_eq!(names(d.path()), ["photo.png"]);   // the held link is gone
    }

    #[test]
    fn no_trash_changes_nothing_and_drops_backups() {
        let (d, src, tmp) = staged();
        let bk = tempfile::tempdir().unwrap();
        let backup = undo::backup(bk.path(), &src).unwrap();
        let r = replace_via_trash(&src, tmp, &[undo::Restore { path: src.clone(), backup: backup.clone() }], |_| Err("no Trash".into()));
        // fails, never keeps or deletes instead, and names every way out
        let e = r.unwrap_err();
        assert_eq!(e, NO_TRASH);
        for hint in ["--originals keep", "--originals delete", "imgcompress defaults set"] { assert!(e.contains(hint), "{hint}"); }
        // the app recognises the failure by this start (JobStore.noTrashLead) and words the advice its own way
        assert!(e.starts_with("could not move the original to the Trash (network shares often have none), so nothing was changed. "));
        assert_eq!(fs::read(&src).unwrap(), b"original");
        assert_eq!(names(d.path()), ["photo.png"]);   // temp result and held link removed
        assert!(!backup.exists());
    }

    #[test]
    fn default_originals_by_platform() {
        let want = if cfg!(target_os = "macos") { Originals::Trash } else { Originals::Keep };
        assert_eq!(Options::default().originals, want);
    }
}
