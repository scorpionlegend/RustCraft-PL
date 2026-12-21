use core::fmt;
use core::str;

/// Status code returned by ABI functions. Zero means success.
pub type RcplStatus = i32;

/// Stable status and error codes used across the plugin ABI.
///
/// New codes may be added in a backwards-compatible ABI revision. Codes are
/// never reinterpreted.
pub mod status {
    use super::RcplStatus;

    /// The operation succeeded.
    pub const OK: RcplStatus = 0;
    /// An argument was null, malformed, or otherwise invalid.
    pub const INVALID_ARGUMENT: RcplStatus = -1;
    /// The plugin and host ABI versions are incompatible.
    pub const ABI_INCOMPATIBLE: RcplStatus = -2;
    /// A required exported symbol or entry point was absent.
    pub const MISSING_ENTRY_POINT: RcplStatus = -3;
    /// The plugin descriptor was malformed or unsupported.
    pub const INVALID_DESCRIPTOR: RcplStatus = -4;
    /// Another plugin with the same identifier is already registered.
    pub const DUPLICATE_PLUGIN: RcplStatus = -5;
    /// A required dependency is unavailable.
    pub const DEPENDENCY_MISSING: RcplStatus = -6;
    /// A dependency exists but does not satisfy its version requirement.
    pub const DEPENDENCY_INCOMPATIBLE: RcplStatus = -7;
    /// Dependencies form a cycle.
    pub const DEPENDENCY_CYCLE: RcplStatus = -8;
    /// Plugin initialization failed.
    pub const INIT_FAILED: RcplStatus = -9;
    /// Plugin startup failed.
    pub const START_FAILED: RcplStatus = -10;
    /// Plugin shutdown failed.
    pub const STOP_FAILED: RcplStatus = -11;
    /// A panic was caught at an ABI boundary.
    pub const PANIC: RcplStatus = -12;
    /// The operation is invalid for the current lifecycle state.
    pub const INVALID_STATE: RcplStatus = -13;
    /// A requested item was not found.
    pub const NOT_FOUND: RcplStatus = -14;
    /// An I/O or operating-system operation failed.
    pub const IO_ERROR: RcplStatus = -15;
    /// The host declined the operation.
    pub const HOST_REJECTED: RcplStatus = -16;
    /// The operation is not supported by this host or platform.
    pub const NOT_SUPPORTED: RcplStatus = -17;
    /// An internal error occurred.
    pub const INTERNAL: RcplStatus = -18;
}

/// Number of message bytes in [`RcplError`].
pub const ERROR_MESSAGE_CAPACITY: usize = 256;

/// A fixed-capacity, ABI-owned error value.
///
/// The plugin writes into memory supplied by the host. No allocation or
/// ownership crosses the ABI boundary. The message is always valid UTF-8 when
/// written through [`RcplError::set`].
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RcplError {
    code: RcplStatus,
    message_len: u32,
    message: [u8; ERROR_MESSAGE_CAPACITY],
}

impl RcplError {
    /// Creates an error with the given code and no message.
    pub const fn new(code: RcplStatus) -> Self {
        Self {
            code,
            message_len: 0,
            message: [0; ERROR_MESSAGE_CAPACITY],
        }
    }

    /// Resets the error to success with no message.
    pub fn clear(&mut self) {
        self.code = status::OK;
        self.message_len = 0;
        self.message.fill(0);
    }

    /// Sets the code and a message, truncating at a UTF-8 boundary if needed.
    pub fn set(&mut self, code: RcplStatus, message: &str) {
        self.code = code;
        // Reserve one byte so C-style consumers still see a terminator.
        let capacity = ERROR_MESSAGE_CAPACITY - 1;
        let mut end = message.len().min(capacity);
        while end > 0 && !message.is_char_boundary(end) {
            end -= 1;
        }
        self.message = [0; ERROR_MESSAGE_CAPACITY];
        self.message[..end].copy_from_slice(&message.as_bytes()[..end]);
        self.message_len = end as u32;
    }

    /// Returns the status code.
    pub const fn code(&self) -> RcplStatus {
        self.code
    }

    /// Returns the message, which is empty when none was set.
    pub fn message(&self) -> &str {
        let len = (self.message_len as usize).min(ERROR_MESSAGE_CAPACITY);
        // The only writers are set(), which enforces UTF-8. Defensive fallback
        // protects against a broken foreign producer that writes raw memory.
        str::from_utf8(&self.message[..len]).unwrap_or("<invalid UTF-8 error message>")
    }
}

impl fmt::Debug for RcplError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RcplError")
            .field("code", &self.code)
            .field("message", &self.message())
            .finish()
    }
}

impl fmt::Display for RcplError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.message().is_empty() {
            write!(f, "RCPL error {}", self.code)
        } else {
            write!(f, "RCPL error {}: {}", self.code, self.message())
        }
    }
}

impl Default for RcplError {
    fn default() -> Self {
        Self::new(status::OK)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn message_is_truncated_on_utf8_boundary() {
        let mut error = RcplError::new(status::INVALID_ARGUMENT);
        let message = "a".repeat(ERROR_MESSAGE_CAPACITY - 2) + "éé";
        error.set(status::INVALID_ARGUMENT, &message);
        assert!(error.message().is_char_boundary(0));
        assert!(error.message().len() < ERROR_MESSAGE_CAPACITY);
        assert!(error.message().chars().all(|c| c == 'a' || c == 'é'));
    }

    #[test]
    fn clear_resets_code_and_message() {
        let mut error = RcplError::default();
        error.set(status::INIT_FAILED, "no");
        error.clear();
        assert_eq!(error.code(), status::OK);
        assert_eq!(error.message(), "");
    }
}
