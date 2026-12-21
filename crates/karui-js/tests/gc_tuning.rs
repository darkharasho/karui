//! The process-wide GC tuning reaches new runtimes, and `gcShrink` collects. Its own test binary
//! (so its own process), because the tuning is set once per process.

use std::path::PathBuf;

use karui_js::{ErrorPolicy, GcKey, GcTuning, MainEntry, Runtime, RuntimeOptions, set_default_gc_tuning};

fn runtime() -> Runtime {
    Runtime::new(RuntimeOptions {
        argv: Vec::new(),
        exec_path: PathBuf::from("karui-node"),
        cwd: std::env::current_dir().unwrap(),
        errors: ErrorPolicy::default(),
    })
    .unwrap()
}

#[test]
fn tuning_applies_to_new_runtimes() {
    set_default_gc_tuning(GcTuning::low_memory(2));
    let mut runtime = runtime();
    assert_eq!(runtime.gc_parameter(GcKey::MaxNurseryBytes), 2 * 1024 * 1024);
    assert_eq!(runtime.gc_parameter(GcKey::MinEmptyChunkCount), 0);
    let code = runtime
        .run_main(MainEntry::Eval(
            "const keep = []; for (let i = 0; i < 50000; i++) keep.push({ i, s: 'x' + i });\n\
             const copy = structuredClone(keep[49999]);\n\
             if (copy.i !== 49999 || copy.s !== 'x49999') throw new Error('clone');"
                .into(),
        ))
        .unwrap();
    assert_eq!(code, 0);
}

#[test]
fn gc_shrink_collects_garbage() {
    set_default_gc_tuning(GcTuning::low_memory(2));
    // SAFETY: nothing else in this process reads the environment while this test runs; the other
    // test never touches it.
    unsafe { std::env::set_var("RUSTRON_EXPOSE_GC", "1") };
    let mut runtime = runtime();
    let code = runtime
        .run_main(MainEntry::Eval(
            "let junk = [];\n\
             for (let i = 0; i < 200000; i++) junk.push({ i, s: 'garbage ' + i });\n\
             const before = process.memoryUsage().heapUsed;\n\
             junk = null;\n\
             gcShrink();\n\
             const after = process.memoryUsage().heapUsed;\n\
             if (!(after < before - 4 * 1024 * 1024)) throw new Error(`heap ${before} -> ${after}`);"
                .into(),
        ))
        .unwrap();
    assert_eq!(code, 0);
    // The heap that is left is small and the runtime still runs.
    assert!(runtime.gc_parameter(GcKey::Bytes) < 64 * 1024 * 1024);
}
