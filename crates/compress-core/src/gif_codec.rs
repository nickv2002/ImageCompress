use crate::options::Options;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// Locate gifsicle (see [`crate::helper::find`] for the search order).
pub fn find_gifsicle() -> Option<PathBuf> {
    crate::helper::find("gifsicle")
}

/// gifsicle over stdin/stdout. `None` if the helper is missing.
pub fn optimize(data: &[u8], o: &Options) -> Result<Option<Vec<u8>>, String> {
    let Some(bin) = find_gifsicle() else { return Ok(None) };
    let mut cmd = Command::new(bin);
    cmd.arg(format!("-O{}", o.gif_optimize_level.clamp(1, 3)));
    if let Some(l) = o.gif_lossy {
        cmd.arg(format!("--lossy={l}"));
    }
    cmd.args(["--no-warnings"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let mut stdin = child.stdin.take().unwrap();
    let input = data.to_vec();
    let t = std::thread::spawn(move || stdin.write_all(&input));
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    let _ = t.join();
    if !out.status.success() {
        return Err(format!("gifsicle: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(Some(out.stdout))
}
