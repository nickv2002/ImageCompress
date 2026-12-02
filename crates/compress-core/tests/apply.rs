//! Applying file-handling settings to finished jobs (`undo::apply`): originals, destination, suffix and dates
//! change on disk without encoding again, and Undo keeps working afterwards. A folder stands in for the Trash.
use compress_core::{options::*, run, undo};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Mutex;

fn png_bytes(w: u32, h: u32) -> Vec<u8> {
    let img = image::RgbaImage::from_fn(w, h, |x, y| image::Rgba([(x * 7) as u8, (y * 5) as u8, ((x ^ y) * 3) as u8, 255]));
    let mut out = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
    out
}

/// A folder of one PNG, a separate backup folder and a fake Trash, all on the same volume.
struct Setup {
    dir: tempfile::TempDir,
    bk: tempfile::TempDir,
    trash: tempfile::TempDir,
}

impl Setup {
    fn new() -> Setup {
        let s = Setup { dir: tempfile::tempdir().unwrap(), bk: tempfile::tempdir().unwrap(), trash: tempfile::tempdir().unwrap() };
        std::fs::write(s.src(), png_bytes(96, 96)).unwrap();
        s
    }
    fn src(&self) -> PathBuf { self.dir.path().join("a.png") }
    fn opts(&self, f: impl FnOnce(&mut Options)) -> Options {
        let mut o = Options { originals: Originals::Keep, format: Format::Webp, backup_dir: Some(self.bk.path().into()), ..Default::default() };
        f(&mut o);
        o
    }
    /// Runs once with `o` (originals kept: the real Trash is never touched) and returns the undo record.
    fn run(&self, o: &Options) -> undo::Undo {
        let ev = Mutex::new(vec![]);
        run(&[self.src()], o, &AtomicBool::new(false), &|e| ev.lock().unwrap().push(e));
        let mut u: Vec<undo::Undo> = ev.into_inner().unwrap().into_iter()
            .filter_map(|e| match e { compress_core::JobEvent::Finished { undo, .. } => undo, _ => None }).collect();
        assert_eq!(u.len(), 1);
        u.remove(0)
    }
    fn apply(&self, u: &undo::Undo, old: &Options, new: &Options) -> Result<undo::Undo, String> {
        let trash_dir = self.trash.path().to_path_buf();
        let trash = move |p: &Path| std::fs::rename(p, trash_dir.join(p.file_name().unwrap())).map_err(|e| e.to_string());
        let dirs = self.trash.path().to_path_buf();
        undo::apply_with(u, &self.src(), old, new, Some(self.bk.path()), &trash, &move |_| vec![dirs.clone()])
    }
    fn trashed(&self) -> usize { std::fs::read_dir(self.trash.path()).unwrap().count() }
}

#[test]
fn keep_to_trash_to_delete_and_undo_still_restores() {
    let s = Setup::new();
    let orig = std::fs::read(s.src()).unwrap();
    let keep = s.opts(|_| {});
    let u = s.run(&keep);
    assert!(s.src().exists() && u.restore.is_empty());

    let to_trash = s.opts(|o| o.originals = Originals::Trash);
    let u = s.apply(&u, &keep, &to_trash).unwrap();
    assert!(!s.src().exists());
    assert_eq!(s.trashed(), 1);
    assert_eq!(u.restore.len(), 1);

    let to_delete = s.opts(|o| o.originals = Originals::Delete);
    let u = s.apply(&u, &to_trash, &to_delete).unwrap();
    assert_eq!(s.trashed(), 0, "the Trash copy is removed");

    undo::undo(&u).unwrap();
    assert_eq!(std::fs::read(s.src()).unwrap(), orig);
    assert!(!u.output.exists());
}

#[test]
fn delete_to_trash_uses_the_original_name_and_back_to_keep() {
    let s = Setup::new();
    let orig = std::fs::read(s.src()).unwrap();
    let keep = s.opts(|_| {});
    let delete = s.opts(|o| o.originals = Originals::Delete);
    let trash = s.opts(|o| o.originals = Originals::Trash);
    let u = s.run(&keep);
    let u = s.apply(&u, &keep, &delete).unwrap();
    assert!(!s.src().exists() && s.trashed() == 0);

    let u = s.apply(&u, &delete, &trash).unwrap();
    assert!(s.trash.path().join("a.png").exists(), "trashed under its own name");
    assert!(!s.src().exists());

    let u = s.apply(&u, &trash, &keep).unwrap();
    assert_eq!(std::fs::read(s.src()).unwrap(), orig);
    assert_eq!(s.trashed(), 0, "putting it back removes the Trash copy");
    assert!(u.restore.is_empty());
    // undo now only takes the result away
    undo::undo(&u).unwrap();
    assert!(s.src().exists() && !u.output.exists());
}

#[test]
fn suffix_and_destination_move_the_result_without_encoding() {
    let s = Setup::new();
    let alongside = s.opts(|o| o.destination = "alongside".into());
    let u = s.run(&alongside);
    assert_eq!(u.output, s.dir.path().join("a-min.webp"));
    let bytes = std::fs::read(&u.output).unwrap();

    let renamed = s.opts(|o| { o.destination = "alongside".into(); o.suffix = "-small".into(); });
    let u = s.apply(&u, &alongside, &renamed).unwrap();
    assert_eq!(u.output, s.dir.path().join("a-small.webp"));
    assert!(!s.dir.path().join("a-min.webp").exists());
    assert_eq!(std::fs::read(&u.output).unwrap(), bytes);

    let out_dir = s.dir.path().join("out");
    let moved = s.opts(|o| o.destination = out_dir.to_string_lossy().into());
    let u = s.apply(&u, &renamed, &moved).unwrap();
    assert_eq!(u.output, out_dir.join("a.webp"));
    assert_eq!(std::fs::read(&u.output).unwrap(), bytes);

    undo::undo(&u).unwrap();
    assert!(!u.output.exists() && s.src().exists());
}

#[test]
fn refuses_an_edited_result_or_a_taken_name() {
    let s = Setup::new();
    let alongside = s.opts(|o| o.destination = "alongside".into());
    let renamed = s.opts(|o| { o.destination = "alongside".into(); o.suffix = "-small".into(); });
    let u = s.run(&alongside);

    std::fs::write(s.dir.path().join("a-small.webp"), b"someone else's").unwrap();
    assert!(s.apply(&u, &alongside, &renamed).unwrap_err().contains("already exists"));
    assert!(u.output.exists());
    std::fs::remove_file(s.dir.path().join("a-small.webp")).unwrap();

    std::fs::write(&u.output, b"edited").unwrap();
    assert!(s.apply(&u, &alongside, &renamed).is_err());
    assert!(u.output.exists() && !s.dir.path().join("a-small.webp").exists());
}

#[test]
fn a_failed_original_change_moves_the_result_back() {
    let s = Setup::new();
    let alongside = s.opts(|o| o.destination = "alongside".into());
    let u = s.run(&alongside);
    std::fs::remove_file(s.src()).unwrap();   // the original is gone behind our back
    let both = s.opts(|o| { o.destination = "alongside".into(); o.suffix = "-small".into(); o.originals = Originals::Trash; });
    assert!(s.apply(&u, &alongside, &both).is_err());
    assert!(u.output.exists() && !s.dir.path().join("a-small.webp").exists());
}

#[test]
fn a_result_that_replaced_its_original_needs_compressing_again_to_move() {
    let s = Setup::new();
    let in_place = s.opts(|o| { o.format = Format::Keep; });
    let u = s.run(&in_place);
    assert_eq!(u.output, s.src());
    let alongside = s.opts(|o| { o.format = Format::Keep; o.destination = "alongside".into(); });
    assert!(s.apply(&u, &in_place, &alongside).unwrap_err().starts_with(undo::NEEDS_AGAIN));
    // an originals change alone has nothing to do for it
    let trash = s.opts(|o| { o.format = Format::Keep; o.originals = Originals::Trash; });
    s.apply(&u, &in_place, &trash).unwrap();
    assert!(s.src().exists() && s.trashed() == 0);
}

#[test]
fn preserve_dates_sets_the_original_time() {
    let s = Setup::new();
    let t = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_500_000_000);
    std::fs::OpenOptions::new().write(true).open(s.src()).unwrap().set_modified(t).unwrap();
    let plain = s.opts(|o| o.preserve_dates = false);
    let u = s.run(&plain);
    assert_ne!(std::fs::metadata(&u.output).unwrap().modified().unwrap(), t);
    let dated = s.opts(|o| o.preserve_dates = true);
    let u = s.apply(&u, &plain, &dated).unwrap();
    assert_eq!(std::fs::metadata(&u.output).unwrap().modified().unwrap(), t);
}
