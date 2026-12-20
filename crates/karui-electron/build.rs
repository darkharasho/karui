//! Embeds every file under `js/` in the binary as `JS_SOURCES: &[(path, source)]`, `path` relative to
//! `js/` with `/` separators (`electron/app.js`). The same build script as karui-js.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap_or_else(|e| panic!("reading {}: {e}", dir.display()))
    {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect(&path, out);
        } else if matches!(
            path.extension().and_then(|e| e.to_str()),
            Some("js" | "mjs" | "cjs" | "json")
        ) {
            out.push(path);
        }
    }
}

fn main() {
    let manifest_dir = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let js_dir = manifest_dir.join("js");
    // For a directory, cargo rescans everything under it for changes.
    println!("cargo:rerun-if-changed={}", js_dir.display());

    let mut files = Vec::new();
    collect(&js_dir, &mut files);
    files.sort();

    let mut code = String::from("pub static JS_SOURCES: &[(&str, &str)] = &[\n");
    for file in &files {
        let rel = file.strip_prefix(&js_dir).unwrap();
        let key = rel
            .components()
            .map(|c| c.as_os_str().to_str().expect("non-UTF-8 JS path"))
            .collect::<Vec<_>>()
            .join("/");
        writeln!(
            code,
            "    ({key:?}, include_str!({:?})),",
            file.to_str().expect("non-UTF-8 JS path")
        )
        .unwrap();
    }
    code.push_str("];\n");

    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("js_sources.rs");
    std::fs::write(out, code).unwrap();
}
