//! What happens when a call into JS fails: a stop that `terminate` asked for, or an exception
//! for the bootstrap's `onUncaughtException` hook; and Rust's own Node-style formatting of an
//! exception, used only before the bootstrap has returned its hooks.

use std::ptr::NonNull;

use mozjs::context::{JSContext, RawJSContext};
use mozjs::jsapi::{
    JSObject, JS_CallFunctionValue, JS_ClearPendingException, JS_GetContextPrivate,
    JS_GetPendingException, JS_GetProperty,
};
use mozjs::jsval::UndefinedValue;
use mozjs::rooted;

use super::convert::to_op_value;
use super::{JsError, OpContext};
use crate::ops::OpValue;

/// Node's exit code when its uncaught-exception handler itself fails.
const EXIT_HANDLER_FAILED: i32 = 7;

/// After a call into JS returned `false`: `Err(Exit)` if `terminate` stopped JS; otherwise the
/// pending exception goes to the `onUncaughtException` hook, which handles it (`Ok`) or stops
/// the process. Without that hook (before the bootstrap returned it), the exception is formatted
/// here.
///
/// # Safety
/// `cx` is in the global's realm, and `ctx` is the context private.
pub(super) unsafe fn after_failure(cx: &mut JSContext, ctx: &OpContext) -> Result<(), JsError> {
    if let Some(code) = ctx.exit_code.take() {
        return Err(JsError::Exit(code));
    }
    let raw = cx.raw_cx();
    rooted!(in(raw) let mut exception = UndefinedValue());
    if !JS_GetPendingException(raw, exception.handle_mut().into()) {
        return Err(JsError::uncaught(UNCATCHABLE.into()));
    }
    JS_ClearPendingException(raw);
    rooted!(in(raw) let hooks = ctx.roots.hooks.get());
    rooted!(in(raw) let mut handler = UndefinedValue());
    if hooks.get().is_null()
        || !JS_GetProperty(
            raw,
            hooks.handle().into(),
            c"onUncaughtException".as_ptr(),
            handler.handle_mut().into(),
        )
        || !handler.get().is_object()
    {
        JS_ClearPendingException(raw);
        return Err(JsError::uncaught(format_thrown(
            cx,
            exception.handle().into(),
        )));
    }
    rooted!(in(raw) let args = mozjs::gc::ValueArray::<1>::new([exception.get()]));
    rooted!(in(raw) let mut ignored = UndefinedValue());
    if JS_CallFunctionValue(
        raw,
        hooks.handle().into(),
        handler.handle().into(),
        &(&args).into(),
        ignored.handle_mut().into(),
    ) {
        return Ok(());
    }
    if let Some(code) = ctx.exit_code.take() {
        return Err(JsError::Exit(code));
    }
    // The handler itself failed (a bug in it): Node's exit code for that.
    Err(JsError::Uncaught {
        message: take_exception(cx),
        code: EXIT_HANDLER_FAILED,
    })
}

/// Whether `terminate` has asked JS to stop. Where SpiderMonkey would carry on after it (module
/// evaluation and `import()` turn it into a rejected promise), the caller stops with this: it makes
/// sure no exception is pending and returns `false`, so the stop stays uncatchable.
pub(super) unsafe fn stopping(raw: *mut RawJSContext) -> bool {
    let ctx = JS_GetContextPrivate(raw) as *const OpContext;
    if ctx.is_null() || (*ctx).exit_code.get().is_none() {
        return false;
    }
    mozjs::jsapi::ReportUncatchableException(raw);
    true
}

const UNCATCHABLE: &str = "uncaught exception (uncatchable, such as out of memory)";

/// Takes the pending exception and formats it like Node: `String(error)`, then the frames of
/// `error.stack` as `    at fn (file:line:col)`. A syntax error starts with its `file:line`, as
/// its stack does not say where the bad code is. Used only before the bootstrap's own formatting
/// (`internal/process.js`) is available.
pub(super) unsafe fn take_exception(cx: &mut JSContext) -> String {
    let raw = cx.raw_cx();
    rooted!(in(raw) let mut exception = UndefinedValue());
    if !JS_GetPendingException(raw, exception.handle_mut().into()) {
        return UNCATCHABLE.into();
    }
    JS_ClearPendingException(raw);
    format_thrown(cx, exception.handle().into())
}

/// A thrown value (rooted) formatted as [`take_exception`] describes.
pub(super) unsafe fn format_thrown(cx: &mut JSContext, value: mozjs::jsapi::HandleValue) -> String {
    let raw = cx.raw_cx();
    let mut text = string_of(cx, value)
        .unwrap_or_else(|| "[exception could not be converted to a string]".to_owned());
    if (*value.ptr).is_object() {
        rooted!(in(raw) let obj = (*value.ptr).to_object());
        if text.starts_with("SyntaxError") {
            if let (Some(OpValue::String(file)), Some(OpValue::Number(line))) = (
                property(cx, obj.get(), c"fileName"),
                property(cx, obj.get(), c"lineNumber"),
            ) {
                text = format!("{file}:{line}\n{text}");
            }
        }
        if let Some(OpValue::String(stack)) = property(cx, obj.get(), c"stack") {
            for frame in stack.lines().filter_map(node_frame) {
                text.push('\n');
                text.push_str(&frame);
            }
        }
    }
    text
}

/// `obj[name]` as an `OpValue`, or `None` if reading or converting it fails.
pub(super) unsafe fn property(
    cx: &mut JSContext,
    obj: *mut JSObject,
    name: &std::ffi::CStr,
) -> Option<OpValue> {
    let raw = cx.raw_cx();
    rooted!(in(raw) let obj = obj);
    rooted!(in(raw) let mut value = UndefinedValue());
    let value = if JS_GetProperty(
        raw,
        obj.handle().into(),
        name.as_ptr(),
        value.handle_mut().into(),
    ) {
        to_op_value(cx, value.handle().into()).ok()
    } else {
        None
    };
    JS_ClearPendingException(raw);
    value
}

/// `String(value)`, or `None` if that throws.
pub(super) unsafe fn string_of(
    cx: &mut JSContext,
    value: mozjs::jsapi::HandleValue,
) -> Option<String> {
    let raw = cx.raw_cx();
    let s = mozjs::rust::ToString(cx, mozjs::rust::Handle::from_raw(value));
    if s.is_null() {
        JS_ClearPendingException(raw);
        return None;
    }
    rooted!(in(raw) let s = s);
    Some(mozjs::conversions::jsstr_to_string(
        cx,
        NonNull::new(s.get()).unwrap(),
    ))
}

/// A stack line as Node's `    at fn (file:line:col)`: the engine writes V8's form, kept as it is;
/// SpiderMonkey's `fn@file:line:col` is converted. Other lines (V8's `Name: message` head, which
/// `text` already has) are left out.
fn node_frame(line: &str) -> Option<String> {
    let trimmed = line.trim_start();
    if let Some(rest) = trimmed.strip_prefix("at ") {
        if trimmed.len() < line.len() {
            return Some(format!("    at {rest}"));
        }
    }
    let (function, location) = line.split_once('@')?;
    if !location.contains(':') || function.contains(char::is_whitespace) {
        return None;
    }
    Some(if function.is_empty() {
        format!("    at {location}")
    } else {
        format!("    at {function} ({location})")
    })
}
