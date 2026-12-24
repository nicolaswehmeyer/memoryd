//! JavaScript values without a safe counterpart in napi-rs.
//!
//! The conversion traits of napi-rs have unsafe methods, so implementing them needs `unsafe`. Every call passes on the
//! environment and the handle napi-rs has just handed in.

use memoryd::{Error, Result, Timestamp};
use napi::bindgen_prelude::{
    Float32Array, FromNapiValue, Function, JsObjectValue, Object, ToNapiValue, TypeName, Unknown,
    ValidateNapiValue,
};
use napi::{Env, ValueType, check_status, sys};
use serde_json::Value;

/// Milliseconds of a `Date`; `NaN` for an invalid one. The conversion napi-rs offers turns an invalid date into 1970.
#[derive(Clone, Copy)]
pub struct Date(f64);

impl From<Timestamp> for Date {
    fn from(time: Timestamp) -> Self {
        Self(time.as_millis() as f64)
    }
}

impl TryFrom<Date> for Timestamp {
    type Error = Error;

    fn try_from(Date(millis): Date) -> Result<Self> {
        if millis.is_nan() {
            return Err(Error::InvalidInput {
                field: "timestamp".into(),
                reason: "is an invalid Date".to_owned(),
            });
        }
        Self::from_millis(millis as i64)
    }
}

impl TypeName for Date {
    fn type_name() -> &'static str {
        "Date"
    }

    fn value_type() -> ValueType {
        ValueType::Object
    }
}

impl ValidateNapiValue for Date {}

impl FromNapiValue for Date {
    unsafe fn from_napi_value(env: sys::napi_env, value: sys::napi_value) -> napi::Result<Self> {
        let mut millis = 0.0;
        check_status!(
            unsafe { sys::napi_get_date_value(env, value, &mut millis) },
            "expected a Date"
        )?;
        Ok(Self(millis))
    }
}

impl ToNapiValue for Date {
    unsafe fn to_napi_value(env: sys::napi_env, date: Self) -> napi::Result<sys::napi_value> {
        let mut value = std::ptr::null_mut();
        check_status!(unsafe { sys::napi_create_date(env, date.0, &mut value) })?;
        Ok(value)
    }
}

/// JSON data as `JSON.stringify` sees it, so that a `Date` becomes a string and `undefined` fields disappear.
pub struct Json(pub Value);

impl TypeName for Json {
    fn type_name() -> &'static str {
        "unknown"
    }

    fn value_type() -> ValueType {
        ValueType::Unknown
    }
}

impl ValidateNapiValue for Json {}

impl FromNapiValue for Json {
    unsafe fn from_napi_value(env: sys::napi_env, value: sys::napi_value) -> napi::Result<Self> {
        let value = unsafe { Unknown::from_napi_value(env, value) }?;
        let json: Object = Env::from_raw(env)
            .get_global()?
            .get_named_property("JSON")?;
        let stringify: Function<Unknown, Option<String>> = json.get_named_property("stringify")?;
        let text = stringify.call(value)?;
        Ok(Self(match text {
            Some(text) => serde_json::from_str(&text)?,
            None => Value::Null,
        }))
    }
}

impl ToNapiValue for Json {
    unsafe fn to_napi_value(env: sys::napi_env, json: Self) -> napi::Result<sys::napi_value> {
        unsafe { Value::to_napi_value(env, json.0) }
    }
}

/// What a function returned, if that is a string.
pub struct Returned(pub Option<String>);

impl FromNapiValue for Returned {
    unsafe fn from_napi_value(env: sys::napi_env, value: sys::napi_value) -> napi::Result<Self> {
        let is_string =
            unsafe { Unknown::from_napi_value(env, value) }?.get_type()? == ValueType::String;
        is_string
            .then(|| unsafe { String::from_napi_value(env, value) })
            .transpose()
            .map(Self)
    }
}

/// A value of JavaScript, or why it is not of the type that was expected.
pub struct Attempt<T>(pub napi::Result<T>);

impl<T: FromNapiValue> FromNapiValue for Attempt<T> {
    unsafe fn from_napi_value(env: sys::napi_env, value: sys::napi_value) -> napi::Result<Self> {
        Ok(Self(unsafe { T::from_napi_value(env, value) }))
    }
}

/// The numbers of a `Float32Array`, copied during the call: the array stays writable for JavaScript while the call runs
/// on another thread, and the library takes ownership of vectors anyway.
pub struct Vector(pub Vec<f32>);

impl TypeName for Vector {
    fn type_name() -> &'static str {
        "Float32Array"
    }

    fn value_type() -> ValueType {
        ValueType::Object
    }
}

impl ValidateNapiValue for Vector {}

impl FromNapiValue for Vector {
    unsafe fn from_napi_value(env: sys::napi_env, value: sys::napi_value) -> napi::Result<Self> {
        let array = unsafe { Float32Array::from_napi_value(env, value) }?;
        Ok(Self(array.to_vec()))
    }
}
