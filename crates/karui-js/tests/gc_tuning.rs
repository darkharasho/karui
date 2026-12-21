//! The process-wide GC tuning reaches new runtimes. Its own test binary (so its own process),
//! because the tuning is set once per process.

use std::path::PathBuf;

use karui_js::{ErrorPolicy, GcKey, GcTuning, MainEntry, Runtime, RuntimeOptions, set_default_gc_tuning};

#[test]
fn tuning_applies_to_new_runtimes() {
    set_default_gc_tuning(GcTuning::low_memory(2));
    let mut runtime = Runtime::new(RuntimeOptions {
        argv: Vec::new(),
        exec_path: PathBuf::from("karui-node"),
        cwd: std::env::current_dir().unwrap(),
        errors: ErrorPolicy::default(),
    })
    .unwrap();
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
