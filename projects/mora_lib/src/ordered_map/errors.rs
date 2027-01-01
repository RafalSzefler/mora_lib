//! Errors returned by ordered maps.

use mora_lib_macros::stable_repr;
use thiserror::Error;

/// The error returned when there is not enough room for an inserted entry or
/// when allocation fails. Gives the rejected value back: a key-value pair or
/// just a key, depending on what was passed.
#[derive(Debug, Clone, Copy, Error, PartialEq, Eq, Hash)]
#[stable_repr(root=crate, repr=transparent)]
#[error("There is not enough room in the ordered map or allocation failed.")]
#[must_use]
pub struct InsertError<TItem> {
    /// The value that was not inserted.
    pub value: TItem,
}
