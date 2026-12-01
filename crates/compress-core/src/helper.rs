//! Locating external helper programs (gifsicle; libheif's tools on Linux).
use std::path::PathBuf;

/// Find the executable `name`: next to the executable, ../Helpers (app bundle), Homebrew, /usr/bin, then PATH.
/// The executable's path is resolved first, so a symlink (Install Command Line Tool, a Homebrew or package
/// `bin/` link) still finds a bundled copy.
pub fn find(name: &str) -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe().and_then(|p| p.canonicalize()) {
        if let Some(dir) = exe.parent() {
            for c in [dir.join(name), dir.join("../Helpers").join(name)] {
                if c.is_file() {
                    return Some(c);
                }
            }
        }
    }
    for d in ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"] {
        let p = PathBuf::from(d).join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    std::env::var_os("PATH").and_then(|paths| std::env::split_paths(&paths).map(|d| d.join(name)).find(|p| p.is_file()))
}
