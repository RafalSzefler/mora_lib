//! The [`Array`] trait: the common functionality of arrays.

use crate::primitives::Length;

use super::PushError;

/// A contiguous sequence of elements, that can be added to and removed from
/// the end.
///
/// It says nothing about where the elements are stored. In particular it
/// doesn't distinguish reasons for which there is no room for an element.
///
/// # Examples
///
/// ```
/// use std::alloc::Global;
/// use mora_lib::arrays::{Array, DynamicArray, FixedArray};
/// use mora_lib::primitives::Length;
///
/// fn fill(array: &mut impl Array<Item = u32>) {
///     while !array.is_full() {
///         array.push(7);
///     }
/// }
///
/// let capacity = Length::new(3).unwrap();
/// let mut array = FixedArray::with_capacity_in(capacity, Global);
/// fill(&mut array);
/// assert_eq!(array.as_slice(), [7, 7, 7]);
/// assert!(array.try_push(8).is_err());
/// ```
pub trait Array {
    /// The type of elements.
    type Item;

    /// Returns the number of elements.
    fn len(&self) -> Length;

    /// Returns the number of elements that fit without growing. It is never
    /// less than [`Array::len`].
    fn capacity(&self) -> Length;

    /// Returns all elements as a slice.
    fn as_slice(&self) -> &[Self::Item];

    /// Returns all elements as a mutable slice.
    fn as_mut_slice(&mut self) -> &mut [Self::Item];

    /// Adds `value` at the end.
    ///
    /// # Errors
    ///
    /// Returns [`PushError`] with `value` inside if there is no room for it,
    /// and none can be made. The array is not modified then.
    fn try_push(&mut self, value: Self::Item) -> Result<(), PushError<Self::Item>>;

    /// Moves all elements of `values` to the end, preserving their order.
    ///
    /// # Errors
    ///
    /// Returns [`PushError`] with `values` inside if there is no room for all
    /// of them, and none can be made. The array is not modified then.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::alloc::Global;
    /// use mora_lib::arrays::{Array, FixedArray, PushError};
    /// use mora_lib::primitives::Length;
    ///
    /// let mut array = FixedArray::with_capacity_in(Length::new(3).unwrap(), Global);
    /// assert_eq!(array.try_push_array([1, 2]), Ok(()));
    /// assert_eq!(array.try_push_array([3, 4]), Err(PushError { value: [3, 4] }));
    /// assert_eq!(array.as_slice(), [1, 2]);
    /// ```
    fn try_push_array<const N: usize>(&mut self, values: [Self::Item; N]) -> Result<(), PushError<[Self::Item; N]>>
    where
        // Keeps the trait dyn-compatible.
        Self: Sized;

    /// Adds clones of all elements of `values` at the end, preserving their
    /// order.
    ///
    /// If cloning an element panics, then the array keeps the elements it had
    /// before the call, although its capacity may be greater.
    ///
    /// # Errors
    ///
    /// Returns [`PushError`] with `values` inside if there is no room for all
    /// of them, and none can be made. Nothing is cloned, and the array is not
    /// modified then.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::alloc::Global;
    /// use mora_lib::arrays::{Array, DynamicArray};
    ///
    /// let mut array = DynamicArray::new_in(Global);
    /// array.push(1);
    /// assert_eq!(array.try_push_slice(&[2, 3]), Ok(()));
    /// assert_eq!(array.as_slice(), [1, 2, 3]);
    /// ```
    fn try_push_slice<'a>(&mut self, values: &'a [Self::Item]) -> Result<(), PushError<&'a [Self::Item]>>
    where
        Self::Item: Clone;

    /// Removes the last element and returns it, or `None` if the array is
    /// empty.
    fn try_pop(&mut self) -> Option<Self::Item>;

    /// Drops all elements past the first `len`. Does nothing if there are not
    /// more than `len` elements. The capacity doesn't change.
    fn truncate(&mut self, len: Length);

    /// Adds `value` at the end.
    ///
    /// # Panics
    ///
    /// Panics if there is no room for `value`. See [`Array::try_push`] for the
    /// version that doesn't.
    #[inline]
    fn push(&mut self, value: Self::Item) {
        if self.try_push(value).is_err() {
            push_failed();
        }
    }

    /// Removes the last element and returns it.
    ///
    /// # Panics
    ///
    /// Panics if the array is empty. See [`Array::try_pop`] for the version
    /// that doesn't.
    #[inline]
    fn pop(&mut self) -> Self::Item {
        match self.try_pop() {
            Some(value) => value,
            None => pop_failed(),
        }
    }

    /// Drops all elements. The capacity doesn't change.
    #[inline]
    fn clear(&mut self) {
        self.truncate(Length::ZERO);
    }

    /// Returns `true` if there are no elements.
    #[inline]
    fn is_empty(&self) -> bool {
        self.len() == Length::ZERO
    }

    /// Returns `true` if another element doesn't fit without growing.
    #[inline]
    fn is_full(&self) -> bool {
        self.len() == self.capacity()
    }
}

/// Panics because there is no room for another element.
#[cold]
#[inline(never)]
fn push_failed() -> ! {
    panic!("called `Array::push()` on an array without room for another element.");
}

/// Panics because there are no elements.
#[cold]
#[inline(never)]
fn pop_failed() -> ! {
    panic!("called `Array::pop()` on an empty array.");
}
