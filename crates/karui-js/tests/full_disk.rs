//! A write stream on a disk that is really full: a small tmpfs in a user and mount namespace of
//! its own. Skipped where unprivileged namespaces are not allowed.
#![cfg(target_os = "linux")]

use std::process::Command;

/// Writes `sizes` in turn to a file on the 1 MiB disk at `$DIR`, and prints how that ends.
const SCRIPT: &str = r"
const fs = require('fs');
const out = fs.createWriteStream(process.env.DIR + '/file');
out.on('error', (err) => console.log('error', err.code, out.bytesWritten));
out.on('finish', () => console.log('finish', out.bytesWritten));
for (const size of process.env.SIZES.split(',')) out.write(Buffer.alloc(Number(size), 'karui'));
out.end();
";

/// `command` in a shell with an empty 1 MiB disk at `dir`.
fn on_small_disk(dir: &std::path::Path, command: &str) -> Command {
    let mut unshare = Command::new("unshare");
    let script = format!("mount -t tmpfs -o size=1m tmpfs \"$DIR\" && {command}");
    unshare.args(["--user", "--map-root-user", "--mount", "sh", "-c", &script]).env("DIR", dir);
    unshare
}

#[test]
fn a_full_disk_ends_a_write_stream_with_enospc() {
    let dir = std::env::temp_dir().join(format!("karui-full-disk-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    if !on_small_disk(&dir, "true").output().is_ok_and(|out| out.status.success()) {
        println!("SKIPPED: no unprivileged user and mount namespaces here");
        let _ = std::fs::remove_dir(&dir);
        return;
    }
    // In one write, whose rest has nowhere to go, and in several.
    for sizes in ["1060000", "1040000,20000", "300000,300000,300000,300000"] {
        let out = on_small_disk(&dir, "exec \"$HOST\" -e \"$SCRIPT\"")
            .env("HOST", env!("CARGO_BIN_EXE_karui-node"))
            .env("SCRIPT", SCRIPT)
            .env("SIZES", sizes)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(String::from_utf8_lossy(&out.stdout), "error ENOSPC 1048576\n", "{sizes}: {stderr}");
    }
    let _ = std::fs::remove_dir(&dir);
}
