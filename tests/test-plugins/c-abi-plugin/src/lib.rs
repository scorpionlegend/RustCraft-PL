//! Link anchor for the C implementation in `plugin.c`.
//!
//! The descriptor and every lifecycle function are implemented in C. This
//! declaration only ensures the C object is included in the final cdylib.

use std::ffi::c_void;

extern "C" {
    fn c_plugin_descriptor_impl() -> *const c_void;
}

#[used]
static KEEP_C_DESCRIPTOR: unsafe extern "C" fn() -> *const c_void = c_plugin_descriptor_impl;

/// Export the entry point through Rust's cdylib export list while forwarding
/// the descriptor implementation, which remains entirely in C.
#[no_mangle]
pub extern "C" fn rcpl_plugin_descriptor_v1() -> *const c_void {
    // SAFETY: the linked C implementation returns a pointer to its static
    // descriptor, which remains valid for the lifetime of the library.
    unsafe { c_plugin_descriptor_impl() }
}
