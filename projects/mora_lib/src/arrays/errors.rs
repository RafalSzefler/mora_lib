//! Errors returned by arrays.

use mora_lib_macros::stable_repr;
use thiserror::Error;

/// The error returned when allocating memory for an array fails.
#[derive(Debug, Clone, Copy, Error, PartialEq, Eq, Hash)]
#[stable_repr(root=crate, repr=u8)]
#[must_use]
pub enum AllocationError {
    /// The capacity is greater than [`Length::MAX`](crate::primitives::Length::MAX),
    /// or its size in bytes is greater than `isize::MAX`.
    #[error("The requested capacity is too big.")]
    CapacityOverflow = 0,
    /// The allocator failed to provide memory.
    #[error("The allocator failed to allocate memory.")]
    OutOfMemory = 1,
}

/// The error returned when there is not enough room for pushed elements. Gives
/// the rejected value back: a single element, an array or a slice, depending on
/// what was pushed.
#[derive(Debug, Clone, Copy, Error, PartialEq, Eq, Hash)]
#[stable_repr(root=crate, repr=transparent)]
#[error("There is not enough room in the array.")]
#[must_use]
pub struct PushError<TItem> {
    /// The value that was not pushed.
    pub value: TItem,
}
