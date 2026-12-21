//! `structuredClone(value, transfer)` on `ops`: SpiderMonkey's structured clone, written with
//! `JS_WriteStructuredClone` and read back with `JS_ReadStructuredClone` in the same realm.
//! `transfer` is `undefined` or an array of the objects to transfer (ArrayBuffers).
//!
//! A value that cannot be cloned (a function, a symbol, a host object) throws a plain
//! `{ dataCloneError: message }` object, which `internal/web/structured_clone.js` turns into a
//! `DOMException` named `DataCloneError`. Exceptions a getter throws on the way propagate as is.

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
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

use super::convert::{from_op_value, to_op_value};
use super::{guarded, NativeFn};
use crate::ops::OpValue;

pub(super) const NATIVES: &[(&str, NativeFn)] = &[
    ("structuredClone", structured_clone),
    ("cloneSerialize", clone_serialize),
    ("cloneDeserialize", clone_deserialize),
];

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
            &NO_SHARING,
            &CALLBACKS,
            closure,
            args.get(1),
        ) && JS_ReadStructuredClone(
            raw,
            data,
            JS_STRUCTURED_CLONE_VERSION,
            scope,
            result.handle_mut().into(),
            &NO_SHARING,
            &CALLBACKS,
            closure,
        );
        if ok {
            args.rval().set(result.get());
            return true;
        }
        throw_clone_error(raw, error);
        false
    })
}

/// Throws `{ dataCloneError: message }`, the object `internal/web/structured_clone.js` turns into a
/// `DOMException`. A plain pending exception (a getter that threw) stays as it is.
unsafe fn throw_clone_error(raw: *mut RawJSContext, error: Option<String>) {
    if let Some(message) = error {
        let thrown = OpValue::Object(vec![("dataCloneError".into(), OpValue::String(message))]);
        let mut cx = JSContext::from_ptr(NonNull::new(raw).unwrap());
        rooted!(in(raw) let mut value = UndefinedValue());
        if from_op_value(&mut cx, &thrown, value.handle_mut().into()) {
            JS_SetPendingException(raw, value.handle().into(), ExceptionStackBehavior::Capture);
        }
    }
}

const NO_SHARING: CloneDataPolicy = CloneDataPolicy {
    allowIntraClusterClonableSharedObjects_: false,
    allowSharedMemoryObjects_: false,
};

/// `cloneSerialize(value) -> string`: the structured clone bytes of `value` as standard base64.
/// The scope is `DifferentProcess`, so another runtime in this process can read them. The string
/// is created as Latin1 (base64 is ASCII), straight from the encoded bytes.
unsafe extern "C" fn clone_serialize(raw: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    let args = CallArgs::from_vp(vp, argc);
    guarded(raw, "cloneSerialize", || {
        let scope = StructuredCloneScope::DifferentProcess;
        let mut error: Option<String> = None;
        let closure = &mut error as *mut Option<String> as *mut c_void;
        rooted!(in(raw) let transfer = UndefinedValue());
        let encoded = {
            let buffer = JSAutoStructuredCloneBufferWrapper::new(scope, &CALLBACKS);
            let data = &mut (*buffer.as_raw_ptr()).data_;
            let ok = JS_WriteStructuredClone(
                raw,
                args.get(0),
                data,
                scope,
                &NO_SHARING,
                &CALLBACKS,
                closure,
                transfer.handle().into(),
            );
            if !ok {
                throw_clone_error(raw, error);
                return false;
            }
            // The glue only offers the whole buffer as one copy; encode into an exactly sized
            // vector and free the clone buffer and the copy before the JS string is made.
            let data_ptr = data as *mut _ as *mut _;
            let length = mozjs::glue::GetLengthOfJSStructuredCloneData(data_ptr);
            let mut bytes = vec![0u8; length];
            mozjs::glue::CopyJSStructuredCloneData(data_ptr, bytes.as_mut_ptr());
            drop(buffer);
            let mut encoded = vec![0u8; length.div_ceil(3) * 4];
            let written = STANDARD
                .encode_slice(&bytes, &mut encoded)
                .expect("sized for the base64 of the bytes");
            encoded.truncate(written);
            encoded
        };
        let string = mozjs::jsapi::JS_NewStringCopyN(
            raw,
            encoded.as_ptr() as *const c_char,
            encoded.len(),
        );
        if string.is_null() {
            return false;
        }
        args.rval().set(mozjs::jsval::StringValue(&*string));
        true
    })
}

/// Base64 characters decoded and appended per step: a multiple of 4, so only one small chunk of
/// the bytes exists next to the text.
const DECODE_CHUNK: usize = 48 * 1024;

/// `cloneDeserialize(text) -> value`: base64 from `cloneSerialize`, read in the calling realm.
unsafe extern "C" fn clone_deserialize(raw: *mut RawJSContext, argc: u32, vp: *mut Value) -> bool {
    let args = CallArgs::from_vp(vp, argc);
    guarded(raw, "cloneDeserialize", || {
        let mut cx = JSContext::from_ptr(NonNull::new(raw).unwrap());
        let text = match to_op_value(&mut cx, args.get(0)) {
            Ok(OpValue::String(text)) => text,
            _ => {
                super::report(raw, "cloneDeserialize(text: base64 string)");
                return false;
            }
        };
        let scope = StructuredCloneScope::DifferentProcess;
        let buffer = JSAutoStructuredCloneBufferWrapper::new(scope, &CALLBACKS);
        let data = &mut (*buffer.as_raw_ptr()).data_;
        let mut chunk = Vec::with_capacity(DECODE_CHUNK / 4 * 3);
        for part in text.as_bytes().chunks(DECODE_CHUNK) {
            chunk.clear();
            if STANDARD.decode_vec(part, &mut chunk).is_err() {
                super::report(raw, "cloneDeserialize(text: base64 string)");
                return false;
            }
            if !mozjs::glue::WriteBytesToJSStructuredCloneData(
                chunk.as_ptr(),
                chunk.len(),
                data as *mut _ as *mut _,
            ) {
                super::report(raw, "cloneDeserialize: out of memory");
                return false;
            }
        }
        drop((text, chunk));
        let mut error: Option<String> = None;
        let closure = &mut error as *mut Option<String> as *mut c_void;
        rooted!(in(raw) let mut result = UndefinedValue());
        let ok = JS_ReadStructuredClone(
            raw,
            data,
            JS_STRUCTURED_CLONE_VERSION,
            scope,
            result.handle_mut().into(),
            &NO_SHARING,
            &CALLBACKS,
            closure,
        );
        if !ok {
            throw_clone_error(raw, error);
            return false;
        }
        args.rval().set(result.get());
        true
    })
}
