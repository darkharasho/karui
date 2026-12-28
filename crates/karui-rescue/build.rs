//! Windows: the manifest that gives the binary, and this crate's tests, Common Controls 6. The
//! system folder's own comctl32.dll has no `TaskDialogIndirect`, so there would be no dialogs.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=windows.manifest");
    let is = |name: &str, value: &str| std::env::var(name).is_ok_and(|found| found == value);
    if is("CARGO_CFG_TARGET_OS", "windows") && is("CARGO_CFG_TARGET_ENV", "msvc") {
        let manifest = std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("windows.manifest");
        println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg=/MANIFESTINPUT:{}", manifest.display());
        // It says who the binary runs as; the linker would add a second answer.
        println!("cargo:rustc-link-arg=/MANIFESTUAC:NO");
    }
}
