//! The [`StableOption`] type: the counterpart of [`Option`].

use core::{fmt::Display, mem::ManuallyDrop, ptr};

use mora_lib_macros::stable_repr;

use crate::stable_repr::StableRepr;

/// An optional value: the counterpart of [`Option`] with a stable layout.
///
/// It is `#[repr(u8)]`, with `None` tagged as `0` and `Some` as `1`. Unlike
/// [`Option`], it always stores the tag, so it may be larger: for example,
/// `StableOption<&T>` is not pointer-sized.
///
/// Use [`StableOption::from_option`] and [`StableOption::into_option`], or the
/// [`From`] implementations, to convert from and into [`Option`].
///
/// # Examples
///
/// ```
/// use mora_lib::primitives::StableOption;
///
/// let value = StableOption::from_option(Some(5));
/// assert!(value.is_some());
/// assert_eq!(value.into_option(), Some(5));
/// ```
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[stable_repr(root=crate, repr=u8)]
#[must_use]
pub enum StableOption<TValue>
where
    TValue: StableRepr,
{
    /// No value.
    #[default]
    None = 0,
    /// Some value of type `TValue`.
    Some(TValue) = 1,
}

impl<TValue> StableOption<TValue>
where
    TValue: StableRepr,
{
    /// Returns `true` if the value is `Some`.
    #[inline]
    pub const fn is_some(&self) -> bool {
        match self {
            Self::Some(_) => true,
            Self::None => false,
        }
    }

    /// Returns `true` if the value is `None`.
    #[inline]
    pub const fn is_none(&self) -> bool {
        !self.is_some()
    }

    /// Returns the contained `Some` value.
    ///
    /// # Panics
    ///
    /// Panics with `message` if the value is `None`.
    #[inline]
    pub fn expect(self, message: &str) -> TValue {
        match &self {
            Self::Some(_) => unsafe { self.unwrap_unchecked() },
            Self::None => {
                panic!("`StableOption::expect()`: {message}.");
            }
        }
    }

    /// Returns the contained `Some` value.
    ///
    /// # Panics
    ///
    /// Panics if the value is `None`.
    #[inline]
    pub const fn unwrap(self) -> TValue {
        match &self {
            Self::Some(_) => unsafe { self.unwrap_unchecked() },
            Self::None => {
                panic!("called `StableOption::unwrap()` on a `None` value.");
            }
        }
    }

    /// Returns the contained `Some` value without checking.
    ///
    /// # Safety
    ///
    /// The value must be `Some`.
    #[inline]
    pub const unsafe fn unwrap_unchecked(self) -> TValue {
        // Has to be wrapped before reading: moving the original afterwards would
        // invalidate the copy of any `&mut` or `Box` inside of it.
        let this = ManuallyDrop::new(self);
        // SAFETY: `ManuallyDrop` is `#[repr(transparent)]`, and the original is
        // neither used nor dropped afterwards.
        match unsafe { &*(&raw const this).cast::<Self>() } {
            Self::Some(value) => unsafe { ptr::read(value) },
            Self::None => {
                unsafe { core::hint::unreachable_unchecked() };
            }
        }
    }

    /// Converts into the standard [`Option`].
    #[inline]
    pub const fn into_option(self) -> Option<TValue> {
        // Has to be wrapped before reading: moving the original afterwards would
        // invalidate the copy of any `&mut` or `Box` inside of it.
        let this = ManuallyDrop::new(self);
        // SAFETY: `ManuallyDrop` is `#[repr(transparent)]`, and the original is
        // neither used nor dropped afterwards.
        match unsafe { &*(&raw const this).cast::<Self>() } {
            Self::Some(value) => Some(unsafe { ptr::read(value) }),
            Self::None => None,
        }
    }

    /// Creates a [`StableOption`] from the standard [`Option`].
    #[inline]
    #[allow(clippy::single_match_else)]
    pub const fn from_option(option: Option<TValue>) -> Self {
        // Has to be wrapped before reading: moving the original afterwards would
        // invalidate the copy of any `&mut` or `Box` inside of it.
        let option = ManuallyDrop::new(option);
        // SAFETY: `ManuallyDrop` is `#[repr(transparent)]`, and the original is
        // neither used nor dropped afterwards.
        match unsafe { &*(&raw const option).cast::<Option<TValue>>() } {
            Some(value) => Self::Some(unsafe { ptr::read(value) }),
            None => Self::None,
        }
    }

    /// Returns a reference to the contained value, if any, without consuming the
    /// option.
    #[inline]
    pub const fn as_ref(&self) -> StableOption<&TValue> {
        match *self {
            Self::Some(ref value) => StableOption::Some(value),
            Self::None => StableOption::None,
        }
    }

    /// Returns a mutable reference to the contained value, if any, without consuming
    /// the option.
    #[inline]
    pub const fn as_mut(&mut self) -> StableOption<&mut TValue> {
        match *self {
            Self::Some(ref mut value) => StableOption::Some(value),
            Self::None => StableOption::None,
        }
    }
}

impl<TValue: StableRepr> From<Option<TValue>> for StableOption<TValue> {
    fn from(value: Option<TValue>) -> Self {
        StableOption::from_option(value)
    }
}

impl<TValue: StableRepr> From<StableOption<TValue>> for Option<TValue> {
    fn from(value: StableOption<TValue>) -> Self {
        value.into_option()
    }
}

impl<TValue: StableRepr + Display> Display for StableOption<TValue> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            StableOption::Some(value) => {
                f.write_str("Some(")?;
                value.fmt(f)?;
                f.write_str(")")?;
                Ok(())
            }
            StableOption::None => write!(f, "None"),
        }
    }
}
