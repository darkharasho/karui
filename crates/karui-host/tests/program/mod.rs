//! Programs that tests make and run.
use std::path::Path;
use std::process::Command;

/// Writes an executable script. By another process: one started by another test meanwhile would
/// inherit the open file, and running the script would fail with "text file busy".
#[cfg(unix)]
pub fn write_script(path: &Path, text: &str) {
    let write = "printf '%s' \"$2\" > \"$1\" && chmod 755 \"$1\"";
    assert!(Command::new("/bin/sh").args(["-c", write, "sh"]).arg(path).arg(text).status().unwrap().success());
}

/// Copies KarUI to `path`, by another process for the same reason.
pub fn copy_karui(path: &Path) {
    let karui = env!("CARGO_BIN_EXE_karui");
    if cfg!(unix) {
        assert!(Command::new("cp").arg(karui).arg(path).status().unwrap().success());
    } else {
        std::fs::copy(karui, path).unwrap();
    }
}
