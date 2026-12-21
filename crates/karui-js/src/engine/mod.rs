//! The SpiderMonkey layer: the only module with `unsafe` mozjs code.
//!
//! One JS runtime with one global (standard classes, one realm), the op functions JS calls, the
//! `compileFunction` primitive, ES modules ([`modules`]), the microtask queue and promise bookkeeping ([`jobs`]),
//! the process primitives ([`host`]), `structuredClone` ([`clone`]), and uncaught-exception
//! handling ([`uncaught`]).
//!
//! The bootstrap script returns an object of hooks (`runMain`, `runTimer`, ...) that the runtime
//! and the event loop call with [`Engine::call_hook`].
//!
//! When a call into JS fails, the engine first checks whether JS asked to stop (`terminate`, an
//! uncatchable error carrying an exit code). Otherwise it hands the exception to the bootstrap hook
//! `onUncaughtException`, which runs Node's `'uncaughtException'` handling and either returns
//! (handled) or terminates. Only before the bootstrap has returned its hooks does Rust print an
//! exception itself.

mod clone;
mod convert;
mod finalization;
mod host;
mod jobs;
mod modules;
mod uncaught;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::{c_char, c_void, CString};
use std::ptr::{self, NonNull};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

use anyhow::{anyhow, bail};
use mozjs::context::{JSContext, RawJSContext};
use mozjs::gc::Traceable;
use mozjs::jsapi::{
    CallArgs, ClearKeptObjects, CompileFunction, ExceptionStackBehavior, GetFunctionNativeReserved,
    HandleValueArray, Heap, InitRealmStandardClasses, JSObject, JSTracer, JS_AddExtraGCRootsTracer,
    JS_CallFunctionValue, JS_ClearPendingException, JS_DefineProperty, JS_GetContextPrivate,
    JS_GetFunctionObject, JS_GetProperty, JS_NewGlobalObject, JS_NewPlainObject,
    JS_RemoveExtraGCRootsTracer, JS_ReportErrorUTF8, JS_SetContextPrivate, JS_SetPendingException,
    NewFunctionWithReserved, OnNewGlobalHookOption, SetFunctionNativeReserved, SupportUnscopables,
    Value, JSPROP_ENUMERATE,
};
use mozjs::jsval::{Int32Value, ObjectValue, UndefinedValue};
use mozjs::realm::AutoRealm;
use mozjs::rooted;
use mozjs::rust::{
    transform_str_to_source_text, transform_u16_to_source_text, CompileOptionsWrapper,
    EnvironmentChain, JSEngine, JSEngineHandle, RealmOptions, Runtime as JsRuntime,
    SIMPLE_GLOBAL_CLASS,
};

use crate::event_loop::{EventLoop, PromiseId};
use crate::ops::{OpError, OpRegistry, OpState, OpValue};
use convert::{from_op_value, to_op_value, ConvertError};
use uncaught::{after_failure, stopping, take_exception};

/// Why JS stopped running.
#[derive(Debug)]
pub(crate) enum JsError {
    /// `process.exit()`, or a fatal error JS has already reported: exit with this code.
    Exit(i32),
    /// An exception no JS handler could report (the bootstrap had not returned its hooks, or the
    /// handler itself failed), formatted by Rust like Node's `Error: message\n    at ...`.
    Uncaught { message: String, code: i32 },
}

impl JsError {
    fn uncaught(message: String) -> JsError {
        JsError::Uncaught { message, code: 1 }
    }

    #[cfg(test)]
    pub(crate) fn message(&self) -> &str {
        match self {
            JsError::Uncaught { message, .. } => message,
            JsError::Exit(_) => "",
        }
    }
}

/// What op natives reach through the context private.
struct OpContext {
    registry: OpRegistry,
    state: Rc<RefCell<OpState>>,
    event_loop: Rc<EventLoop>,
    roots: Roots,
    /// Set by `terminate(code)` just before it stops JS with an uncatchable error.
    exit_code: Cell<Option<i32>>,
}

/// The JS objects Rust holds, traced as extra GC roots. Each `Heap` stays at one address (in the
/// boxed `OpContext`, or boxed itself) as its GC barriers require.
#[derive(Default)]
struct Roots {
    global: Heap<*mut JSObject>,
    /// What the bootstrap returned: `{ runMain, runTimer, runImmediate }`.
    hooks: Heap<*mut JSObject>,
    /// Promises of pending async ops.
    promises: RefCell<HashMap<PromiseId, Box<Heap<*mut JSObject>>>>,
    next_promise: Cell<PromiseId>,
    /// Rejected promises without a handler (so far), oldest first.
    // Boxed: a `Heap` must not move, and the `Vec` moves its items as it grows.
    #[allow(clippy::vec_box)]
    rejected: RefCell<Vec<Box<Heap<*mut JSObject>>>>,
    /// FinalizationRegistry cleanup functions waiting to run, oldest first (finalization.rs).
    #[allow(clippy::vec_box)]
    cleanups: RefCell<Vec<Box<Heap<*mut JSObject>>>>,
}

impl Roots {
    fn add_promise(&self, promise: *mut JSObject) -> PromiseId {
        let id = self.next_promise.get() + 1;
        self.next_promise.set(id);
        self.promises.borrow_mut().insert(id, Heap::boxed(promise));
        id
    }
}

// Fields drop in order: the op context (with the roots) first, then the runtime, then the job
// queue (the runtime no longer refers to it once destroyed), then the live count.
pub(crate) struct Engine {
    ops: Box<OpContext>,
    runtime: JsRuntime,
    _job_queue: jobs::JobQueue,
    _live: LiveEngine,
}

struct LiveEngine;

impl LiveEngine {
    fn new() -> LiveEngine {
        LIVE_ENGINES.fetch_add(1, Ordering::SeqCst);
        LiveEngine
    }
}

impl Drop for LiveEngine {
    fn drop(&mut self) {
        LIVE_ENGINES.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Engines alive in this process (on any thread).
static LIVE_ENGINES: AtomicUsize = AtomicUsize::new(0);

/// SpiderMonkey can be initialised once per process and never again after shutdown, so it is
/// initialised on first use and shut down at process exit. Shutting down matters: without it,
/// SpiderMonkey's static destructors run while its helper threads hold their locks, and the
/// process crashes on the way out.
fn engine_handle() -> anyhow::Result<JSEngineHandle> {
    static HANDLE: OnceLock<Result<JSEngineHandle, String>> = OnceLock::new();
    HANDLE
        .get_or_init(|| {
            let engine = JSEngine::init().map_err(|e| format!("{e:?}"))?;
            let handle = engine.handle();
            // Shut down through `shutdown_at_exit` instead (the wrapper would need every
            // handle dropped, and `HANDLE` lives forever).
            std::mem::forget(engine);
            // Registered after JS_Init, so it runs before SpiderMonkey's static destructors.
            unsafe { libc::atexit(shutdown_at_exit) };
            Ok(handle)
        })
        .clone()
        .map_err(|e| anyhow!("initialising SpiderMonkey: {e}"))
}

/// Every `Engine` must be dropped before the process exits; a live one makes shutdown unsafe,
/// and then it is skipped.
extern "C" fn shutdown_at_exit() {
    if LIVE_ENGINES.load(Ordering::SeqCst) == 0 {
        unsafe { mozjs::jsapi::JS_ShutDown() };
    }
}

unsafe extern "C" fn trace_roots(trc: *mut JSTracer, data: *mut c_void) {
    let roots = &*(data as *const Roots);
    roots.global.trace(trc);
    roots.hooks.trace(trc);
    // Not `borrow()`: GC never runs while these are being changed, and a tracer must not panic.
    for promise in (*roots.promises.as_ptr()).values() {
        promise.trace(trc);
    }
    for promise in (*roots.rejected.as_ptr()).iter() {
        promise.trace(trc);
    }
    for cleanup in (*roots.cleanups.as_ptr()).iter() {
        cleanup.trace(trc);
    }
}

impl Engine {
    pub(crate) fn new(registry: OpRegistry, state: OpState) -> anyhow::Result<Engine> {
        let mut runtime = JsRuntime::new(engine_handle()?);
        unsafe { crate::gc::apply(runtime.cx().raw_cx()) };
        let ops = Box::new(OpContext {
            registry,
            state: Rc::new(RefCell::new(state)),
            event_loop: Rc::new(EventLoop::new()?),
            roots: Roots::default(),
            exit_code: Cell::new(None),
        });
        let job_queue;
        unsafe {
            let raw = runtime.cx().raw_cx();
            job_queue = jobs::JobQueue::install(raw)?;
            // Error stacks in V8's form (`Name: message` then `    at fn (file:line:col)`), as
            // Node code reads and prints them.
            mozjs::jsapi::js::SetStackFormat(raw, mozjs::jsapi::js::StackFormat::V8);
            modules::install_hooks(runtime.rt());
            let mut options = RealmOptions::default();
            // Node has SharedArrayBuffer and Atomics (no cross-origin isolation to ask for).
            options.creationOptions_.sharedMemoryAndAtomics_ = true;
            options.creationOptions_.defineSharedArrayBufferConstructor_ = true;
            let obj = JS_NewGlobalObject(
                raw,
                &SIMPLE_GLOBAL_CLASS,
                ptr::null_mut(),
                OnNewGlobalHookOption::FireOnNewGlobalHook,
                &*options,
            );
            if obj.is_null() {
                bail!("could not create the JS global object");
            }
            ops.roots.global.set(obj);
            let roots = &ops.roots as *const Roots as *mut c_void;
            if !JS_AddExtraGCRootsTracer(raw, Some(trace_roots), roots) {
                bail!("could not root the JS global object");
            }
            JS_SetContextPrivate(raw, &*ops as *const OpContext as *mut c_void);
            jobs::track_rejections(raw, roots);
            finalization::install(raw, roots);
        }
        // From here on, `Drop` undoes the tracer, the context private and the tracker.
        let mut engine = Engine {
            ops,
            runtime,
            _job_queue: job_queue,
            _live: LiveEngine::new(),
        };
        let global = engine.global();
        let mut realm = AutoRealm::new(engine.runtime.cx(), global);
        if !unsafe { InitRealmStandardClasses(realm.raw_cx()) } {
            bail!("could not initialise the JS standard classes");
        }
        drop(realm);
        Ok(engine)
    }

    fn global(&self) -> NonNull<JSObject> {
        NonNull::new(self.ops.roots.global.get()).expect("global is set")
    }

    pub(crate) fn state(&self) -> Rc<RefCell<OpState>> {
        self.ops.state.clone()
    }

    pub(crate) fn event_loop(&self) -> Rc<EventLoop> {
        self.ops.event_loop.clone()
    }

    /// Evaluates `source`, a function expression `(ops, sources) => hooks`, calls it, and keeps
    /// the hooks object it returns for [`call_hook`](Self::call_hook).
    pub(crate) fn bootstrap(
        &mut self,
        source: &str,
        filename: &str,
        sources: &[(&str, &str)],
    ) -> Result<(), JsError> {
        let global = self.global();
        let OpContext {
            registry, roots, ..
        } = &*self.ops;
        let mut realm = AutoRealm::new(self.runtime.cx(), global);
        let cx: &mut JSContext = &mut realm;
        unsafe {
            let raw = cx.raw_cx();
            rooted!(in(raw) let global = global.as_ptr());
            rooted!(in(raw) let mut bootstrap = UndefinedValue());
            let filename = CString::new(filename).expect("no NUL in bootstrap filename");
            let options = CompileOptionsWrapper::new(cx, filename, 1);
            let mut text = transform_str_to_source_text(source);
            if !mozjs::jsapi::Evaluate2(raw, options.ptr, &mut text, bootstrap.handle_mut().into())
            {
                return Err(JsError::uncaught(take_exception(cx)));
            }

            rooted!(in(raw) let ops = make_ops_object(cx, registry));
            if ops.get().is_null() {
                return Err(JsError::uncaught(take_exception(cx)));
            }
            let sources = OpValue::Object(
                sources
                    .iter()
                    .map(|(k, v)| (k.to_string(), OpValue::String(v.to_string())))
                    .collect(),
            );
            rooted!(in(raw) let mut sources_val = UndefinedValue());
            if !from_op_value(cx, &sources, sources_val.handle_mut().into()) {
                return Err(JsError::uncaught(take_exception(cx)));
            }
            rooted!(in(raw) let args = mozjs::gc::ValueArray::<2>::new([ObjectValue(ops.get()), sources_val.get()]));
            rooted!(in(raw) let mut hooks = UndefinedValue());
            if !JS_CallFunctionValue(
                raw,
                global.handle().into(),
                bootstrap.handle().into(),
                &(&args).into(),
                hooks.handle_mut().into(),
            ) {
                return Err(JsError::uncaught(take_exception(cx)));
            }
            if !hooks.get().is_object() {
                return Err(JsError::uncaught(
                    "the bootstrap returned no hooks object".into(),
                ));
            }
            roots.hooks.set(hooks.get().to_object());
            Ok(())
        }
    }

    /// Calls `hooks[name](arg)` and returns its result. If it throws and the `onUncaughtException`
    /// hook handles the exception, the result is `undefined`.
    pub(crate) fn call_hook(&mut self, name: &str, arg: OpValue) -> Result<OpValue, JsError> {
        let global = self.global();
        let ctx = &*self.ops;
        let hooks = ctx.roots.hooks.get();
        if hooks.is_null() {
            return Err(JsError::uncaught(format!("{name}: no bootstrap hooks")));
        }
        let mut realm = AutoRealm::new(self.runtime.cx(), global);
        let cx: &mut JSContext = &mut realm;
        unsafe {
            let raw = cx.raw_cx();
            rooted!(in(raw) let hooks = hooks);
            rooted!(in(raw) let mut hook = UndefinedValue());
            let cname = CString::new(name).expect("no NUL in hook names");
            if !JS_GetProperty(
                raw,
                hooks.handle().into(),
                cname.as_ptr(),
                hook.handle_mut().into(),
            ) {
                return after_failure(cx, ctx).map(|()| OpValue::Undefined);
            }
            rooted!(in(raw) let mut arg_val = UndefinedValue());
            if !from_op_value(cx, &arg, arg_val.handle_mut().into()) {
                return after_failure(cx, ctx).map(|()| OpValue::Undefined);
            }
            rooted!(in(raw) let args = mozjs::gc::ValueArray::<1>::new([arg_val.get()]));
            rooted!(in(raw) let mut result = UndefinedValue());
            if !JS_CallFunctionValue(
                raw,
                hooks.handle().into(),
                hook.handle().into(),
                &(&args).into(),
                result.handle_mut().into(),
            ) || stopping(raw)
            {
                return after_failure(cx, ctx).map(|()| OpValue::Undefined);
            }
            match to_op_value(cx, result.handle().into()) {
                Ok(value) => Ok(value),
                Err(ConvertError::Pending) => after_failure(cx, ctx).map(|()| OpValue::Undefined),
                Err(ConvertError::Unsupported(msg)) => {
                    Err(JsError::uncaught(format!("{name} result: {msg}")))
                }
            }
        }
    }

    /// Whether the bootstrap returned a hook called `name`.
    fn has_hook(&mut self, name: &std::ffi::CStr) -> bool {
        let global = self.global();
        let hooks = self.ops.roots.hooks.get();
        if hooks.is_null() {
            return false;
        }
        let mut realm = AutoRealm::new(self.runtime.cx(), global);
        let cx: &mut JSContext = &mut realm;
        unsafe {
            let raw = cx.raw_cx();
            rooted!(in(raw) let hooks = hooks);
            rooted!(in(raw) let mut hook = UndefinedValue());
            let found = JS_GetProperty(
                raw,
                hooks.handle().into(),
                name.as_ptr(),
                hook.handle_mut().into(),
            );
            JS_ClearPendingException(raw);
            found && hook.get().is_object()
        }
    }

    /// Resolves or rejects the promise of async op `id`.
    pub(crate) fn settle(
        &mut self,
        id: PromiseId,
        result: Result<OpValue, OpError>,
    ) -> Result<(), JsError> {
        let global = self.global();
        let Some(promise) = self.ops.roots.promises.borrow_mut().remove(&id) else {
            return Ok(());
        };
        let ctx = &*self.ops;
        let mut realm = AutoRealm::new(self.runtime.cx(), global);
        unsafe {
            if jobs::settle(&mut realm, &promise, result) {
                Ok(())
            } else {
                after_failure(&mut realm, ctx)
            }
        }
    }

    /// The checkpoint after each macrotask: the bootstrap's `processTicksAndRejections` hook,
    /// which runs `process.nextTick` callbacks and promise jobs in Node's order and reports
    /// unhandled rejections. Without that hook (engine tests), it runs every queued job, then
    /// fails with the first rejection still unhandled.
    pub(crate) fn checkpoint(&mut self) -> Result<(), JsError> {
        let result = self.run_checkpoint();
        // The end of the checkpoint ends the synchronous run that WeakRef targets are kept alive
        // for (ECMAScript's ClearKeptObjects, which V8 does after each microtask checkpoint).
        unsafe { ClearKeptObjects(self.runtime.cx().raw_cx()) };
        result
    }

    fn run_checkpoint(&mut self) -> Result<(), JsError> {
        if self.has_hook(c"processTicksAndRejections") {
            return self
                .call_hook("processTicksAndRejections", OpValue::Undefined)
                .map(drop);
        }
        let global = self.global();
        let ctx = &*self.ops;
        let mut realm = AutoRealm::new(self.runtime.cx(), global);
        unsafe {
            if !jobs::run_microtasks(realm.raw_cx()) {
                return after_failure(&mut realm, ctx);
            }
            let rejected = jobs::take_rejected(&ctx.roots);
            match rejected.first() {
                Some(promise) => Err(JsError::uncaught(jobs::unhandled_rejection(
                    &mut realm, promise,
                ))),
                None => Ok(()),
            }
        }
    }
}

impl Engine {
    /// Whether FinalizationRegistry cleanups are waiting to run.
    pub(crate) fn has_cleanups(&self) -> bool {
        !self.ops.roots.cleanups.borrow().is_empty()
    }

    /// Runs the FinalizationRegistry cleanups queued so far, each as a task of its own followed by
    /// a checkpoint. An exception one throws is an uncaught exception, as in Node.
    pub(crate) fn run_cleanups(&mut self) -> Result<(), JsError> {
        // Only those queued before this phase. Each stays in the traced `cleanups` until it is
        // moved into a stack root just before its call: a cleanup can run a GC, and a function
        // still waiting may belong to a registry that is no longer reachable.
        let queued = self.ops.roots.cleanups.borrow().len();
        for _ in 0..queued {
            let global = self.global();
            let ctx = &*self.ops;
            let mut realm = AutoRealm::new(self.runtime.cx(), global);
            let cx: &mut JSContext = &mut realm;
            unsafe {
                let raw = cx.raw_cx();
                rooted!(in(raw) let this = global.as_ptr());
                rooted!(in(raw) let mut fun = UndefinedValue());
                {
                    let mut cleanups = ctx.roots.cleanups.borrow_mut();
                    if cleanups.is_empty() {
                        break;
                    }
                    // No GC can run between taking it out and rooting it.
                    let cleanup = cleanups.remove(0);
                    fun.set(ObjectValue(cleanup.get()));
                }
                rooted!(in(raw) let mut result = UndefinedValue());
                if !JS_CallFunctionValue(
                    raw,
                    this.handle().into(),
                    fun.handle().into(),
                    &HandleValueArray::empty(),
                    result.handle_mut().into(),
                ) || stopping(raw)
                {
                    after_failure(cx, ctx)?;
                }
            }
            drop(realm);
            self.checkpoint()?;
        }
        Ok(())
    }
}

impl Engine {
    pub(crate) fn gc_parameter(&mut self, key: crate::gc::GcKey) -> u32 {
        unsafe { crate::gc::parameter(self.runtime.cx().raw_cx(), key) }
    }
}

#[cfg(test)]
impl Engine {
    /// A full, non-incremental GC, to check what Rust holds is rooted.
    pub(crate) fn gc(&mut self) {
        unsafe {
            let raw = self.runtime.cx().raw_cx();
            mozjs::jsapi::JS_GC(raw, mozjs::jsapi::GCReason::API);
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        unsafe {
            let raw = self.runtime.cx().raw_cx();
            jobs::untrack_rejections(raw);
            finalization::uninstall(raw);
            JS_SetContextPrivate(raw, ptr::null_mut());
            JS_RemoveExtraGCRootsTracer(
                raw,
                Some(trace_roots),
                &self.ops.roots as *const Roots as *mut c_void,
            );
        }
    }
}

/// `{ <op name>: function, ..., compileFunction, <module primitives> }`. Null with an exception pending on failure.
unsafe fn make_ops_object(cx: &mut JSContext, registry: &OpRegistry) -> *mut JSObject {
    let raw = cx.raw_cx();
    rooted!(in(raw) let obj = JS_NewPlainObject(raw));
    if obj.get().is_null() {
        return ptr::null_mut();
    }
    let sync = registry
        .sync_ops()
        .iter()
        .enumerate()
        .map(|(i, (name, _))| (*name, op_native as NativeFn, Some(i as i32)));
    let async_ = registry
        .async_ops()
        .iter()
        .enumerate()
        .map(|(i, (name, _, _))| (*name, async_op_native as NativeFn, Some(i as i32)));
    let engine = std::iter::once(("compileFunction", compile_function as NativeFn))
        .chain(modules::NATIVES.iter().copied())
        .chain(host::NATIVES.iter().copied())
        .chain(clone::NATIVES.iter().copied())
        .chain(finalization::NATIVES.iter().copied())
        .map(|(name, native)| (name, native, None));
    let natives = sync.chain(async_).chain(engine);
    rooted!(in(raw) let mut fun = UndefinedValue());
    for (name, native, slot) in natives {
        let cname = CString::new(name).expect("no NUL in op names");
        let f = NewFunctionWithReserved(raw, Some(native), 0, 0, cname.as_ptr());
        if f.is_null() {
            return ptr::null_mut();
        }
        let f = JS_GetFunctionObject(f);
        if let Some(index) = slot {
            SetFunctionNativeReserved(f, 0, &Int32Value(index));
        }
        fun.set(ObjectValue(f));
        if !JS_DefineProperty(
            raw,
            obj.handle().into(),
            cname.as_ptr(),
            fun.handle().into(),
            JSPROP_ENUMERATE as u32,
        ) {
            return ptr::null_mut();
        }
    }
    obj.get()
}

type NativeFn = unsafe extern "C" fn(*mut RawJSContext, u32, *mut Value) -> bool;

unsafe fn report(raw: *mut RawJSContext, message: &str) {
    let message = CString::new(message.replace('\0', "\\0")).unwrap();
    JS_ReportErrorUTF8(raw, c"%s".as_ptr(), message.as_ptr());
}

/// Runs a catch-unwind-wrapped native body; a panic becomes a JS error instead of an abort.
unsafe fn guarded(raw: *mut RawJSContext, name: &str, body: impl FnOnce() -> bool) -> bool {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(body)) {
        Ok(ok) => ok,
        Err(panic) => {
            let what = panic
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| panic.downcast_ref::<String>().cloned())
                .unwrap_or_default();
            report(raw, &format!("internal error in {name}: {what}"));
            false
        }
    }
}

/// An op's arguments as `OpValue`s, or `None` with an exception pending.
unsafe fn op_args(raw: *mut RawJSContext, name: &str, args: &CallArgs) -> Option<Vec<OpValue>> {
    let mut cx = JSContext::from_ptr(NonNull::new(raw).unwrap());
    let mut values = Vec::with_capacity(args.argc_ as usize);
    for i in 0..args.argc_ {
        match to_op_value(&mut cx, args.get(i)) {
            Ok(v) => values.push(v),
            Err(ConvertError::Pending) => return None,
            Err(ConvertError::Unsupported(msg)) => {
                report(raw, &format!("ops.{name}: argument {i}: {msg}"));
                return None;
            }
        }
    }
    Some(values)
}

/// The native behind every sync op; reserved slot 0 holds the op's index in the registry.
unsafe extern "C" fn op_native(raw: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    let args = CallArgs::from_vp(vp, argc);
    let index = (*GetFunctionNativeReserved(args.callee(), 0)).to_int32() as usize;
    let ctx = &*(JS_GetContextPrivate(raw) as *const OpContext);
    let (name, op) = ctx.registry.sync_ops()[index];
    guarded(raw, name, || {
        let Some(values) = op_args(raw, name, &args) else {
            return false;
        };
        let mut cx = JSContext::from_ptr(NonNull::new(raw).unwrap());
        let result = {
            let _tokio = ctx.event_loop.enter();
            op(&mut ctx.state.borrow_mut(), values)
        };
        match result {
            Ok(value) => from_op_value(&mut cx, &value, args.rval()),
            Err(err) => {
                rooted!(in(raw) let mut thrown = UndefinedValue());
                if from_op_value(&mut cx, &err.to_op_value(), thrown.handle_mut().into()) {
                    JS_SetPendingException(
                        raw,
                        thrown.handle().into(),
                        ExceptionStackBehavior::Capture,
                    );
                }
                false
            }
        }
    })
}

/// The native behind every async op: returns a new promise and spawns the op's future, whose
/// result the event loop settles the promise with. Slot 0 holds the op's index.
unsafe extern "C" fn async_op_native(raw: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    let args = CallArgs::from_vp(vp, argc);
    let index = (*GetFunctionNativeReserved(args.callee(), 0)).to_int32() as usize;
    let ctx = &*(JS_GetContextPrivate(raw) as *const OpContext);
    let (name, op, weak) = ctx.registry.async_ops()[index];
    guarded(raw, name, || {
        let Some(values) = op_args(raw, name, &args) else {
            return false;
        };
        let promise = jobs::new_promise(raw);
        if promise.is_null() {
            return false;
        }
        rooted!(in(raw) let promise = promise);
        let id = ctx.roots.add_promise(promise.get());
        let state = ctx.state.clone();
        ctx.event_loop
            .spawn(id, name, weak, move || op(state, values));
        args.rval().set(ObjectValue(promise.get()));
        true
    })
}

/// `compileFunction(source, filename, params)`: compiles `source` as the body of a function in
/// the global scope, with `filename` and line 1 in its stack frames.
unsafe extern "C" fn compile_function(raw: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    let args = CallArgs::from_vp(vp, argc);
    guarded(raw, "compileFunction", || {
        let mut cx = JSContext::from_ptr(NonNull::new(raw).unwrap());
        let mut values = Vec::with_capacity(3);
        for i in 0..3 {
            match to_op_value(&mut cx, args.get(i)) {
                // A getter threw: keep its exception.
                Err(ConvertError::Pending) => return false,
                other => values.push(other.ok()),
            }
        }
        let (
            Some(OpValue::String(source)),
            Some(OpValue::String(filename)),
            Some(OpValue::Array(params)),
        ) = (values[0].take(), values[1].take(), values[2].take())
        else {
            report(
                raw,
                "compileFunction(source: string, filename: string, params: string[])",
            );
            return false;
        };
        let mut names = Vec::with_capacity(params.len());
        for p in params {
            match p {
                OpValue::String(s) if !s.contains('\0') => names.push(CString::new(s).unwrap()),
                _ => {
                    report(raw, "compileFunction: params must be identifiers");
                    return false;
                }
            }
        }
        let name_ptrs: Vec<*const c_char> = names.iter().map(|n| n.as_ptr()).collect();
        let Ok(filename) = CString::new(filename) else {
            report(raw, "compileFunction: filename contains NUL");
            return false;
        };
        let chain = EnvironmentChain::new(&mut cx, SupportUnscopables::No);
        // SpiderMonkey puts the generated `function (params) {` header on the options' line and
        // the body on the next, so line 0 makes the body's first line 1.
        let options = CompileOptionsWrapper::new(&cx, filename, 0);
        let units: Vec<u16> = source.encode_utf16().collect();
        let mut text = transform_u16_to_source_text(&units);
        let fun = CompileFunction(
            raw,
            chain.get(),
            options.ptr,
            ptr::null(),
            name_ptrs.len() as u32,
            name_ptrs.as_ptr(),
            &mut text,
        );
        if fun.is_null() {
            return false;
        }
        args.rval().set(ObjectValue(JS_GetFunctionObject(fun)));
        true
    })
}

#[cfg(test)]
mod tests;
