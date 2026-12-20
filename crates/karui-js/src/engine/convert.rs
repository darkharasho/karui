//! JS values <-> [`OpValue`].

use std::ptr::{self, NonNull};

use mozjs::context::JSContext;
use mozjs::conversions::jsstr_to_string;
use mozjs::jsapi::{
    BigIntFromInt64, BigIntIsInt64, GetArrayBufferLengthAndData, GetArrayBufferViewLengthAndData,
    GetArrayLength, GetPropertyKeys, HandleValue, IsArrayBufferObject, IsArrayObject,
    IsDetachedArrayBufferObject, IsSharedArrayBufferObject, JSObject, JS_DefineElement,
    JS_DefinePropertyById2, JS_GetArrayBufferViewBuffer, JS_GetElement, JS_GetPropertyById,
    JS_IsArrayBufferViewObject, JS_NewPlainObject, JS_NewUCStringCopyN, JS_ObjectIsFunction,
    JS_StringToId, MutableHandleValue, NewArrayObject1, JSITER_OWNONLY, JSPROP_ENUMERATE,
};
use mozjs::jsid::IntId;
use mozjs::jsval::{
    BigIntValue, BooleanValue, DoubleValue, Int32Value, JSVal, NullValue, ObjectValue, StringValue,
    UndefinedValue,
};
use mozjs::rooted;
use mozjs::rust::IdVector;
use mozjs::typedarray::{CreateWith, Uint8Array};

use crate::ops::OpValue;

/// Nesting limit, so a cyclic structure fails instead of overflowing the stack.
const MAX_DEPTH: usize = 64;

pub(super) enum ConvertError {
    /// A JS exception is pending (a getter threw, or out of memory).
    Pending,
    /// The value has no `OpValue` form; the caller throws a `TypeError` with this text.
    Unsupported(String),
}

/// Converts a JS value for an op.
///
/// # Safety
/// `cx` is in the realm of `value`, and `value` is rooted.
pub(super) unsafe fn to_op_value(
    cx: &mut JSContext,
    value: HandleValue,
) -> Result<OpValue, ConvertError> {
    to_op_value_at(cx, value, 0)
}

unsafe fn to_op_value_at(
    cx: &mut JSContext,
    value: HandleValue,
    depth: usize,
) -> Result<OpValue, ConvertError> {
    let v = *value.ptr;
    if v.is_undefined() {
        return Ok(OpValue::Undefined);
    }
    if v.is_null() {
        return Ok(OpValue::Null);
    }
    if v.is_boolean() {
        return Ok(OpValue::Bool(v.to_boolean()));
    }
    if v.is_number() {
        return Ok(OpValue::Number(v.to_number()));
    }
    if v.is_string() {
        return Ok(OpValue::String(jsstr_to_string(
            cx,
            NonNull::new(v.to_string()).unwrap(),
        )));
    }
    if v.is_bigint() {
        let mut n = 0i64;
        return if BigIntIsInt64(v.to_bigint(), &mut n) {
            Ok(OpValue::BigInt(n))
        } else {
            Err(ConvertError::Unsupported(
                "BigInt does not fit in 64 bits".into(),
            ))
        };
    }
    if !v.is_object() {
        return Err(ConvertError::Unsupported("cannot pass a symbol".into()));
    }
    if depth >= MAX_DEPTH {
        return Err(ConvertError::Unsupported(
            "object nested too deeply (or cyclic)".into(),
        ));
    }

    let raw = cx.raw_cx();
    rooted!(in(raw) let obj = v.to_object());
    if JS_ObjectIsFunction(obj.get()) {
        return Err(ConvertError::Unsupported("cannot pass a function".into()));
    }

    if let Some(bytes) = binary_data(raw, obj.handle().into())? {
        return Ok(OpValue::Bytes(bytes));
    }

    let mut is_array = false;
    if !IsArrayObject(raw, value, &mut is_array) {
        return Err(ConvertError::Pending);
    }
    rooted!(in(raw) let mut item = UndefinedValue());
    if is_array {
        let mut len = 0u32;
        if !GetArrayLength(raw, obj.handle().into(), &mut len) {
            return Err(ConvertError::Pending);
        }
        let mut items = Vec::with_capacity(len as usize);
        for i in 0..len {
            if !JS_GetElement(raw, obj.handle().into(), i, item.handle_mut().into()) {
                return Err(ConvertError::Pending);
            }
            items.push(to_op_value_at(cx, item.handle().into(), depth + 1)?);
        }
        return Ok(OpValue::Array(items));
    }

    let mut ids = IdVector::new(cx);
    if !GetPropertyKeys(raw, obj.handle().into(), JSITER_OWNONLY, ids.handle_mut()) {
        return Err(ConvertError::Pending);
    }
    let mut fields = Vec::with_capacity(ids.len());
    rooted!(in(raw) let mut id = IntId(0));
    for i in 0..ids.len() {
        id.set(ids[i]);
        // Without JSITER_SYMBOLS the keys are strings or integer indexes.
        let name = if id.get().is_string() {
            jsstr_to_string(cx, NonNull::new(id.get().to_string()).unwrap())
        } else {
            id.get().to_int().to_string()
        };
        if !JS_GetPropertyById(
            raw,
            obj.handle().into(),
            id.handle().into(),
            item.handle_mut().into(),
        ) {
            return Err(ConvertError::Pending);
        }
        fields.push((name, to_op_value_at(cx, item.handle().into(), depth + 1)?));
    }
    Ok(OpValue::Object(fields))
}

/// The bytes of an `ArrayBuffer` or of any `ArrayBufferView` (every typed array, `DataView`,
/// `Buffer`): the bytes it views, copied. `None` for any other object. A detached buffer (or a
/// view of one) and a `SharedArrayBuffer` are errors.
unsafe fn binary_data(
    raw: *mut mozjs::jsapi::JSContext,
    obj: mozjs::jsapi::HandleObject,
) -> Result<Option<Vec<u8>>, ConvertError> {
    let detached = || ConvertError::Unsupported("cannot pass a detached ArrayBuffer".into());
    let mut len = 0usize;
    let mut shared = false;
    let mut data = ptr::null_mut::<u8>();
    if JS_IsArrayBufferViewObject(*obj.ptr) {
        let buffer = JS_GetArrayBufferViewBuffer(raw, obj, &mut shared);
        if buffer.is_null() {
            return Err(ConvertError::Pending);
        }
        if !shared && IsDetachedArrayBufferObject(buffer) {
            return Err(detached());
        }
        GetArrayBufferViewLengthAndData(*obj.ptr, &mut len, &mut shared, &mut data);
    } else if IsArrayBufferObject(*obj.ptr) {
        if IsDetachedArrayBufferObject(*obj.ptr) {
            return Err(detached());
        }
        GetArrayBufferLengthAndData(*obj.ptr, &mut len, &mut shared, &mut data);
    } else if IsSharedArrayBufferObject(*obj.ptr) {
        return Err(ConvertError::Unsupported(
            "cannot pass a SharedArrayBuffer".into(),
        ));
    } else {
        return Ok(None);
    }
    if len == 0 || data.is_null() {
        return Ok(Some(Vec::new()));
    }
    // No GC can run while the bytes are copied.
    Ok(Some(std::slice::from_raw_parts(data, len).to_vec()))
}

/// Converts an op's value to JS. Returns `false` with an exception pending on failure.
///
/// # Safety
/// `cx` is in a realm, and `rval` is rooted.
pub(super) unsafe fn from_op_value(
    cx: &mut JSContext,
    value: &OpValue,
    rval: MutableHandleValue,
) -> bool {
    let raw = cx.raw_cx();
    let v: JSVal = match value {
        OpValue::Undefined => UndefinedValue(),
        OpValue::Null => NullValue(),
        OpValue::Bool(b) => BooleanValue(*b),
        OpValue::Number(n) => number_value(*n),
        OpValue::BigInt(n) => {
            let big = BigIntFromInt64(raw, *n);
            if big.is_null() {
                return false;
            }
            BigIntValue(&*big)
        }
        OpValue::String(s) => {
            let Some(string) = new_string(cx, s) else {
                return false;
            };
            StringValue(&*string.as_ptr())
        }
        OpValue::Bytes(bytes) => {
            rooted!(in(raw) let mut array = ptr::null_mut::<JSObject>());
            if Uint8Array::create(cx, CreateWith::Slice(bytes), array.handle_mut()).is_err() {
                return false;
            }
            ObjectValue(array.get())
        }
        OpValue::Array(items) => {
            rooted!(in(raw) let array = NewArrayObject1(raw, items.len()));
            if array.get().is_null() {
                return false;
            }
            rooted!(in(raw) let mut item = UndefinedValue());
            for (i, value) in items.iter().enumerate() {
                if !from_op_value(cx, value, item.handle_mut().into())
                    || !JS_DefineElement(
                        raw,
                        array.handle().into(),
                        i as u32,
                        item.handle().into(),
                        JSPROP_ENUMERATE as u32,
                    )
                {
                    return false;
                }
            }
            ObjectValue(array.get())
        }
        OpValue::Object(fields) => {
            rooted!(in(raw) let obj = JS_NewPlainObject(raw));
            if obj.get().is_null() {
                return false;
            }
            rooted!(in(raw) let mut item = UndefinedValue());
            rooted!(in(raw) let mut name = ptr::null_mut::<mozjs::jsapi::JSString>());
            rooted!(in(raw) let mut id = IntId(0));
            for (key, value) in fields {
                let Some(string) = new_string(cx, key) else {
                    return false;
                };
                name.set(string.as_ptr());
                if !JS_StringToId(raw, name.handle().into(), id.handle_mut().into())
                    || !from_op_value(cx, value, item.handle_mut().into())
                    || !JS_DefinePropertyById2(
                        raw,
                        obj.handle().into(),
                        id.handle().into(),
                        item.handle().into(),
                        JSPROP_ENUMERATE as u32,
                    )
                {
                    return false;
                }
            }
            ObjectValue(obj.get())
        }
    };
    rval.set(v);
    true
}

fn number_value(n: f64) -> JSVal {
    if n.fract() == 0.0
        && n >= i32::MIN as f64
        && n <= i32::MAX as f64
        && !(n == 0.0 && n.is_sign_negative())
    {
        Int32Value(n as i32)
    } else {
        DoubleValue(n)
    }
}

/// A new JS string (unrooted: root it before the next GC). `None` with an exception pending.
unsafe fn new_string(cx: &mut JSContext, s: &str) -> Option<NonNull<mozjs::jsapi::JSString>> {
    let units: Vec<u16> = s.encode_utf16().collect();
    NonNull::new(JS_NewUCStringCopyN(
        cx.raw_cx(),
        units.as_ptr(),
        units.len(),
    ))
}
