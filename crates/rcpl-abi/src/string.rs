use core::fmt;
use core::slice;
use core::str::{self, Utf8Error};

/// Upper bound RCPL uses while validating strings supplied by a plugin.
///
/// It is a sanity check, not a memory-safety guarantee: a native plugin can
/// always return an invalid pointer.
pub const MAX_ABI_STRING_LEN: usize = 1024 * 1024;

/// Upper bound for lists supplied across the ABI.
pub const MAX_ABI_LIST_LEN: usize = 4096;

/// A borrowed UTF-8 string in the plugin ABI.
///
/// The producer owns the bytes. Receivers must copy data they need to retain.
/// An empty string may use a null pointer; a non-empty string must point to
/// readable memory for the lifetime promised by the enclosing ABI object.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RcplStr {
    /// Pointer to the first byte.
    pub ptr: *const u8,
    /// Number of bytes, not including any terminator.
    pub len: usize,
}

impl RcplStr {
    /// An empty string.
    pub const EMPTY: Self = Self {
        ptr: core::ptr::null(),
        len: 0,
    };

    /// Builds a borrowed string from a `'static` string.
    pub const fn from_static(value: &'static str) -> Self {
        Self {
            ptr: value.as_ptr(),
            len: value.len(),
        }
    }

    /// Returns `true` when the string has no bytes.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Reads the string.
    ///
    /// # Safety
    ///
    /// If non-empty, `ptr` must point to `len` initialized bytes that remain
    /// valid for the returned lifetime and are not mutated concurrently.
    pub unsafe fn as_str(&self) -> Result<&str, AbiStringError> {
        if self.len == 0 {
            return Ok("");
        }
        if self.ptr.is_null() {
            return Err(AbiStringError::NullPointer);
        }
        if self.len > MAX_ABI_STRING_LEN {
            return Err(AbiStringError::TooLong);
        }
        // SAFETY: upheld by the caller.
        let bytes = unsafe { slice::from_raw_parts(self.ptr, self.len) };
        str::from_utf8(bytes).map_err(AbiStringError::InvalidUtf8)
    }
}

// SAFETY: `RcplStr` models an immutable borrowed byte string. Its safe API
// only copies the pointer pair or inspects the length; reading the bytes is
// unsafe and requires the producer's no-concurrent-mutation guarantee. Sharing
// the descriptor across threads therefore adds no safe way to violate that
// contract. Static plugin descriptors rely on this.
unsafe impl Sync for RcplStr {}

impl fmt::Debug for RcplStr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RcplStr")
            .field("ptr", &self.ptr)
            .field("len", &self.len)
            .finish()
    }
}

/// A borrowed list of ABI strings.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RcplStrList {
    /// Pointer to the first element.
    pub ptr: *const RcplStr,
    /// Number of elements.
    pub len: usize,
}

impl RcplStrList {
    /// An empty list.
    pub const EMPTY: Self = Self {
        ptr: core::ptr::null(),
        len: 0,
    };

    /// Builds a list from a static slice.
    pub const fn from_static(values: &'static [RcplStr]) -> Self {
        Self {
            ptr: values.as_ptr(),
            len: values.len(),
        }
    }

    /// Returns `true` when the list has no elements.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Reads the list.
    ///
    /// # Safety
    ///
    /// If non-empty, `ptr` must point to `len` valid [`RcplStr`] values that
    /// outlive the returned slice.
    pub unsafe fn as_slice(&self) -> Result<&[RcplStr], AbiListError> {
        if self.len == 0 {
            return Ok(&[]);
        }
        if self.ptr.is_null() {
            return Err(AbiListError::NullPointer);
        }
        if (self.ptr as usize) % core::mem::align_of::<RcplStr>() != 0 {
            return Err(AbiListError::Misaligned);
        }
        if self.len > MAX_ABI_LIST_LEN {
            return Err(AbiListError::TooLong);
        }
        // SAFETY: upheld by the caller.
        Ok(unsafe { slice::from_raw_parts(self.ptr, self.len) })
    }
}

// SAFETY: the list is an immutable borrowed slice by contract; only `as_slice`
// (unsafe) dereferences it, and safe operations merely copy or inspect length.
unsafe impl Sync for RcplStrList {}

impl fmt::Debug for RcplStrList {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RcplStrList")
            .field("ptr", &self.ptr)
            .field("len", &self.len)
            .finish()
    }
}

/// Failure while reading an [`RcplStr`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum AbiStringError {
    /// A non-empty string had a null pointer.
    NullPointer,
    /// The declared length exceeded [`MAX_ABI_STRING_LEN`].
    TooLong,
    /// The bytes were not valid UTF-8.
    InvalidUtf8(Utf8Error),
}

impl fmt::Display for AbiStringError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NullPointer => f.write_str("ABI string has a null pointer"),
            Self::TooLong => f.write_str("ABI string exceeds the maximum length"),
            Self::InvalidUtf8(error) => write!(f, "ABI string is not valid UTF-8: {error}"),
        }
    }
}

/// Failure while reading a list from the ABI.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum AbiListError {
    /// A non-empty list had a null pointer.
    NullPointer,
    /// The list pointer was not aligned for its element type.
    Misaligned,
    /// The declared length exceeded [`MAX_ABI_LIST_LEN`].
    TooLong,
}

impl fmt::Display for AbiListError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NullPointer => f.write_str("ABI list has a null pointer"),
            Self::Misaligned => f.write_str("ABI list pointer is misaligned"),
            Self::TooLong => f.write_str("ABI list exceeds the maximum length"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_string_round_trips() {
        let value = RcplStr::from_static("hello");
        // SAFETY: the string points at a static literal.
        assert_eq!(unsafe { value.as_str() }, Ok("hello"));
    }

    #[test]
    fn empty_string_accepts_null() {
        // SAFETY: an empty string has no pointer requirement.
        assert_eq!(unsafe { RcplStr::EMPTY.as_str() }, Ok(""));
    }

    #[test]
    fn non_empty_null_is_rejected() {
        let value = RcplStr {
            ptr: core::ptr::null(),
            len: 4,
        };
        // SAFETY: the function checks for null before reading.
        assert_eq!(unsafe { value.as_str() }, Err(AbiStringError::NullPointer));
    }

    #[test]
    fn misaligned_list_is_rejected_before_reading() {
        let list = RcplStrList {
            ptr: 1 as *const RcplStr,
            len: 1,
        };
        // SAFETY: alignment is checked before the pointer is read.
        assert!(matches!(
            unsafe { list.as_slice() },
            Err(AbiListError::Misaligned)
        ));
    }

    #[test]
    fn oversized_list_is_rejected_before_reading() {
        let list = RcplStrList {
            ptr: core::ptr::NonNull::<RcplStr>::dangling().as_ptr(),
            len: MAX_ABI_LIST_LEN + 1,
        };
        // SAFETY: the length check happens before the pointer is read.
        assert!(matches!(
            unsafe { list.as_slice() },
            Err(AbiListError::TooLong)
        ));
    }

    #[test]
    fn oversized_string_is_rejected_before_reading() {
        let value = RcplStr {
            ptr: core::ptr::NonNull::<u8>::dangling().as_ptr(),
            len: MAX_ABI_STRING_LEN + 1,
        };
        // SAFETY: the length check happens before the pointer is read.
        assert_eq!(unsafe { value.as_str() }, Err(AbiStringError::TooLong));
    }
}
