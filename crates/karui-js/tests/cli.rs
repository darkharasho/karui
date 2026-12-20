//! The `karui-node` command line: `--version`, `-e <code>` and usage errors.

use std::process::Command;

fn karui_node(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_karui-node"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn version() {
    let out = karui_node(&["--version"]);
    assert_eq!(String::from_utf8_lossy(&out.stdout), "v24.22.3-rustron.0\n");
    assert_eq!(out.status.code(), Some(0));
}

#[test]
fn eval() {
    let out = karui_node(&["-e", "console.log('from -e', [1 + 1])"]);
    assert_eq!(String::from_utf8_lossy(&out.stdout), "from -e [ 2 ]\n");
    assert_eq!(out.status.code(), Some(0));
}

#[test]
fn eval_throw_exits_1_with_stack() {
    let out = karui_node(&["-e", "function f() { throw new TypeError('bad') }\nf()"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr.contains("TypeError: bad"), "stderr: {stderr}");
    assert!(stderr.contains("    at f ([eval]:1:"), "stderr: {stderr}");
}

#[test]
fn missing_file_exits_1() {
    let out = karui_node(&["/definitely/not/here.js"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr.contains("Cannot find module"), "stderr: {stderr}");
}

#[test]
fn eval_needs_an_argument() {
    let out = karui_node(&["-e"]);
    assert_eq!(out.status.code(), Some(9));
    assert!(String::from_utf8_lossy(&out.stderr).contains("-e requires an argument"));
}

#[test]
fn directory_entry_is_not_found_like_node() {
    let dir = env!("CARGO_MANIFEST_DIR");
    let out = karui_node(&[dir]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        stderr.contains(&format!("Error: Cannot find module '{dir}'")),
        "stderr: {stderr}"
    );
}

#[cfg(unix)]
#[test]
fn unreadable_entry_prints_the_real_error() {
    use std::os::unix::fs::PermissionsExt;

    // Root reads the file anyway.
    if unsafe { libc::geteuid() } == 0 {
        eprintln!("note: running as root; skipping the EACCES case");
        return;
    }
    let dir = std::env::temp_dir().join(format!("rustron-cli-eacces-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("noperm.js");
    std::fs::write(&file, "console.log('read')").unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).unwrap();
    let out = karui_node(&[file.to_str().unwrap()]);
    std::fs::remove_dir_all(&dir).unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        stderr.contains(&format!(
            "Error: EACCES: permission denied, open '{}'",
            file.display()
        )),
        "stderr: {stderr}"
    );
}

#[test]
fn js_entry_under_type_module_starts_as_esm() {
    let main = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/js/modules/fixtures/typemod/main.js"
    );
    let out = karui_node(&[main]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "stderr: {stderr}");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "esm cjs true\n");
}

#[test]
fn entry_without_extension_is_resolved_like_node() {
    let entry = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/js/modules/fixtures/cjs/replace"
    );
    let out = karui_node(&[entry]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "stderr: {stderr}");
}
