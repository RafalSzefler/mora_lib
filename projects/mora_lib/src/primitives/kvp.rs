//! The [`KVP`] type: a key-value pair.

use core::{mem::ManuallyDrop, ptr};

use mora_lib_macros::stable_repr;

/// A key-value pair: the counterpart of a `(TKey, TValue)` tuple with a stable
/// layout.
///
/// It is `#[repr(C)]`, with `key` stored before `value`, while the layout of
/// tuples is unspecified. Any types can be used, but the pair is
/// [`StableRepr`](crate::stable_repr::StableRepr) only if both of them are.
///
/// Use [`KVP::pack`] and [`KVP::unpack`], or the [`From`] implementations, to
/// convert from and into a tuple.
///
/// # Examples
///
/// ```
/// use mora_lib::primitives::KVP;
///
/// let pair = KVP::pack(("answer", 42));
/// assert_eq!(pair.key, "answer");
/// assert_eq!(pair.value, 42);
/// assert_eq!(pair.unpack(), ("answer", 42));
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[stable_repr(root=crate)]
#[must_use]
pub struct KVP<TKey, TValue> {
    /// The key.
    pub key: TKey,
    /// The value.
    pub value: TValue,
}

impl<TKey, TValue> KVP<TKey, TValue> {
    /// Converts into a `(key, value)` tuple.
    #[inline]
    #[must_use]
    pub const fn unpack(self) -> (TKey, TValue) {
        // Has to be wrapped before reading: moving the pair afterwards would
        // invalidate the copies of any `&mut` or `Box` inside of it.
        let pair = ManuallyDrop::new(self);
        let pair = (&raw const pair).cast::<Self>();
        // SAFETY: `ManuallyDrop` is `#[repr(transparent)]`, and the original is
        // neither used nor dropped afterwards.
        unsafe { (ptr::read(&raw const (*pair).key), ptr::read(&raw const (*pair).value)) }
    }

    /// Creates a new [`KVP`] from a `(key, value)` tuple.
    #[inline]
    pub const fn pack(tuple: (TKey, TValue)) -> Self {
        // Wrapped before reading for the same reason as in `unpack`.
        let tuple = ManuallyDrop::new(tuple);
        let tuple = (&raw const tuple).cast::<(TKey, TValue)>();
        // SAFETY: `ManuallyDrop` is `#[repr(transparent)]`, and the original is
        // neither used nor dropped afterwards.
        unsafe {
            Self {
                key: ptr::read(&raw const (*tuple).0),
                value: ptr::read(&raw const (*tuple).1),
            }
        }
    }
}

impl<TKey, TValue> From<(TKey, TValue)> for KVP<TKey, TValue> {
    fn from(value: (TKey, TValue)) -> Self {
        Self::pack(value)
    }
}

impl<TKey, TValue> From<KVP<TKey, TValue>> for (TKey, TValue) {
    fn from(value: KVP<TKey, TValue>) -> Self {
        value.unpack()
    }
}
