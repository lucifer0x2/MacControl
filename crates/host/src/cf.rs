//! Small CoreFoundation helpers shared by the capture and encoder modules.

use objc2_core_foundation::{
    CFArray, CFBoolean, CFDictionary, CFMutableDictionary, CFNumber, CFRetained, CFString, CFType,
};
use std::ffi::c_void;

pub type Dict = CFMutableDictionary<CFString, CFType>;

/// The untyped view of a typed dictionary, as C APIs take it.
pub fn untyped(dict: &Dict) -> &CFDictionary {
    let typed: &CFDictionary<CFString, CFType> = dict.as_ref();
    typed.as_opaque()
}

pub fn key_ptr<T>(key: &T) -> *const c_void {
    key as *const T as *const c_void
}

/// An array of numbers, as VideoToolbox takes a list of tokens.
pub fn number_array(values: &[i64]) -> CFRetained<CFArray<CFNumber>> {
    let numbers: Vec<CFRetained<CFNumber>> = values.iter().map(|value| CFNumber::new_i64(*value)).collect();
    CFArray::from_retained_objects(&numbers)
}

/// Looks up a boolean in an untyped dictionary; `None` when the key is absent.
///
/// # Safety
/// The value stored under `key`, if any, must be a `CFBoolean`.
pub unsafe fn get_bool<K>(dict: &CFDictionary, key: &K) -> Option<bool> {
    let value = unsafe { dict.value(key_ptr(key)) };
    (!value.is_null()).then(|| unsafe { &*(value as *const CFBoolean) }.as_bool())
}

/// Looks up an integer in an untyped dictionary; `None` when the key is absent.
///
/// # Safety
/// The value stored under `key`, if any, must be a `CFNumber`.
pub unsafe fn get_i64<K>(dict: &CFDictionary, key: &K) -> Option<i64> {
    let value = unsafe { dict.value(key_ptr(key)) };
    if value.is_null() {
        return None;
    }
    unsafe { &*(value as *const CFNumber) }.as_i64()
}
