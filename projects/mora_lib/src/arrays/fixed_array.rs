//! The [`FixedArray`] type: an array that never reallocates.

use core::alloc::Allocator;

use mora_lib_macros::stable_repr;

use crate::primitives::Length;

use super::{AllocationError, Array, DynamicArray, PushError, raw};

define_array! {
    /// An array with a fixed capacity, that is allocated on creation.
    ///
    /// It never reallocates, and so its elements never move in memory. Pushing
    /// to a full array fails.
    ///
    /// Any items and allocators can be used, but the array is
    /// [`StableRepr`](crate::stable_repr::StableRepr) only if both of them are.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::alloc::Global;
    /// use mora_lib::arrays::{Array, FixedArray, PushError};
    /// use mora_lib::primitives::Length;
    ///
    /// let capacity = Length::new(2).unwrap();
    /// let mut array = FixedArray::with_capacity_in(capacity, Global);
    /// array.push(1);
    /// array.push(2);
    /// assert_eq!(array.try_push(3), Err(PushError { value: 3 }));
    /// assert_eq!(array.as_slice(), [1, 2]);
    /// ```
    #[stable_repr(root=crate, repr=transparent)]
    #[must_use]
    pub struct FixedArray<TItem> {
        inner: DynamicArray<TItem, TAllocator>,
    }
}

impl_slice_traits!(FixedArray<TItem>);

#[cfg(feature = "std")]
impl<TItem> FixedArray<TItem> {
    /// Creates an empty array with room for exactly `capacity` elements.
    ///
    /// # Panics
    ///
    /// Panics if the allocation fails.
    #[inline]
    pub fn with_capacity(capacity: Length) -> Self {
        Self::with_capacity_in(capacity, std::alloc::Global)
    }
}

impl<TItem, TAllocator: Allocator> FixedArray<TItem, TAllocator> {
    /// Creates an empty array with room for exactly `capacity` elements.
    ///
    /// # Panics
    ///
    /// Panics if the allocation fails. See
    /// [`FixedArray::try_with_capacity_in`] for the version that doesn't.
    #[inline]
    pub fn with_capacity_in(capacity: Length, allocator: TAllocator) -> Self {
        match Self::try_with_capacity_in(capacity, allocator) {
            Ok(array) => array,
            Err(error) => raw::allocation_failed(error),
        }
    }

    /// Creates an empty array with room for exactly `capacity` elements.
    ///
    /// # Errors
    ///
    /// Returns [`AllocationError`] if the allocation fails.
    #[inline]
    pub fn try_with_capacity_in(capacity: Length, allocator: TAllocator) -> Result<Self, AllocationError> {
        let inner = DynamicArray::try_with_capacity_in(capacity, allocator)?;
        Ok(Self { inner })
    }

    /// Returns the underlying allocator.
    #[inline]
    pub const fn allocator(&self) -> &TAllocator {
        self.inner.allocator()
    }
}

impl<TItem, TAllocator: Allocator> Array for FixedArray<TItem, TAllocator> {
    type Item = TItem;

    #[inline]
    fn len(&self) -> Length {
        Array::len(&self.inner)
    }

    #[inline]
    fn capacity(&self) -> Length {
        self.inner.capacity()
    }

    #[inline]
    fn as_slice(&self) -> &[TItem] {
        self.inner.as_slice()
    }

    #[inline]
    fn as_mut_slice(&mut self) -> &mut [TItem] {
        self.inner.as_mut_slice()
    }

    #[inline]
    fn try_push(&mut self, value: TItem) -> Result<(), PushError<TItem>> {
        if self.is_full() {
            return Err(PushError { value });
        }
        unsafe { self.inner.push_unchecked(value) };
        Ok(())
    }

    #[inline]
    fn try_push_array<const N: usize>(&mut self, values: [TItem; N]) -> Result<(), PushError<[TItem; N]>> {
        if N > self.capacity().into_usize() - Array::len(self).into_usize() {
            return Err(PushError { value: values });
        }
        unsafe { self.inner.push_array_unchecked(values) };
        Ok(())
    }

    #[inline]
    fn try_push_slice<'a>(&mut self, values: &'a [TItem]) -> Result<(), PushError<&'a [TItem]>>
    where
        TItem: Clone,
    {
        if values.len() > self.capacity().into_usize() - Array::len(self).into_usize() {
            return Err(PushError { value: values });
        }
        unsafe { self.inner.push_slice_unchecked(values) };
        Ok(())
    }

    #[inline]
    fn try_pop(&mut self) -> Option<TItem> {
        self.inner.try_pop()
    }

    #[inline]
    fn truncate(&mut self, len: Length) {
        self.inner.truncate(len);
    }
}
