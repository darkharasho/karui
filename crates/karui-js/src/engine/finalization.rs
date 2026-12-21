//! FinalizationRegistry cleanup. SpiderMonkey leaves it to the embedder: during a GC it hands over
//! a registry's `doCleanup` function, which calls the registry's callback for each collected
//! target. The functions are kept here, rooted, and the event loop calls them as tasks of their own
//! ([`Engine::run_cleanups`](super::Engine::run_cleanups)), as Node does. Queued cleanups do not
//! keep the loop alive.
//!
//! Also the engine primitives `gc()`, a full, non-incremental GC, and `gcShrink()`, the same that
//! also gives back empty chunks. The bootstrap exposes them as the globals `gc` and `gcShrink`
//! only when `RUSTRON_EXPOSE_GC=1` (Node's `--expose-gc`), for tests.

use std::ffi::c_void;
use std::ptr;

use mozjs::context::RawJSContext;
use mozjs::jsapi::{
    CallArgs, GCOptions, GCReason, Heap, JSFunction, JSObject, NonIncrementalGC,
    SetHostCleanupFinalizationRegistryCallback, Value, JS_GC,
};
use mozjs::jsval::UndefinedValue;

use super::{guarded, NativeFn, Roots};

pub(super) const NATIVES: &[(&str, NativeFn)] = &[("gc", gc), ("gcShrink", gc_shrink)];

/// Queues cleanups in `roots.cleanups`. `roots` must outlive the callback ([`uninstall`]).
pub(super) unsafe fn install(raw: *mut RawJSContext, roots: *mut c_void) {
    SetHostCleanupFinalizationRegistryCallback(raw, Some(queue_cleanup), roots);
}

pub(super) unsafe fn uninstall(raw: *mut RawJSContext) {
    SetHostCleanupFinalizationRegistryCallback(raw, None, ptr::null_mut());
}

/// Called during a GC, so it only records the function (a live, tenured object).
unsafe extern "C" fn queue_cleanup(
    do_cleanup: *mut JSFunction,
    _incumbent_global: *mut JSObject,
    data: *mut c_void,
) {
    let roots = &*(data as *const Roots);
    // Not `borrow_mut()`: nothing holds a borrow while a GC runs, and this must not panic.
    (*roots.cleanups.as_ptr()).push(Heap::boxed(do_cleanup as *mut JSObject));
}

unsafe extern "C" fn gc(raw: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    let args = CallArgs::from_vp(vp, argc);
    guarded(raw, "gc", || {
        JS_GC(raw, GCReason::API);
        args.rval().set(UndefinedValue());
        true
    })
}

/// `gcShrink()`: a full GC that also returns empty chunks and shrinks the nursery, run when a
/// page has gone quiet. On the calling runtime's own thread, so nothing else waits for it.
unsafe extern "C" fn gc_shrink(raw: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    let args = CallArgs::from_vp(vp, argc);
    guarded(raw, "gcShrink", || {
        NonIncrementalGC(raw, GCOptions::Shrink, GCReason::API);
        args.rval().set(UndefinedValue());
        true
    })
}
