//! The [`StableResult`] type: the counterpart of [`Result`].

use core::{
    fmt::{Debug, Display},
    mem::ManuallyDrop,
    ptr,
};

use mora_lib_macros::stable_repr;

use crate::{primitives::StableOption, stable_repr::StableRepr};

/// A success or an error: the counterpart of [`Result`] with a stable layout.
///
/// It is `#[repr(u8)]`, with `Ok` tagged as `0` and `Err` as `1`. Unlike
/// [`Result`], it always stores the tag, so it may be larger: for example,
/// `StableResult<&T, ()>` is not pointer-sized.
///
/// Use [`StableResult::from_result`] and [`StableResult::into_result`], or the
/// [`From`] implementations, to convert from and into [`Result`].
///
/// # Examples
///
/// ```
/// use mora_lib::primitives::StableResult;
///
/// let value = StableResult::<u8, u16>::from_result(Ok(5));
/// assert!(value.is_ok());
/// assert_eq!(value.into_result(), Ok(5));
/// ```
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[stable_repr(root=crate, repr=u8)]
#[must_use]
pub enum StableResult<TOk, TErr>
where
    TOk: StableRepr,
    TErr: StableRepr,
{
    /// The success value.
    Ok(TOk) = 0,
    /// The error value.
    Err(TErr) = 1,
}

impl<TOk, TErr> StableResult<TOk, TErr>
where
    TOk: StableRepr,
    TErr: StableRepr,
{
    /// Returns `true` if the value is `Ok`.
    #[inline]
    pub const fn is_ok(&self) -> bool {
        match self {
            Self::Ok(_) => true,
            Self::Err(_) => false,
        }
    }

    /// Returns `true` if the value is `Err`.
    #[inline]
    pub const fn is_err(&self) -> bool {
        !self.is_ok()
    }

    /// Converts into an option with the `Ok` value. The error, if any, is dropped.
    #[inline]
    pub fn ok(self) -> StableOption<TOk> {
        match self {
            Self::Ok(value) => StableOption::Some(value),
            Self::Err(_) => StableOption::None,
        }
    }

    /// Converts into an option with the `Err` value. The success value, if any, is
    /// dropped.
    #[inline]
    pub fn err(self) -> StableOption<TErr> {
        match self {
            Self::Ok(_) => StableOption::None,
            Self::Err(error) => StableOption::Some(error),
        }
    }

    /// Returns the contained `Ok` value.
    ///
    /// # Panics
    ///
    /// Panics if the value is `Err`.
    #[inline]
    pub fn expect(self, message: &str) -> TOk
    where
        TErr: Debug,
    {
        match &self {
            Self::Ok(_) => unsafe { self.unwrap_unchecked() },
            Self::Err(error) => {
                panic!("`StableResult::expect()`: {message}: {error:?}.");
            }
        }
    }

    /// Returns the contained `Err` value.
    ///
    /// # Panics
    ///
    /// Panics if the value is `Ok`.
    #[inline]
    pub fn expect_err(self, message: &str) -> TErr
    where
        TOk: Debug,
    {
        match &self {
            Self::Err(_) => unsafe { self.unwrap_err_unchecked() },
            Self::Ok(value) => {
                panic!("`StableResult::expect_err()`: {message}: {value:?}.");
            }
        }
    }

    /// Returns the contained `Ok` value.
    ///
    /// # Panics
    ///
    /// Panics if the value is `Err`.
    #[inline]
    pub const fn unwrap(self) -> TOk
    where
        TErr: Debug,
    {
        match &self {
            Self::Ok(_) => unsafe { self.unwrap_unchecked() },
            Self::Err(_) => {
                panic!("called `StableResult::unwrap()` on an `Err` value.");
            }
        }
    }

    /// Returns the contained `Err` value.
    ///
    /// # Panics
    ///
    /// Panics if the value is `Ok`.
    #[inline]
    pub const fn unwrap_err(self) -> TErr
    where
        TOk: Debug,
    {
        match &self {
            Self::Err(_) => unsafe { self.unwrap_err_unchecked() },
            Self::Ok(_) => {
                panic!("called `StableResult::unwrap_err()` on an `Ok` value.");
            }
        }
    }

    /// Returns the contained `Ok` value without checking.
    ///
    /// # Safety
    ///
    /// The value must be `Ok`.
    #[inline]
    pub const unsafe fn unwrap_unchecked(self) -> TOk {
        // Has to be wrapped before reading: moving the original afterwards would
        // invalidate the copy of any `&mut` or `Box` inside of it.
        let this = ManuallyDrop::new(self);
        // SAFETY: `ManuallyDrop` is `#[repr(transparent)]`, and the original is
        // neither used nor dropped afterwards.
        match unsafe { &*(&raw const this).cast::<Self>() } {
            Self::Ok(value) => unsafe { ptr::read(value) },
            Self::Err(_) => {
                unsafe { core::hint::unreachable_unchecked() };
            }
        }
    }

    /// Returns the contained `Err` value without checking.
    ///
    /// # Safety
    ///
    /// The value must be `Err`.
    #[inline]
    pub const unsafe fn unwrap_err_unchecked(self) -> TErr {
        // Has to be wrapped before reading: moving the original afterwards would
        // invalidate the copy of any `&mut` or `Box` inside of it.
        let this = ManuallyDrop::new(self);
        // SAFETY: `ManuallyDrop` is `#[repr(transparent)]`, and the original is
        // neither used nor dropped afterwards.
        match unsafe { &*(&raw const this).cast::<Self>() } {
            Self::Err(error) => unsafe { ptr::read(error) },
            Self::Ok(_) => {
                unsafe { core::hint::unreachable_unchecked() };
            }
        }
    }

    /// Converts into the standard [`Result`].
    ///
    /// # Errors
    ///
    /// Returns `Err` if the value is `Err`.
    #[inline]
    pub const fn into_result(self) -> Result<TOk, TErr> {
        // Has to be wrapped before reading: moving the original afterwards would
        // invalidate the copy of any `&mut` or `Box` inside of it.
        let this = ManuallyDrop::new(self);
        // SAFETY: `ManuallyDrop` is `#[repr(transparent)]`, and the original is
        // neither used nor dropped afterwards.
        match unsafe { &*(&raw const this).cast::<Self>() } {
            Self::Ok(value) => Ok(unsafe { ptr::read(value) }),
            Self::Err(error) => Err(unsafe { ptr::read(error) }),
        }
    }

    /// Creates a [`StableResult`] from the standard [`Result`].
    #[inline]
    pub const fn from_result(result: Result<TOk, TErr>) -> Self {
        // Has to be wrapped before reading: moving the original afterwards would
        // invalidate the copy of any `&mut` or `Box` inside of it.
        let result = ManuallyDrop::new(result);
        // SAFETY: `ManuallyDrop` is `#[repr(transparent)]`, and the original is
        // neither used nor dropped afterwards.
        match unsafe { &*(&raw const result).cast::<Result<TOk, TErr>>() } {
            Ok(value) => Self::Ok(unsafe { ptr::read(value) }),
            Err(error) => Self::Err(unsafe { ptr::read(error) }),
        }
    }

    /// Returns a reference to the contained value, either `Ok` or `Err`, without
    /// consuming the result.
    #[inline]
    pub const fn as_ref(&self) -> StableResult<&TOk, &TErr> {
        match *self {
            Self::Ok(ref value) => StableResult::Ok(value),
            Self::Err(ref error) => StableResult::Err(error),
        }
    }

    /// Returns a mutable reference to the contained value, either `Ok` or `Err`,
    /// without consuming the result.
    #[inline]
    pub const fn as_mut(&mut self) -> StableResult<&mut TOk, &mut TErr> {
        match *self {
            Self::Ok(ref mut value) => StableResult::Ok(value),
            Self::Err(ref mut error) => StableResult::Err(error),
        }
    }
}

impl<TOk: StableRepr, TErr: StableRepr> From<Result<TOk, TErr>> for StableResult<TOk, TErr> {
    fn from(value: Result<TOk, TErr>) -> Self {
        StableResult::from_result(value)
    }
}

impl<TOk: StableRepr, TErr: StableRepr> From<StableResult<TOk, TErr>> for Result<TOk, TErr> {
    fn from(value: StableResult<TOk, TErr>) -> Self {
        value.into_result()
    }
}

impl<TOk: StableRepr + Display, TErr: StableRepr + Display> Display for StableResult<TOk, TErr> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            StableResult::Ok(value) => {
                f.write_str("Ok(")?;
                value.fmt(f)?;
                f.write_str(")")?;
                Ok(())
            }
            StableResult::Err(error) => {
                f.write_str("Err(")?;
                error.fmt(f)?;
                f.write_str(")")?;
                Ok(())
            }
        }
    }
}
