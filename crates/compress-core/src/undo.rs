//! Undo for a finished job: before a source file is replaced or removed, the engine keeps a backup of it
//! (a hard link when the backup folder is on the same volume, otherwise a copy that keeps extended attributes).
//! The `Undo` record in the `finished` event is everything needed to put things back.
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Restore {
    /// Where the original file lived.
    pub path: PathBuf,
    /// The kept copy.
    pub backup: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Undo {
    /// The file the job wrote.
    pub output: PathBuf,
    pub out_size: u64,
    /// blake3 of the written bytes: undo refuses if the file was edited since.
    pub out_hash: String,
    /// Files to bring back (empty when the job only added a new file).
    pub restore: Vec<Restore>,
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

pub fn hash_bytes(b: &[u8]) -> String {
    blake3::hash(b).to_hex().to_string()
}

fn hash_file(p: &Path) -> Result<String, String> {
    let mut h = blake3::Hasher::new();
    h.update_reader(fs::File::open(p).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    Ok(h.finalize().to_hex().to_string())
}

/// Copy keeping mode, times and extended attributes (Finder tags) where the platform can.
pub fn copy_file(src: &Path, dst: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let st = std::process::Command::new("/bin/cp").arg("-p").arg(src).arg(dst).output().map_err(|e| e.to_string())?;
        if !st.status.success() {
            return Err(String::from_utf8_lossy(&st.stderr).trim().to_string());
        }
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    {
        fs::copy(src, dst).map(|_| ()).map_err(|e| e.to_string())
    }
}

/// Keep `src` under `dir`: a hard link if possible (free, and the old inode survives a rename over `src`), else a copy.
pub fn backup(dir: &Path, src: &Path) -> Result<PathBuf, String> {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let slot = dir.join(format!("{nanos:x}-{}", COUNTER.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir_all(&slot).map_err(|e| format!("backup folder: {e}"))?;
    let dst = slot.join(src.file_name().unwrap_or_default());
    if fs::hard_link(src, &dst).is_err() {
        copy_file(src, &dst).map_err(|e| format!("backup copy: {e}"))?;
        let (a, b) = (fs::metadata(src).map(|m| m.len()), fs::metadata(&dst).map(|m| m.len()));
        if a.is_err() || a.as_ref().ok() != b.as_ref().ok() {
            let _ = fs::remove_file(&dst);
            return Err("backup copy came out a different size".into());
        }
    }
    Ok(dst)
}

/// Copy extended attributes (Finder tags, where-from, ...) from one file to another. Best effort.
#[cfg(target_os = "macos")]
pub fn copy_xattrs(src: &Path, dst: &Path) {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let (Ok(s), Ok(d)) = (CString::new(src.as_os_str().as_bytes()), CString::new(dst.as_os_str().as_bytes())) else { return };
    unsafe {
        let n = libc::listxattr(s.as_ptr(), std::ptr::null_mut(), 0, 0);
        if n <= 0 {
            return;
        }
        let mut names = vec![0u8; n as usize];
        let n = libc::listxattr(s.as_ptr(), names.as_mut_ptr() as *mut libc::c_char, names.len(), 0);
        if n <= 0 {
            return;
        }
        for name in names[..n as usize].split(|&b| b == 0).filter(|x| !x.is_empty()) {
            let Ok(c) = CString::new(name) else { continue };
            let len = libc::getxattr(s.as_ptr(), c.as_ptr(), std::ptr::null_mut(), 0, 0, 0);
            if len < 0 {
                continue;
            }
            let mut v = vec![0u8; len as usize];
            if libc::getxattr(s.as_ptr(), c.as_ptr(), v.as_mut_ptr() as *mut libc::c_void, v.len(), 0, 0) >= 0 {
                libc::setxattr(d.as_ptr(), c.as_ptr(), v.as_ptr() as *const libc::c_void, v.len(), 0, 0);
            }
        }
    }
}
#[cfg(not(target_os = "macos"))]
pub fn copy_xattrs(_src: &Path, _dst: &Path) {}

/// Moves `tmp` to `dest`, never replacing a file already at `dest`. Uses the atomic exclusive rename where
/// the volume has it; some network shares (SMB) do not, and there the name is first claimed with an
/// exclusive create, which they do support, and the temp file is then renamed over that placeholder.
pub fn persist_new(tmp: tempfile::NamedTempFile, dest: &Path) -> std::io::Result<()> {
    let tmp = match tmp.persist_noclobber(dest) {
        Ok(_) => return Ok(()),
        Err(e) if e.error.kind() == std::io::ErrorKind::Unsupported || e.error.raw_os_error() == Some(45) => e.file,
        Err(e) => return Err(e.error),
    };
    fs::OpenOptions::new().write(true).create_new(true).open(dest)?;
    if let Err(e) = tmp.persist(dest) {
        let _ = fs::remove_file(dest);   // the placeholder is ours and empty
        return Err(e.error);
    }
    Ok(())
}

/// Put one backup back at `path`. `replace`: the file there is the job's output and is overwritten.
pub(crate) fn place(backup: &Path, path: &Path, replace: bool) -> Result<(), String> {
    let dir = path.parent().unwrap_or(Path::new("."));
    if replace {
        if fs::rename(backup, path).is_err() {
            let tmp = tempfile::Builder::new().prefix(".imgcompress-undo-").tempfile_in(dir).map_err(|e| e.to_string())?;
            copy_file(backup, tmp.path())?;
            tmp.persist(path).map_err(|e| e.to_string())?;
            let _ = fs::remove_file(backup);
        }
    } else {
        match fs::hard_link(backup, path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Err(format!("{} already exists; not overwriting", path.display())),
            Err(_) => {
                let tmp = tempfile::Builder::new().prefix(".imgcompress-undo-").tempfile_in(dir).map_err(|e| e.to_string())?;
                copy_file(backup, tmp.path())?;
                persist_new(tmp, path).map_err(|e| e.to_string())?;
            }
        }
        let _ = fs::remove_file(backup);
    }
    if let Some(slot) = backup.parent() {
        let _ = fs::remove_dir(slot);
    }
    Ok(())
}

/// Revert one job. Refuses (changing nothing) if the output was edited since, a backup is gone,
/// or a restore target has been taken by another file.
pub fn undo(u: &Undo) -> Result<(), String> {
    let meta = fs::metadata(&u.output).map_err(|_| format!("{} is gone", u.output.display()))?;
    if meta.len() != u.out_size || hash_file(&u.output)? != u.out_hash {
        return Err("the file changed after it was compressed; not undoing".into());
    }
    for r in &u.restore {
        if !r.backup.exists() {
            return Err("the backup of the original is gone".into());
        }
        if r.path != u.output && r.path.exists() {
            return Err(format!("{} already exists; not overwriting", r.path.display()));
        }
    }
    // A backup still linked elsewhere is the twin of an original that went to the Trash (the backup is a
    // hard link of it). Once the original is back, that Trash copy is a duplicate: remove it, like Put Back.
    let twins: Vec<(u64, u64, PathBuf)> = u.restore.iter().filter_map(|r| twin_id(&r.backup).map(|(d, i)| (d, i, r.path.clone()))).collect();
    for r in &u.restore {
        place(&r.backup, &r.path, r.path == u.output)?;
    }
    for (dev, ino, path) in twins {
        remove_twin_in(&trash_dirs(&path), dev, ino);
    }
    if !u.restore.iter().any(|r| r.path == u.output) {
        // The output is exactly what the run wrote (hash checked above) and the original is back, so where
        // the volume has no Trash (network shares) it is deleted instead.
        if crate::pipeline::move_to_trash(&u.output).is_err() {
            fs::remove_file(&u.output).map_err(|e| format!("the original is back, but {} could not be removed: {e}", u.output.display()))?;
        }
    }
    Ok(())
}

/// (device, inode) of a backup that has another hard link (a file that went to the Trash).
#[cfg(unix)]
fn twin_id(backup: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let m = fs::metadata(backup).ok()?;
    (m.nlink() > 1).then(|| (m.dev(), m.ino()))
}
#[cfg(not(unix))]
fn twin_id(_: &Path) -> Option<(u64, u64)> { None }

/// The Trash folders a file at `path` would have gone to: ~/.Trash for the home volume,
/// `<volume>/.Trashes/<uid>` for others.
#[cfg(target_os = "macos")]
fn trash_dirs(path: &Path) -> Vec<PathBuf> {
    use std::os::unix::fs::MetadataExt;
    let mut dirs = vec![];
    if let Some(home) = std::env::var_os("HOME") {
        dirs.push(PathBuf::from(home).join(".Trash"));
    }
    let start = path.parent().unwrap_or(Path::new("/"));
    if let Ok(dev) = fs::metadata(start).map(|m| m.dev()) {
        let mut mount = start.to_path_buf();
        while let Some(up) = mount.parent() {
            if fs::metadata(up).map(|m| m.dev()).ok() != Some(dev) { break; }
            mount = up.to_path_buf();
        }
        dirs.push(mount.join(".Trashes").join(unsafe { libc::getuid() }.to_string()));
    }
    dirs
}
#[cfg(not(target_os = "macos"))]
fn trash_dirs(_: &Path) -> Vec<PathBuf> { vec![] }

/// Removes the top-level entry in `dirs` that is the same file (device and inode) as the restored original.
pub fn remove_twin_in(dirs: &[PathBuf], dev: u64, ino: u64) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        for d in dirs {
            let Ok(rd) = fs::read_dir(d) else { continue };
            for e in rd.flatten() {
                if let Ok(m) = fs::symlink_metadata(e.path()) {
                    if m.is_file() && m.dev() == dev && m.ino() == ino {
                        return fs::remove_file(e.path()).is_ok();
                    }
                }
            }
        }
    }
    false
}

/// Applies file-handling settings that changed after a job finished (`originals`, `destination`, `suffix`,
/// `preserve_dates`) to its files without encoding again, and returns the updated undo record. Refuses,
/// changing nothing, if the output was edited or is gone, or a target name is taken.
///
/// A result that replaced its source under the same name (in place) cannot move: its original only exists as
/// the backup, so that needs compressing again from the original, and the error says so ([`NEEDS_AGAIN`]).
/// `backup_dir`: where a copy of an original that is about to go is kept, so Undo still works.
pub fn apply(u: &Undo, source: &Path, old: &crate::options::Options, new: &crate::options::Options, backup_dir: Option<&Path>) -> Result<Undo, String> {
    apply_with(u, source, old, new, backup_dir, &crate::pipeline::move_to_trash, &trash_dirs)
}

/// The start of the error for a change only Compress Again can make (the app matches it).
pub const NEEDS_AGAIN: &str = "needs compressing again";

/// [`apply`] with the Trash and its folders passed in (tests use a folder of their own).
#[doc(hidden)]
pub fn apply_with(
    u: &Undo, source: &Path, old: &crate::options::Options, new: &crate::options::Options, backup_dir: Option<&Path>,
    trash: &dyn Fn(&Path) -> Result<(), String>, trash_dirs: &dyn Fn(&Path) -> Vec<PathBuf>,
) -> Result<Undo, String> {
    use crate::options::Originals::*;
    let meta = fs::metadata(&u.output).map_err(|_| format!("{} is gone", u.output.display()))?;
    if meta.len() != u.out_size || hash_file(&u.output)? != u.out_hash {
        return Err("the file changed after it was compressed; not changing it".into());
    }
    let mut out = u.clone();
    let replaced = u.output == source;

    // Where the result lives. Only when the location settings changed: a name the run numbered or tagged
    // to avoid a collision is not what `dest_for` gives, and must not move on an unrelated change.
    let mut moved: Option<(PathBuf, PathBuf)> = None;
    if old.destination != new.destination || old.suffix != new.suffix {
        let ext = u.output.extension().and_then(|e| e.to_str()).unwrap_or("");
        let to = crate::outputs::dest_for(source, ext, new, None);
        if replaced || to == source {
            return Err(format!("{NEEDS_AGAIN}: the result replaced its original in place"));
        }
        if to != u.output {
            relocate(&u.output, &to)?;
            out.output = to.clone();
            moved = Some((u.output.clone(), to));
        }
    }
    let undo_move = |e: String| -> String {
        if let Some((from, to)) = &moved { let _ = relocate(to, from); }
        e
    };

    // The original.
    if old.originals != new.originals {
        let at = out.restore.iter().position(|r| r.path == source);
        let res: Result<(), String> = match (old.originals, new.originals, at) {
            // A same-name result took the original's place: only its Trash copy can still go.
            (Trash, Keep | Delete, Some(i)) if replaced => remove_trash_twin(&out.restore[i].backup, source, trash_dirs),
            _ if replaced => Ok(()),
            (Keep, Trash | Delete, _) => {
                if !source.exists() {
                    Err(format!("{} is no longer there", source.display()))
                } else {
                    // Keep a copy first, as a run does, so Undo can still bring it back.
                    let backup_copy = match backup_dir { Some(d) => Some(backup(d, source)?), None => None };
                    let r = if new.originals == Trash { trash(source) } else { fs::remove_file(source).map_err(|e| e.to_string()) };
                    match (r, backup_copy) {
                        (Ok(()), Some(b)) => { out.restore.push(Restore { path: source.to_path_buf(), backup: b }); Ok(()) }
                        (Ok(()), None) => Ok(()),
                        (Err(e), b) => {
                            if let Some(b) = b { let _ = fs::remove_file(&b); if let Some(s) = b.parent() { let _ = fs::remove_dir(s); } }
                            Err(e)
                        }
                    }
                }
            }
            (Trash, Delete, Some(i)) => remove_trash_twin(&out.restore[i].backup, source, trash_dirs),
            (Delete, Trash, Some(i)) => {
                if source.exists() {
                    Err(format!("{} already exists; not overwriting", source.display()))
                } else {
                    // Under its own name, so the Finder's Put Back works; a hard link keeps the backup its twin,
                    // which Undo needs to take the Trash copy away again.
                    let b = out.restore[i].backup.clone();
                    let linked = fs::hard_link(&b, source).is_ok() || copy_file(&b, source).is_ok();
                    if !linked { Err(format!("could not put {} back to move it to the Trash", source.display())) }
                    else if let Err(e) = trash(source) { let _ = fs::remove_file(source); Err(e) }
                    else { Ok(()) }
                }
            }
            (Trash | Delete, Keep, Some(i)) => {
                if source.exists() {
                    Err(format!("{} already exists; not overwriting", source.display()))
                } else {
                    let b = out.restore[i].backup.clone();
                    let twin = twin_id(&b);
                    place(&b, source, false).map(|()| {
                        if let Some((dev, ino)) = twin { remove_twin_in(&trash_dirs(source), dev, ino); }
                        out.restore.remove(i);
                    })
                }
            }
            (Trash | Delete, _, None) => Err("there is no copy of the original to work with (Undo was off)".into()),
            _ => Ok(()),
        };
        res.map_err(undo_move)?;
    }

    if new.preserve_dates && !old.preserve_dates {
        let from = if source.exists() && !replaced { Some(source.to_path_buf()) } else { out.restore.iter().find(|r| r.path == source).map(|r| r.backup.clone()) };
        if let Some(t) = from.and_then(|p| fs::metadata(p).ok()).and_then(|m| m.modified().ok()) {
            if let Ok(f) = fs::OpenOptions::new().write(true).open(&out.output) { let _ = f.set_modified(t); }
        }
    }
    Ok(out)
}

/// Moves a finished file to `to`, never replacing anything there. Creates a missing destination folder.
fn relocate(from: &Path, to: &Path) -> Result<(), String> {
    if to.exists() {
        return Err(format!("{} already exists; not overwriting", to.display()));
    }
    if let Some(dir) = to.parent() { fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?; }
    // a hard link claims the name without replacing (atomically); another volume needs a copy
    if fs::hard_link(from, to).is_err() {
        let dir = to.parent().unwrap_or(Path::new("."));
        let tmp = tempfile::Builder::new().prefix(".imgcompress-").tempfile_in(dir).map_err(|e| e.to_string())?;
        copy_file(from, tmp.path())?;
        persist_new(tmp, to).map_err(|e| e.to_string())?;
    }
    fs::remove_file(from).map_err(|e| e.to_string())
}

/// Removes the Trash copy of an original whose backup is a hard link of it. A backup with no other link
/// is either a copy kept on another volume (which cannot tell which Trash file is the original: refuse) or
/// the original's Trash copy is already gone (emptied: nothing left to do).
fn remove_trash_twin(backup: &Path, source: &Path, trash_dirs: &dyn Fn(&Path) -> Vec<PathBuf>) -> Result<(), String> {
    const NOT_FOUND: &str = "could not find the original in the Trash; delete it there yourself";
    if source.exists() {
        return Err(format!("{} is back in its folder; not deleting it", source.display()));
    }
    match twin_id(backup) {
        Some((dev, ino)) => if remove_twin_in(&trash_dirs(source), dev, ino) { Ok(()) } else { Err(NOT_FOUND.into()) },
        None if same_volume(backup, source) => Ok(()),
        None => Err(NOT_FOUND.into()),
    }
}

/// Were the backup and the source's folder on one volume (so the backup was made as a hard link)?
#[cfg(unix)]
fn same_volume(backup: &Path, source: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let dir = source.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    matches!((fs::metadata(backup), fs::metadata(dir)), (Ok(a), Ok(b)) if a.dev() == b.dev())
}
#[cfg(not(unix))]
fn same_volume(_: &Path, _: &Path) -> bool { false }
