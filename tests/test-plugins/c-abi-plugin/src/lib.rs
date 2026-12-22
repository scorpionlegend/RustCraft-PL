//! Link anchor for the C implementation in `plugin.c`.
//!
//! The descriptor and every lifecycle function are implemented in C. This
//! declaration only ensures the C object is included in the final cdylib.

use std::ffi::c_void;

extern "C" {
    fn rcpl_plugin_descriptor_v1() -> *const c_void;
}

#[used]
static KEEP_C_DESCRIPTOR: unsafe extern "C" fn() -> *const c_void = rcpl_plugin_descriptor_v1;
