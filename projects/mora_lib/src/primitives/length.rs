//! The [`Length`] type, used for lengths and capacities of collections.

use mora_lib_macros::stable_repr;
use thiserror::Error;

/// The error returned when creating a [`Length`] fails.
#[derive(Debug, Error, PartialEq, Eq, Hash)]
#[stable_repr(root=crate, repr=u8)]
#[must_use]
pub enum LengthError {
    /// The value is greater than [`Length::MAX`].
    #[error("The value is greater than {max}.", max = Length::MAX)]
    OutOfRange = 0,
}

/// A length: an integer in the range `0..=Length::MAX`.
///
/// It has the same layout as `u32`, but not every `u32` is a valid `Length`:
/// values above [`Length::MAX`] are rejected by [`Length::new`] and by the
/// [`TryFrom<u32>`] implementation.
///
/// # Examples
///
/// ```
/// use mora_lib::primitives::{Length, LengthError};
///
/// assert!(matches!(Length::new(5), Ok(length) if length.into_u32() == 5));
/// assert!(matches!(Length::new(u32::MAX), Err(LengthError::OutOfRange)));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[stable_repr(root=crate, repr=transparent)]
#[must_use]
pub struct Length {
    inner: u32,
}

const _: () = const {
    assert!(size_of::<Length>() == 4, "Length is expected to be of size 4");
};

impl Length {
    /// The largest valid length, equal to `u32::MAX - 4096`.
    pub const MAX: Self = unsafe { Self::new_unchecked(u32::MAX - 4096) };

    /// Length zero.
    pub const ZERO: Self = unsafe { Self::new_unchecked(0) };

    /// Creates a new [`Length`] without checking the value.
    ///
    /// See [`Length::new`] for the safe version.
    ///
    /// # Safety
    ///
    /// `value` must not be greater than [`Length::MAX`].
    #[inline(always)]
    pub const unsafe fn new_unchecked(value: u32) -> Self {
        Length { inner: value }
    }

    /// Creates a new [`Length`].
    ///
    /// # Errors
    ///
    /// Returns [`LengthError::OutOfRange`] if `value` is greater than
    /// [`Length::MAX`].
    #[inline]
    pub const fn new(value: u32) -> Result<Self, LengthError> {
        if value > Length::MAX.into_u32() {
            return Err(LengthError::OutOfRange);
        }

        Ok(unsafe { Self::new_unchecked(value) })
    }

    /// Returns the length as `u32`. The result is never greater than
    /// `u32::MAX - 4096`.
    #[inline(always)]
    #[must_use]
    pub const fn into_u32(self) -> u32 {
        self.inner
    }

    /// Returns the length as `usize`. The result is never greater than
    /// `u32::MAX - 4096`.
    #[inline(always)]
    #[must_use]
    pub const fn into_usize(self) -> usize {
        self.inner as usize
    }
}

impl From<Length> for u32 {
    #[inline]
    fn from(value: Length) -> Self {
        value.inner
    }
}

impl TryFrom<u32> for Length {
    type Error = LengthError;

    #[inline]
    fn try_from(value: u32) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl TryFrom<usize> for Length {
    type Error = LengthError;

    #[inline]
    fn try_from(value: usize) -> Result<Self, Self::Error> {
        if value > Length::MAX.into_usize() {
            return Err(LengthError::OutOfRange);
        }

        #[allow(clippy::cast_possible_truncation)]
        Ok(unsafe { Self::new_unchecked(value as u32) })
    }
}

impl AsRef<u32> for Length {
    fn as_ref(&self) -> &u32 {
        &self.inner
    }
}

impl core::fmt::Display for Length {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        self.inner.fmt(f)
    }
}

impl Default for Length {
    fn default() -> Self {
        Self::ZERO
    }
}
