//! `structuredClone(value, transfer)` on `ops`: SpiderMonkey's structured clone, written with
//! `JS_WriteStructuredClone` and read back with `JS_ReadStructuredClone` in the same realm.
//! `transfer` is `undefined` or an array of the objects to transfer (ArrayBuffers).
//!
//! A value that cannot be cloned (a function, a symbol, a host object) throws a plain
//! `{ dataCloneError: message }` object, which `internal/web/structured_clone.js` turns into a
//! `DOMException` named `DataCloneError`. Exceptions a getter throws on the way propagate as is.

use std::ffi::{c_char, c_void, CStr};
use std::ptr::NonNull;

use mozjs::context::{JSContext, RawJSContext};
use mozjs::jsapi::{
    CallArgs, CloneDataPolicy, ExceptionStackBehavior, JSStructuredCloneCallbacks,
    JS_ReadStructuredClone, JS_SetPendingException, JS_WriteStructuredClone, StructuredCloneScope,
    Value, JS_STRUCTURED_CLONE_VERSION,
};
use mozjs::jsval::UndefinedValue;
use mozjs::rooted;
use mozjs::rust::JSAutoStructuredCloneBufferWrapper;

use super::convert::from_op_value;
use super::{guarded, NativeFn};
use crate::ops::OpValue;

pub(super) const NATIVES: &[(&str, NativeFn)] = &[("structuredClone", structured_clone)];

/// Only `reportError`: SpiderMonkey clones the standard types itself, and anything else (no
/// `write` callback) is a data clone error.
static CALLBACKS: JSStructuredCloneCallbacks = JSStructuredCloneCallbacks {
    read: None,
    write: None,
    reportError: Some(report_error),
    readTransfer: None,
    writeTransfer: None,
    freeTransfer: None,
    canTransfer: None,
    sabCloned: None,
};

/// Records SpiderMonkey's message in the closure (`*mut Option<String>`) instead of throwing.
unsafe extern "C" fn report_error(
    _: *mut RawJSContext,
    _errorid: u32,
    closure: *mut c_void,
    message: *const c_char,
) {
    let error = &mut *(closure as *mut Option<String>);
    let text = if message.is_null() {
        String::new()
    } else {
        CStr::from_ptr(message).to_string_lossy().into_owned()
    };
    *error = Some(text);
}

unsafe extern "C" fn structured_clone(raw: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    let args = CallArgs::from_vp(vp, argc);
    guarded(raw, "structuredClone", || {
        let scope = StructuredCloneScope::SameProcess;
        let policy = CloneDataPolicy {
            allowIntraClusterClonableSharedObjects_: false,
            allowSharedMemoryObjects_: false,
        };
        let buffer = JSAutoStructuredCloneBufferWrapper::new(scope, &CALLBACKS);
        let data = &mut (*buffer.as_raw_ptr()).data_;
        let mut error: Option<String> = None;
        let closure = &mut error as *mut Option<String> as *mut c_void;
        rooted!(in(raw) let mut result = UndefinedValue());
        let ok = JS_WriteStructuredClone(
            raw,
            args.get(0),
            data,
            scope,
            &policy,
            &CALLBACKS,
            closure,
            args.get(1),
        ) && JS_ReadStructuredClone(
            raw,
            data,
            JS_STRUCTURED_CLONE_VERSION,
            scope,
            result.handle_mut().into(),
            &policy,
            &CALLBACKS,
            closure,
        );
        if ok {
            args.rval().set(result.get());
            return true;
        }
        if let Some(message) = error {
            let thrown = OpValue::Object(vec![("dataCloneError".into(), OpValue::String(message))]);
            let mut cx = JSContext::from_ptr(NonNull::new(raw).unwrap());
            rooted!(in(raw) let mut value = UndefinedValue());
            if from_op_value(&mut cx, &thrown, value.handle_mut().into()) {
                JS_SetPendingException(raw, value.handle().into(), ExceptionStackBehavior::Capture);
            }
        }
        false
    })
}
