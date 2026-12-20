//! ES modules: SpiderMonkey's module hooks and the module primitives `internal/loader.js` uses.
//!
//! SpiderMonkey 153 has one load hook (`JS::SetModuleLoadHook`, the spec's
//! HostLoadImportedModule) for static imports and `import()`; it replaces the older resolve and
//! dynamic-import hooks. The hook asks the bootstrap hook
//! `importModule(specifier, referrer, dynamic)` for the module record and finishes the load at
//! once: loading is synchronous, as in Node.
//!
//! - Static imports: `moduleLink(module)` loads the graph (`LoadRequestedModules`, which calls the
//!   hook for every import), then links it (`ModuleLink`).
//! - `import()` (`dynamic` true): `importModule` must load the record's graph itself
//!   (`moduleLoad(module)`), as SpiderMonkey goes straight on to link and evaluate it in a
//!   promise job.
//! - `import.meta` is filled by the bootstrap hook `importMeta(module, meta)`
//!   (`JS::SetModuleMetadataHook`).
//!
//! The primitives on `ops`: `compileModule(source, filename)`,
//! `compileJsonModule(source, filename)`, `moduleLoad(module)`, `moduleLink(module)`, `moduleEvaluate(module)` (the
//! evaluation promise, from `ModuleEvaluate`), `moduleNamespace(module)`, and
//! `promiseState(promise)` / `promiseResult(promise)` to see synchronously whether evaluation
//! finished, and `promiseMarkHandled(promise)` (`SetAnyPromiseIsHandled`).

use std::ffi::{CStr, CString};
use std::ptr::{self, NonNull};

use mozjs::context::{JSContext, RawJSContext};
use mozjs::glue::JS_GetPromiseResult;
use mozjs::jsapi::{
    CallArgs, ColumnNumberOneOrigin, CompileJsonModule, CompileModule, ExceptionStackBehavior,
    FinishLoadingImportedModule, GetModuleNamespace, GetModuleRequestSpecifier, GetPromiseState,
    Handle, HandleObject, HandleValue, HandleValueArray, IsPromiseObject, JSObject, JSRuntime,
    JSScript, JS_CallFunctionValue, JS_DefineProperty, JS_GetContextPrivate, JS_GetProperty,
    JS_GetScriptFilename, JS_HasOwnProperty, JS_NewPlainObject, JS_SetPendingException,
    LoadRequestedModules, ModuleEvaluate, ModuleLink, PromiseState, SetAnyPromiseIsHandled,
    SetModuleLoadHook, SetModuleMetadataHook, Value, JSPROP_ENUMERATE,
};
use mozjs::jsval::{BooleanValue, NullValue, ObjectValue, StringValue, UndefinedValue};
use mozjs::rooted;
use mozjs::rust::{get_object_class, transform_u16_to_source_text, CompileOptionsWrapper};

use super::convert::{from_op_value, to_op_value, ConvertError};
use super::uncaught::stopping;
use super::{guarded, report, NativeFn, OpContext};
use crate::ops::OpValue;

/// The module primitives added to `ops`.
pub(super) const NATIVES: &[(&str, NativeFn)] = &[
    ("compileModule", compile_module),
    ("compileJsonModule", compile_json_module),
    ("moduleLoad", module_load),
    ("moduleLink", module_link),
    ("moduleEvaluate", module_evaluate),
    ("moduleNamespace", module_namespace),
    ("promiseState", promise_state),
    ("promiseResult", promise_result),
    ("promiseMarkHandled", promise_mark_handled),
];

pub(super) unsafe fn install_hooks(rt: *mut JSRuntime) {
    SetModuleLoadHook(rt, Some(load_hook));
    SetModuleMetadataHook(rt, Some(metadata_hook));
}

/// `args[0]` and `args[1]` as strings, or `None` with an exception pending.
unsafe fn two_strings(
    raw: *mut RawJSContext,
    args: &CallArgs,
    usage: &str,
) -> Option<(String, String)> {
    let mut cx = JSContext::from_ptr(NonNull::new(raw).unwrap());
    let mut strings = Vec::with_capacity(2);
    for i in 0..2 {
        match to_op_value(&mut cx, args.get(i)) {
            Ok(OpValue::String(s)) => strings.push(s),
            Err(ConvertError::Pending) => return None,
            _ => {
                report(raw, usage);
                return None;
            }
        }
    }
    let filename = strings.pop().unwrap();
    Some((strings.pop().unwrap(), filename))
}

/// Whether `obj` is a module record. The module APIs assume one and crash on anything else.
unsafe fn is_module(obj: *mut JSObject) -> bool {
    let class = get_object_class(obj);
    !class.is_null() && CStr::from_ptr((*class).name) == c"Module"
}

/// `args[0]` as a module record, or `None` with an exception pending.
unsafe fn module_arg(raw: *mut RawJSContext, args: &CallArgs, name: &str) -> Option<*mut JSObject> {
    let value = *args.get(0).ptr;
    if value.is_object() && is_module(value.to_object()) {
        Some(value.to_object())
    } else {
        report(
            raw,
            &format!("{name}: the argument must be a module record"),
        );
        None
    }
}

/// `args[0]` as a promise, or `None` with an exception pending.
unsafe fn promise_arg(
    raw: *mut RawJSContext,
    args: &CallArgs,
    name: &str,
) -> Option<*mut JSObject> {
    let value = *args.get(0).ptr;
    if value.is_object() {
        rooted!(in(raw) let obj = value.to_object());
        if IsPromiseObject(obj.handle().into()) {
            return Some(obj.get());
        }
    }
    report(raw, &format!("{name}: the argument must be a promise"));
    None
}

type Compile = unsafe extern "C" fn(
    *mut RawJSContext,
    *const mozjs::jsapi::ReadOnlyCompileOptions,
    *mut mozjs::jsapi::SourceText<u16>,
) -> *mut JSObject;

/// `compileModule(source, filename)` and `compileJsonModule(source, filename)`.
unsafe fn compile(
    raw: *mut RawJSContext,
    argc: u32,
    vp: *mut Value,
    name: &str,
    compile: Compile,
) -> bool {
    let args = CallArgs::from_vp(vp, argc);
    guarded(raw, name, || {
        let Some((source, filename)) = two_strings(
            raw,
            &args,
            &format!("{name}(source: string, filename: string)"),
        ) else {
            return false;
        };
        let Ok(filename) = CString::new(filename) else {
            report(raw, &format!("{name}: filename contains NUL"));
            return false;
        };
        let cx = JSContext::from_ptr(NonNull::new(raw).unwrap());
        let options = CompileOptionsWrapper::new(&cx, filename, 1);
        let units: Vec<u16> = source.encode_utf16().collect();
        let mut text = transform_u16_to_source_text(&units);
        let module = compile(raw, options.ptr, &mut text);
        if module.is_null() {
            return false;
        }
        args.rval().set(ObjectValue(module));
        true
    })
}

unsafe extern "C" fn compile_module(raw: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    compile(raw, argc, vp, "compileModule", CompileModule)
}

unsafe extern "C" fn compile_json_module(
    raw: *mut RawJSContext,
    argc: u32,
    vp: *mut Value,
) -> bool {
    compile(raw, argc, vp, "compileJsonModule", CompileJsonModule)
}

/// Loads the graph under `module`: every import, recursively, through [`load_hook`]. Our hook
/// finishes each load before returning, so the graph is loaded (or has failed) when this
/// returns. `false` with the load error pending on failure.
unsafe fn load_graph(raw: *mut RawJSContext, module: HandleObject) -> bool {
    // The callbacks report through this object: `{ error }` on failure.
    rooted!(in(raw) let outcome = JS_NewPlainObject(raw));
    if outcome.get().is_null() {
        return false;
    }
    rooted!(in(raw) let outcome_val = ObjectValue(outcome.get()));
    if !LoadRequestedModules(
        raw,
        module,
        outcome_val.handle().into(),
        Some(graph_loaded),
        Some(graph_failed),
    ) || stopping(raw)
    {
        return false;
    }
    let mut failed = false;
    if !JS_HasOwnProperty(raw, outcome.handle().into(), c"error".as_ptr(), &mut failed) {
        return false;
    }
    if failed {
        rooted!(in(raw) let mut error = UndefinedValue());
        if JS_GetProperty(
            raw,
            outcome.handle().into(),
            c"error".as_ptr(),
            error.handle_mut().into(),
        ) {
            JS_SetPendingException(
                raw,
                error.handle().into(),
                ExceptionStackBehavior::DoNotCapture,
            );
        }
        return false;
    }
    true
}

unsafe extern "C" fn graph_loaded(_: *mut RawJSContext, _: HandleValue) -> bool {
    true
}

unsafe extern "C" fn graph_failed(
    raw: *mut RawJSContext,
    outcome: HandleValue,
    error: HandleValue,
) -> bool {
    rooted!(in(raw) let outcome = (*outcome.ptr).to_object());
    JS_DefineProperty(
        raw,
        outcome.handle().into(),
        c"error".as_ptr(),
        error,
        JSPROP_ENUMERATE as u32,
    )
}

/// `moduleLoad(module)`: loads the module's graph.
unsafe extern "C" fn module_load(raw: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    let args = CallArgs::from_vp(vp, argc);
    guarded(raw, "moduleLoad", || {
        let Some(module) = module_arg(raw, &args, "moduleLoad") else {
            return false;
        };
        rooted!(in(raw) let module = module);
        if !load_graph(raw, module.handle().into()) {
            return false;
        }
        args.rval().set(UndefinedValue());
        true
    })
}

/// `moduleLink(module)`: loads the module's graph, then links it.
unsafe extern "C" fn module_link(raw: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    let args = CallArgs::from_vp(vp, argc);
    guarded(raw, "moduleLink", || {
        let Some(module) = module_arg(raw, &args, "moduleLink") else {
            return false;
        };
        rooted!(in(raw) let module = module);
        if !load_graph(raw, module.handle().into()) || !ModuleLink(raw, module.handle().into()) {
            return false;
        }
        args.rval().set(UndefinedValue());
        true
    })
}

/// `moduleEvaluate(module)`: evaluates a linked module and returns its evaluation promise, which
/// is already settled unless the graph has top-level `await`.
unsafe extern "C" fn module_evaluate(raw: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    let args = CallArgs::from_vp(vp, argc);
    guarded(raw, "moduleEvaluate", || {
        let Some(module) = module_arg(raw, &args, "moduleEvaluate") else {
            return false;
        };
        rooted!(in(raw) let module = module);
        rooted!(in(raw) let mut promise = UndefinedValue());
        // SpiderMonkey turns `terminate` in module code into a rejected evaluation promise;
        // `stopping` keeps it a stop.
        if !ModuleEvaluate(raw, module.handle().into(), promise.handle_mut().into())
            || stopping(raw)
        {
            return false;
        }
        args.rval().set(promise.get());
        true
    })
}

unsafe extern "C" fn module_namespace(raw: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    let args = CallArgs::from_vp(vp, argc);
    guarded(raw, "moduleNamespace", || {
        let Some(module) = module_arg(raw, &args, "moduleNamespace") else {
            return false;
        };
        rooted!(in(raw) let module = module);
        let namespace = GetModuleNamespace(raw, module.handle().into());
        if namespace.is_null() {
            return false;
        }
        args.rval().set(ObjectValue(namespace));
        true
    })
}

/// `promiseState(promise)`: `'pending'`, `'fulfilled'` or `'rejected'`.
unsafe extern "C" fn promise_state(raw: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    let args = CallArgs::from_vp(vp, argc);
    guarded(raw, "promiseState", || {
        let Some(promise) = promise_arg(raw, &args, "promiseState") else {
            return false;
        };
        rooted!(in(raw) let promise = promise);
        let state = match GetPromiseState(promise.handle().into()) {
            PromiseState::Pending => "pending",
            PromiseState::Fulfilled => "fulfilled",
            PromiseState::Rejected => "rejected",
        };
        let mut cx = JSContext::from_ptr(NonNull::new(raw).unwrap());
        from_op_value(&mut cx, &OpValue::String(state.into()), args.rval())
    })
}

/// `promiseResult(promise)`: the value or reason of a settled promise.
unsafe extern "C" fn promise_result(raw: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    let args = CallArgs::from_vp(vp, argc);
    guarded(raw, "promiseResult", || {
        let Some(promise) = promise_arg(raw, &args, "promiseResult") else {
            return false;
        };
        rooted!(in(raw) let promise = promise);
        JS_GetPromiseResult(promise.handle().into(), args.rval());
        true
    })
}

/// `promiseMarkHandled(promise)`: a rejection of `promise` is no longer unhandled (and so not
/// fatal), without adding a reaction through the user-replaceable `Promise.prototype.then`.
unsafe extern "C" fn promise_mark_handled(
    raw: *mut RawJSContext,
    argc: u32,
    vp: *mut Value,
) -> bool {
    let args = CallArgs::from_vp(vp, argc);
    guarded(raw, "promiseMarkHandled", || {
        let Some(promise) = promise_arg(raw, &args, "promiseMarkHandled") else {
            return false;
        };
        rooted!(in(raw) let promise = promise);
        if !SetAnyPromiseIsHandled(raw, promise.handle().into()) {
            return false;
        }
        args.rval().set(UndefinedValue());
        true
    })
}

/// Calls bootstrap hook `name` with `args` into `rval`. `false` with an exception pending.
unsafe fn call_hook(
    raw: *mut RawJSContext,
    name: &CStr,
    args: &HandleValueArray,
    rval: mozjs::jsapi::MutableHandleValue,
) -> bool {
    let ctx = &*(JS_GetContextPrivate(raw) as *const OpContext);
    rooted!(in(raw) let hooks = ctx.roots.hooks.get());
    if hooks.get().is_null() {
        report(raw, "modules cannot load before the bootstrap has run");
        return false;
    }
    rooted!(in(raw) let mut hook = UndefinedValue());
    JS_GetProperty(
        raw,
        hooks.handle().into(),
        name.as_ptr(),
        hook.handle_mut().into(),
    ) && JS_CallFunctionValue(raw, hooks.handle().into(), hook.handle().into(), args, rval)
}

/// HostLoadImportedModule: `importModule(specifier, referrerFilename | null, dynamic)` gives the
/// module record. `dynamic` is true for `import()` (the payload is its promise); `importModule`
/// then loads the record's graph too. Returning `false` with an exception pending fails the
/// import with it.
unsafe extern "C" fn load_hook(
    raw: *mut RawJSContext,
    referrer: Handle<*mut JSScript>,
    request: HandleObject,
    _host_defined: HandleValue,
    payload: HandleValue,
    _line: u32,
    _column: ColumnNumberOneOrigin,
) -> bool {
    guarded(raw, "the module load hook", || {
        let specifier = GetModuleRequestSpecifier(raw, request);
        if specifier.is_null() {
            return false;
        }
        rooted!(in(raw) let specifier = specifier);
        rooted!(in(raw) let mut filename = NullValue());
        let script = *referrer.ptr;
        let name = if script.is_null() {
            ptr::null()
        } else {
            JS_GetScriptFilename(script)
        };
        if !name.is_null() {
            let name = CStr::from_ptr(name).to_string_lossy().into_owned();
            let mut cx = JSContext::from_ptr(NonNull::new(raw).unwrap());
            if !from_op_value(
                &mut cx,
                &OpValue::String(name),
                filename.handle_mut().into(),
            ) {
                return false;
            }
        }
        rooted!(in(raw) let payload_obj = (*payload.ptr).to_object());
        let dynamic = IsPromiseObject(payload_obj.handle().into());
        rooted!(in(raw) let args = mozjs::gc::ValueArray::<3>::new([
            StringValue(&*specifier.get()),
            filename.get(),
            BooleanValue(dynamic),
        ]));
        rooted!(in(raw) let mut result = UndefinedValue());
        if !call_hook(
            raw,
            c"importModule",
            &(&args).into(),
            result.handle_mut().into(),
        ) {
            return false;
        }
        if !result.get().is_object() || !is_module(result.get().to_object()) {
            report(raw, "importModule did not return a module record");
            return false;
        }
        rooted!(in(raw) let module = result.get().to_object());
        FinishLoadingImportedModule(
            raw,
            referrer,
            request,
            payload,
            module.handle().into(),
            true,
        )
    })
}

/// HostGetImportMetaProperties: `importMeta(module, meta)` fills `import.meta`.
unsafe extern "C" fn metadata_hook(
    raw: *mut RawJSContext,
    module: HandleObject,
    meta: HandleObject,
) -> bool {
    guarded(raw, "the import.meta hook", || {
        rooted!(in(raw) let args = mozjs::gc::ValueArray::<2>::new([
            ObjectValue(*module.ptr),
            ObjectValue(*meta.ptr),
        ]));
        rooted!(in(raw) let mut result = UndefinedValue());
        call_hook(
            raw,
            c"importMeta",
            &(&args).into(),
            result.handle_mut().into(),
        )
    })
}
