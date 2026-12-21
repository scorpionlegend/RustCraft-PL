//! A valid native library that is deliberately not an RCPL plugin.

/// Marker export used to prove the library loaded at all.
#[no_mangle]
pub extern "C" fn rcpl_test_marker() -> u32 {
    0x5243_504C
}
