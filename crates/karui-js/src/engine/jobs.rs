//! Promise jobs: the job queue, the microtask checkpoint, rejection tracking, and settling the
//! promises of async ops.
//!
//! mozjs's `Runtime` initialises self-hosted code before we could call `js::UseInternalJobQueues`,
//! so the engine installs jsglue's `RustJobQueue` instead. SpiderMonkey queues promise jobs in the
//! context's microtask queue either way; [`run_microtasks`] drains it after every macrotask.

use std::ffi::c_void;
use std::ptr;

use mozjs::context::{JSContext, RawJSContext};
use mozjs::glue::{
    CreateJobQueue, DeleteJobQueue, JS_DequeueNextMicroTask, JS_GetPromiseResult, JobQueueTraps,
    RustJobQueue,
};
use mozjs::jsapi::{
    GetExecutionGlobalFromJSMicroTask, HandleObject, HasAnyMicroTasks, Heap, JSObject, JSTracer,
    JS_ClearPendingException, JS_GetPendingException, JS_GetProperty, MutableHandleObject,
    NewPromiseObject, PromiseRejectionHandlingState, RejectPromise, ResolvePromise, RunJSMicroTask,
    SetJobQueue, SetPromiseRejectionTrackerCallback, ToMaybeWrappedJSMicroTask, Value,
};
use mozjs::jsval::UndefinedValue;
use mozjs::rooted;

use super::convert::from_op_value;
use super::uncaught::{format_thrown, property, stopping, string_of};
use super::Roots;
use crate::ops::{OpError, OpValue};

/// The context's job queue; deleted on drop, which must come after the context is destroyed.
pub(super) struct JobQueue(*mut RustJobQueue);

impl JobQueue {
    /// Creates the queue and makes it the context's.
    pub(super) unsafe fn install(raw: *mut RawJSContext) -> anyhow::Result<JobQueue> {
        let traps = JobQueueTraps {
            getHostDefinedData: Some(get_host_defined_data),
            getHostDefinedGlobal: Some(get_host_defined_global),
            runJobs: Some(run_jobs),
            traceNonGCThingMicroTask: Some(trace_non_gc_microtask),
        };
        let queue = CreateJobQueue(&traps);
        if queue.is_null() {
            anyhow::bail!("could not create the JS job queue");
        }
        // `RustJobQueue` derives from `JS::JobQueue` alone, so the pointers are the same.
        SetJobQueue(raw, queue as *mut mozjs::jsapi::JobQueue);
        Ok(JobQueue(queue))
    }
}

impl Drop for JobQueue {
    fn drop(&mut self) {
        unsafe { DeleteJobQueue(self.0) };
    }
}

// One global and no incumbent-settings bookkeeping, like SpiderMonkey's own internal queue.
unsafe extern "C" fn get_host_defined_data(
    _: *mut RawJSContext,
    incumbent_global: MutableHandleObject,
    host_defined_data: MutableHandleObject,
) -> bool {
    *incumbent_global.ptr = ptr::null_mut();
    *host_defined_data.ptr = ptr::null_mut();
    true
}

unsafe extern "C" fn get_host_defined_global(_: *mut RawJSContext, _: MutableHandleObject) -> bool {
    true
}

/// Only the Debugger API asks the queue to drain itself, and Rustron has no debugger; the event
/// loop drains with [`run_microtasks`].
unsafe extern "C" fn run_jobs(_: *mut RawJSContext) {}

/// Every microtask is a SpiderMonkey job object, so there is nothing else to trace.
unsafe extern "C" fn trace_non_gc_microtask(_: *mut JSTracer, _: *mut Value) {}

/// Runs queued jobs until none are left. `false` when a job fails: only uncatchable errors (such
/// as `terminate`) and engine bugs do, as promise reactions catch their own.
pub(super) unsafe fn run_microtasks(raw: *mut RawJSContext) -> bool {
    rooted!(in(raw) let mut task = UndefinedValue());
    rooted!(in(raw) let mut job = ptr::null_mut::<JSObject>());
    while HasAnyMicroTasks(raw) {
        JS_DequeueNextMicroTask(raw, task.handle_mut().into());
        job.set(ToMaybeWrappedJSMicroTask(&task.get()));
        if job.get().is_null() || GetExecutionGlobalFromJSMicroTask(job.get()).is_null() {
            continue;
        }
        // `stopping`: a job can swallow `terminate`, as `import()` of a module that calls it does.
        if !RunJSMicroTask(raw, job.handle().into()) || stopping(raw) {
            return false;
        }
    }
    true
}

/// Records rejected promises without handlers in `roots.rejected`, and forgets them when a
/// handler is added. `roots` must outlive the tracking ([`untrack_rejections`]).
pub(super) unsafe fn track_rejections(raw: *mut RawJSContext, roots: *mut c_void) {
    SetPromiseRejectionTrackerCallback(raw, Some(track_rejection), roots);
}

pub(super) unsafe fn untrack_rejections(raw: *mut RawJSContext) {
    SetPromiseRejectionTrackerCallback(raw, None, ptr::null_mut());
}

unsafe extern "C" fn track_rejection(
    _: *mut RawJSContext,
    _muted_errors: bool,
    promise: HandleObject,
    state: PromiseRejectionHandlingState,
    data: *mut c_void,
) {
    let roots = &*(data as *const Roots);
    let promise = *promise.ptr;
    let mut rejected = roots.rejected.borrow_mut();
    match state {
        PromiseRejectionHandlingState::Unhandled => rejected.push(Heap::boxed(promise)),
        PromiseRejectionHandlingState::Handled => rejected.retain(|p| p.get() != promise),
    }
}

/// A new pending promise, or null with an exception pending.
pub(super) unsafe fn new_promise(raw: *mut RawJSContext) -> *mut JSObject {
    NewPromiseObject(raw, mozjs::rust::HandleObject::null().into())
}

/// Resolves `promise` with an op's value, or rejects it with the op's plain error object (or with
/// the exception converting the value threw). `false` with an exception pending on failure.
pub(super) unsafe fn settle(
    cx: &mut JSContext,
    promise: &Heap<*mut JSObject>,
    result: Result<OpValue, OpError>,
) -> bool {
    let raw = cx.raw_cx();
    rooted!(in(raw) let promise = promise.get());
    rooted!(in(raw) let mut value = UndefinedValue());
    let (fulfil, op_value) = match result {
        Ok(value) => (true, value),
        Err(err) => (false, err.to_op_value()),
    };
    let fulfil = if from_op_value(cx, &op_value, value.handle_mut().into()) {
        fulfil
    } else {
        if !JS_GetPendingException(raw, value.handle_mut().into()) {
            return false;
        }
        JS_ClearPendingException(raw);
        false
    };
    if fulfil {
        ResolvePromise(raw, promise.handle().into(), value.handle().into())
    } else {
        RejectPromise(raw, promise.handle().into(), value.handle().into())
    }
}

/// What Node prints for an unhandled rejection: the error's stack, or for a reason that is not an
/// error, Node's `UnhandledPromiseRejection` error naming it. (Only without the bootstrap's own
/// handling, `internal/process.js`.)
pub(super) unsafe fn unhandled_rejection(
    cx: &mut JSContext,
    promise: &Heap<*mut JSObject>,
) -> String {
    let raw = cx.raw_cx();
    rooted!(in(raw) let promise = promise.get());
    rooted!(in(raw) let mut reason = UndefinedValue());
    JS_GetPromiseResult(promise.handle().into(), reason.handle_mut().into());
    let described = if reason.get().is_object() {
        rooted!(in(raw) let obj = reason.get().to_object());
        if let Some(OpValue::String(_)) = property(cx, obj.get(), c"stack") {
            return format_thrown(cx, reason.handle().into());
        }
        format!("#<{}>", constructor_name(cx, obj.get()))
    } else {
        string_of(cx, reason.handle().into()).unwrap_or_default()
    };
    format!(
        "UnhandledPromiseRejection: This error originated either by throwing inside of an async \
         function without a catch block, or by rejecting a promise which was not handled with \
         .catch(). The promise rejected with the reason \"{described}\". {{\n  \
         code: 'ERR_UNHANDLED_REJECTION'\n}}"
    )
}

/// The promises rejected without a handler since the last call, oldest first, and forgets them.
// Boxed: a `Heap` must not move.
#[allow(clippy::vec_box)]
pub(super) fn take_rejected(roots: &Roots) -> Vec<Box<Heap<*mut JSObject>>> {
    std::mem::take(&mut *roots.rejected.borrow_mut())
}

/// `obj.constructor.name`, or `Object`.
unsafe fn constructor_name(cx: &mut JSContext, obj: *mut JSObject) -> String {
    let raw = cx.raw_cx();
    rooted!(in(raw) let obj = obj);
    rooted!(in(raw) let mut ctor = UndefinedValue());
    let found = JS_GetProperty(
        raw,
        obj.handle().into(),
        c"constructor".as_ptr(),
        ctor.handle_mut().into(),
    );
    JS_ClearPendingException(raw);
    if found && ctor.get().is_object() {
        if let Some(OpValue::String(name)) = property(cx, ctor.get().to_object(), c"name") {
            if !name.is_empty() {
                return name;
            }
        }
    }
    "Object".to_owned()
}
