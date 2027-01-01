//! Integers that are known to be either powers of two or zero.
#![allow(clippy::manual_is_power_of_two)]

use thiserror::Error;

use mora_lib_macros::stable_repr;

/// The error returned when creating a [`PowerOfTwo32`] or a [`PowerOfTwo64`]
/// from a value that is neither zero nor a power of two.
#[derive(Debug, Error, PartialEq, Eq, Hash)]
#[stable_repr(root=crate, repr=transparent)]
#[error("The value is not a power of two")]
pub struct NotAPowerOfTwoError;

/// The error returned by [`PowerOfTwo32::next`], [`PowerOfTwo32::next_for_u32`],
/// [`PowerOfTwo64::next`] and [`PowerOfTwo64::next_for_u64`] when the next power
/// of two does not fit in the underlying integer.
#[derive(Debug, Error, PartialEq, Eq, Hash)]
#[stable_repr(root=crate, repr=transparent)]
#[error("The next power of two for a given value is outside the range.")]
pub struct NoNextPowerOfTwo;

/// A power of two that fits in `u32`, or zero.
///
/// It has the same layout as `u32`, but not every `u32` is a valid
/// `PowerOfTwo32`: the valid values are `0` and `2^n` for `n` in `0..=31`. Other
/// values are rejected by [`PowerOfTwo32::new`] and by the [`TryFrom<u32>`]
/// implementation.
///
/// Note that zero is accepted, even though it is not a power of two. It is also
/// the [`Default`] value. This differs from [`u32::is_power_of_two`], which
/// returns `false` for zero.
///
/// # Examples
///
/// ```
/// use mora_lib::primitives::{NotAPowerOfTwoError, PowerOfTwo32};
///
/// assert!(matches!(PowerOfTwo32::new(8), Ok(value) if u32::from(value) == 8));
/// assert!(matches!(PowerOfTwo32::new(0), Ok(PowerOfTwo32::ZERO)));
/// assert!(matches!(PowerOfTwo32::new(6), Err(NotAPowerOfTwoError)));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[stable_repr(root=crate, repr=transparent)]
#[must_use]
pub struct PowerOfTwo32 {
    inner: u32,
}

impl PowerOfTwo32 {
    /// Zero, the smallest valid value.
    pub const ZERO: Self = unsafe { Self::new_unchecked(0) };

    /// One, the smallest actual power of two.
    pub const ONE: Self = unsafe { Self::new_unchecked(1) };

    /// Returns the smallest valid [`PowerOfTwo32`] greater than or equal to
    /// `value`: [`PowerOfTwo32::ZERO`] for zero, and the smallest power of two not
    /// less than `value` otherwise.
    ///
    /// Unlike with [`PowerOfTwo32::next`], zero and powers of two are returned
    /// unchanged. This also differs from [`u32::next_power_of_two`], which returns
    /// `1` for zero.
    ///
    /// # Errors
    ///
    /// Returns [`NoNextPowerOfTwo`] if `value` is greater than `2^31`, the largest
    /// power of two that fits in `u32`.
    ///
    /// # Examples
    ///
    /// ```
    /// use mora_lib::primitives::{NoNextPowerOfTwo, PowerOfTwo32};
    ///
    /// assert!(matches!(PowerOfTwo32::next_for_u32(0), Ok(PowerOfTwo32::ZERO)));
    /// assert!(matches!(PowerOfTwo32::next_for_u32(5), Ok(value) if u32::from(value) == 8));
    /// assert!(matches!(PowerOfTwo32::next_for_u32(8), Ok(value) if u32::from(value) == 8));
    /// assert!(matches!(PowerOfTwo32::next_for_u32(u32::MAX), Err(NoNextPowerOfTwo)));
    /// ```
    pub const fn next_for_u32(value: u32) -> Result<Self, NoNextPowerOfTwo> {
        if value == 0 {
            return Ok(Self::ZERO);
        }

        match value.checked_next_power_of_two() {
            Some(inner) => Ok(unsafe { Self::new_unchecked(inner) }),
            None => Err(NoNextPowerOfTwo),
        }
    }

    /// Creates a new [`PowerOfTwo32`] without checking the value.
    ///
    /// See [`PowerOfTwo32::new`] for the safe version.
    ///
    /// # Safety
    ///
    /// `value` must be zero or a power of two.
    #[inline(always)]
    pub const unsafe fn new_unchecked(value: u32) -> Self {
        Self { inner: value }
    }

    /// Creates a new [`PowerOfTwo32`].
    ///
    /// # Errors
    ///
    /// Returns [`NotAPowerOfTwoError`] if `value` is neither zero nor a power of
    /// two.
    pub const fn new(value: u32) -> Result<Self, NotAPowerOfTwoError> {
        if !is_power_of_two32(value) {
            return Err(NotAPowerOfTwoError);
        }

        Ok(unsafe { Self::new_unchecked(value) })
    }

    /// Returns the smallest power of two greater than `self`: [`PowerOfTwo32::ONE`]
    /// for zero, and twice the value otherwise.
    ///
    /// # Errors
    ///
    /// Returns [`NoNextPowerOfTwo`] if `self` is `2^31`, the largest power of
    /// two that fits in `u32`.
    ///
    /// # Examples
    ///
    /// ```
    /// use mora_lib::primitives::{NoNextPowerOfTwo, PowerOfTwo32};
    ///
    /// assert!(matches!(PowerOfTwo32::ZERO.next(), Ok(PowerOfTwo32::ONE)));
    /// assert!(matches!(PowerOfTwo32::ONE.next(), Ok(value) if u32::from(value) == 2));
    ///
    /// let largest = unsafe { PowerOfTwo32::new_unchecked(1 << 31) };
    /// assert!(matches!(largest.next(), Err(NoNextPowerOfTwo)));
    /// ```
    pub const fn next(self) -> Result<Self, NoNextPowerOfTwo> {
        if self.inner == 1 << (u32::BITS - 1) {
            return Err(NoNextPowerOfTwo);
        }

        Ok(unsafe { self.next_unchecked() })
    }

    /// Returns the smallest power of two greater than `self`, without checking
    /// that it fits in `u32`.
    ///
    /// See [`PowerOfTwo32::next`] for the safe version.
    ///
    /// # Safety
    ///
    /// `self` must not be `2^31`, the largest power of two that fits in `u32`.
    /// If it is, then the returned value is `0`, which breaks the "next" contract.
    #[inline]
    pub const unsafe fn next_unchecked(self) -> Self {
        let is_zero = (self.inner == 0) as u32;
        unsafe { Self::new_unchecked((self.inner << 1) | is_zero) }
    }
}

impl From<PowerOfTwo32> for u32 {
    fn from(value: PowerOfTwo32) -> Self {
        value.inner
    }
}

impl TryFrom<u32> for PowerOfTwo32 {
    type Error = NotAPowerOfTwoError;

    fn try_from(value: u32) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

/// Returns `true` if `value` is a power of two or zero.
#[inline(always)]
const fn is_power_of_two32(value: u32) -> bool {
    value == 0 || (value & (value - 1) == 0)
}

/// A power of two that fits in `u64`, or zero.
///
/// It has the same layout as `u64`, but not every `u64` is a valid
/// `PowerOfTwo64`: the valid values are `0` and `2^n` for `n` in `0..=63`. Other
/// values are rejected by [`PowerOfTwo64::new`] and by the [`TryFrom<u64>`]
/// implementation.
///
/// Note that zero is accepted, even though it is not a power of two. It is also
/// the [`Default`] value. This differs from [`u64::is_power_of_two`], which
/// returns `false` for zero.
///
/// # Examples
///
/// ```
/// use mora_lib::primitives::{NotAPowerOfTwoError, PowerOfTwo64};
///
/// assert!(matches!(PowerOfTwo64::new(8), Ok(value) if u64::from(value) == 8));
/// assert!(matches!(PowerOfTwo64::new(0), Ok(PowerOfTwo64::ZERO)));
/// assert!(matches!(PowerOfTwo64::new(6), Err(NotAPowerOfTwoError)));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[stable_repr(root=crate, repr=transparent)]
#[must_use]
pub struct PowerOfTwo64 {
    inner: u64,
}

impl PowerOfTwo64 {
    /// Zero, the smallest valid value.
    pub const ZERO: Self = unsafe { Self::new_unchecked(0) };

    /// One, the smallest actual power of two.
    pub const ONE: Self = unsafe { Self::new_unchecked(1) };

    /// Returns the smallest valid [`PowerOfTwo64`] greater than or equal to
    /// `value`: [`PowerOfTwo64::ZERO`] for zero, and the smallest power of two not
    /// less than `value` otherwise.
    ///
    /// Unlike with [`PowerOfTwo64::next`], zero and powers of two are returned
    /// unchanged. This also differs from [`u64::next_power_of_two`], which returns
    /// `1` for zero.
    ///
    /// # Errors
    ///
    /// Returns [`NoNextPowerOfTwo`] if `value` is greater than `2^63`, the largest
    /// power of two that fits in `u64`.
    ///
    /// # Examples
    ///
    /// ```
    /// use mora_lib::primitives::{NoNextPowerOfTwo, PowerOfTwo64};
    ///
    /// assert!(matches!(PowerOfTwo64::next_for_u64(0), Ok(PowerOfTwo64::ZERO)));
    /// assert!(matches!(PowerOfTwo64::next_for_u64(5), Ok(value) if u64::from(value) == 8));
    /// assert!(matches!(PowerOfTwo64::next_for_u64(8), Ok(value) if u64::from(value) == 8));
    /// assert!(matches!(PowerOfTwo64::next_for_u64(u64::MAX), Err(NoNextPowerOfTwo)));
    /// ```
    pub const fn next_for_u64(value: u64) -> Result<Self, NoNextPowerOfTwo> {
        if value == 0 {
            return Ok(Self::ZERO);
        }

        match value.checked_next_power_of_two() {
            Some(inner) => Ok(unsafe { Self::new_unchecked(inner) }),
            None => Err(NoNextPowerOfTwo),
        }
    }

    /// Creates a new [`PowerOfTwo64`] without checking the value.
    ///
    /// See [`PowerOfTwo64::new`] for the safe version.
    ///
    /// # Safety
    ///
    /// `value` must be zero or a power of two.
    #[inline(always)]
    pub const unsafe fn new_unchecked(value: u64) -> Self {
        Self { inner: value }
    }

    /// Creates a new [`PowerOfTwo64`].
    ///
    /// # Errors
    ///
    /// Returns [`NotAPowerOfTwoError`] if `value` is neither zero nor a power of
    /// two.
    pub const fn new(value: u64) -> Result<Self, NotAPowerOfTwoError> {
        if !is_power_of_two64(value) {
            return Err(NotAPowerOfTwoError);
        }

        Ok(unsafe { Self::new_unchecked(value) })
    }

    /// Returns the smallest power of two greater than `self`: [`PowerOfTwo64::ONE`]
    /// for zero, and twice the value otherwise.
    ///
    /// # Errors
    ///
    /// Returns [`NoNextPowerOfTwo`] if `self` is `2^63`, the largest power of
    /// two that fits in `u64`.
    ///
    /// # Examples
    ///
    /// ```
    /// use mora_lib::primitives::{NoNextPowerOfTwo, PowerOfTwo64};
    ///
    /// assert!(matches!(PowerOfTwo64::ZERO.next(), Ok(PowerOfTwo64::ONE)));
    /// assert!(matches!(PowerOfTwo64::ONE.next(), Ok(value) if u64::from(value) == 2));
    ///
    /// let largest = unsafe { PowerOfTwo64::new_unchecked(1 << 63) };
    /// assert!(matches!(largest.next(), Err(NoNextPowerOfTwo)));
    /// ```
    pub const fn next(self) -> Result<Self, NoNextPowerOfTwo> {
        if self.inner == 1 << (u64::BITS - 1) {
            return Err(NoNextPowerOfTwo);
        }

        Ok(unsafe { self.next_unchecked() })
    }

    /// Returns the smallest power of two greater than `self`, without checking
    /// that it fits in `u64`.
    ///
    /// See [`PowerOfTwo64::next`] for the safe version.
    ///
    /// # Safety
    ///
    /// `self` must not be `2^63`, the largest power of two that fits in `u64`.
    /// If it is, then the returned value is `0`, which breaks the "next" contract.
    #[inline]
    pub const unsafe fn next_unchecked(self) -> Self {
        let is_zero = (self.inner == 0) as u64;
        unsafe { Self::new_unchecked((self.inner << 1) | is_zero) }
    }
}

impl From<PowerOfTwo64> for u64 {
    fn from(value: PowerOfTwo64) -> Self {
        value.inner
    }
}

impl TryFrom<u64> for PowerOfTwo64 {
    type Error = NotAPowerOfTwoError;

    fn try_from(value: u64) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

/// Returns `true` if `value` is a power of two or zero.
#[inline(always)]
const fn is_power_of_two64(value: u64) -> bool {
    value == 0 || (value & (value - 1) == 0)
}
