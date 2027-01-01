//! The [`DynamicArray`] type: an array that grows when needed.

use core::{
    alloc::Allocator,
    ptr::{self, NonNull},
    slice,
};

use mora_lib_macros::stable_repr;

use crate::primitives::Length;

use super::{AllocationError, Array, PushError, raw};

define_array! {
    /// A growable array: the counterpart of [`Vec`](https://doc.rust-lang.org/std/vec/struct.Vec.html)
    /// with a stable layout.
    ///
    /// It at least doubles its capacity when it runs out of room. It doesn't
    /// allocate until the first element is pushed.
    ///
    /// Any items and allocators can be used, but the array is
    /// [`StableRepr`](crate::stable_repr::StableRepr) only if both of them are.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::alloc::Global;
    /// use mora_lib::arrays::{Array, DynamicArray};
    ///
    /// let mut array = DynamicArray::new_in(Global);
    /// array.push(1);
    /// array.push(2);
    /// assert_eq!(array.as_slice(), [1, 2]);
    /// assert_eq!(array.pop(), 2);
    /// assert_eq!(array.try_pop(), Some(1));
    /// assert_eq!(array.try_pop(), None);
    /// ```
    #[stable_repr(root=crate)]
    #[must_use]
    pub struct DynamicArray<TItem> {
        buffer: NonNull<TItem>,
        len: Length,
        capacity: Length,
        allocator: TAllocator,
    }
}

impl_slice_traits!(DynamicArray<TItem>);

// SAFETY: the array owns its items, just like `Vec` does.
unsafe impl<TItem: Send, TAllocator: Allocator + Send> Send for DynamicArray<TItem, TAllocator> {}
unsafe impl<TItem: Sync, TAllocator: Allocator + Sync> Sync for DynamicArray<TItem, TAllocator> {}

#[cfg(feature = "std")]
impl<TItem> DynamicArray<TItem> {
    /// Creates an empty array, without allocating.
    #[inline]
    pub const fn new() -> Self {
        Self::new_in(std::alloc::Global)
    }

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

#[cfg(feature = "std")]
impl<TItem> Default for DynamicArray<TItem> {
    fn default() -> Self {
        Self::new()
    }
}

impl<TItem, TAllocator: Allocator> DynamicArray<TItem, TAllocator> {
    /// Creates an empty array, without allocating.
    #[inline]
    pub const fn new_in(allocator: TAllocator) -> Self {
        Self {
            buffer: NonNull::dangling(),
            len: Length::ZERO,
            capacity: Length::ZERO,
            allocator,
        }
    }

    /// Creates an empty array with room for exactly `capacity` elements.
    ///
    /// # Panics
    ///
    /// Panics if the allocation fails. See
    /// [`DynamicArray::try_with_capacity_in`] for the version that doesn't.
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
    pub fn try_with_capacity_in(capacity: Length, allocator: TAllocator) -> Result<Self, AllocationError> {
        Ok(Self {
            buffer: raw::allocate(&allocator, capacity)?,
            len: Length::ZERO,
            capacity,
            allocator,
        })
    }

    /// Returns the underlying allocator.
    #[inline]
    pub const fn allocator(&self) -> &TAllocator {
        &self.allocator
    }

    /// Makes room for at least `additional` more elements.
    ///
    /// # Panics
    ///
    /// Panics if the allocation fails. See [`DynamicArray::try_reserve`] for
    /// the version that doesn't.
    #[inline]
    pub fn reserve(&mut self, additional: Length) {
        if let Err(error) = self.try_reserve(additional) {
            raw::allocation_failed(error);
        }
    }

    /// Makes room for at least `additional` more elements.
    ///
    /// # Errors
    ///
    /// Returns [`AllocationError`] if the allocation fails. The array is not
    /// modified then.
    #[inline]
    pub fn try_reserve(&mut self, additional: Length) -> Result<(), AllocationError> {
        if additional.into_u32() <= self.capacity.into_u32() - self.len.into_u32() {
            return Ok(());
        }
        self.grow(additional)
    }

    /// Reallocates, so that there is room for at least `additional` more elements.
    /// Has to be called only if there is not enough of it.
    #[cold]
    #[inline(never)]
    fn grow(&mut self, additional: Length) -> Result<(), AllocationError> {
        let capacity = raw::grown_capacity(self.capacity, self.len, additional)?;
        self.buffer = unsafe { raw::grow(&self.allocator, self.buffer, self.capacity, capacity)? };
        self.capacity = capacity;
        Ok(())
    }

    /// Adds `value` at the end, without checking if there is room for it.
    ///
    /// # Safety
    ///
    /// The array must not be full.
    #[inline(always)]
    pub(super) unsafe fn push_unchecked(&mut self, value: TItem) {
        unsafe {
            self.buffer.add(self.len.into_usize()).write(value);
            // Doesn't exceed the capacity, and so `Length::MAX`.
            self.len = Length::new_unchecked(self.len.into_u32() + 1);
        }
    }

    /// Moves `values` to the end, without checking if there is room for them.
    ///
    /// # Safety
    ///
    /// There must be room for at least `N` more elements.
    #[inline(always)]
    pub(super) unsafe fn push_array_unchecked<const N: usize>(&mut self, values: [TItem; N]) {
        unsafe {
            self.buffer
                .add(self.len.into_usize())
                .cast::<[TItem; N]>()
                .write(values);
            self.add_len(N);
        }
    }

    /// Clones `values` to the end, without checking if there is room for them.
    ///
    /// # Safety
    ///
    /// There must be room for at least `values.len()` more elements.
    #[inline(always)]
    pub(super) unsafe fn push_slice_unchecked(&mut self, values: &[TItem])
    where
        TItem: Clone,
    {
        unsafe {
            raw::write_clones(self.buffer.add(self.len.into_usize()).as_ptr(), values);
            self.add_len(values.len());
        }
    }

    /// # Safety
    ///
    /// `additional` elements past the current length must be initialized, and
    /// within the capacity.
    #[inline(always)]
    #[allow(clippy::cast_possible_truncation)]
    const unsafe fn add_len(&mut self, additional: usize) {
        // Doesn't exceed the capacity, and so `Length::MAX`.
        self.len = unsafe { Length::new_unchecked(self.len.into_u32() + additional as u32) };
    }
}

impl<TItem, TAllocator: Allocator> Array for DynamicArray<TItem, TAllocator> {
    type Item = TItem;

    #[inline]
    fn len(&self) -> Length {
        self.len
    }

    #[inline]
    fn capacity(&self) -> Length {
        self.capacity
    }

    #[inline]
    fn as_slice(&self) -> &[TItem] {
        unsafe { slice::from_raw_parts(self.buffer.as_ptr(), self.len.into_usize()) }
    }

    #[inline]
    fn as_mut_slice(&mut self) -> &mut [TItem] {
        unsafe { slice::from_raw_parts_mut(self.buffer.as_ptr(), self.len.into_usize()) }
    }

    #[inline]
    fn try_push(&mut self, value: TItem) -> Result<(), PushError<TItem>> {
        if self.len == self.capacity && self.grow(raw::ONE).is_err() {
            return Err(PushError { value });
        }
        unsafe { self.push_unchecked(value) };
        Ok(())
    }

    #[inline]
    fn try_push_array<const N: usize>(&mut self, values: [TItem; N]) -> Result<(), PushError<[TItem; N]>> {
        let Ok(additional) = Length::try_from(N) else {
            return Err(PushError { value: values });
        };
        if self.try_reserve(additional).is_err() {
            return Err(PushError { value: values });
        }
        unsafe { self.push_array_unchecked(values) };
        Ok(())
    }

    #[inline]
    fn try_push_slice<'a>(&mut self, values: &'a [TItem]) -> Result<(), PushError<&'a [TItem]>>
    where
        TItem: Clone,
    {
        let Ok(additional) = Length::try_from(values.len()) else {
            return Err(PushError { value: values });
        };
        if self.try_reserve(additional).is_err() {
            return Err(PushError { value: values });
        }
        unsafe { self.push_slice_unchecked(values) };
        Ok(())
    }

    #[inline]
    fn try_pop(&mut self) -> Option<TItem> {
        let last = self.len.into_u32().checked_sub(1)?;
        unsafe {
            self.len = Length::new_unchecked(last);
            Some(self.buffer.add(self.len.into_usize()).read())
        }
    }

    #[inline]
    fn truncate(&mut self, len: Length) {
        if len >= self.len {
            return;
        }
        let removed = ptr::from_mut(&mut self.as_mut_slice()[len.into_usize()..]);
        // Has to be updated first, in case dropping an item panics.
        self.len = len;
        unsafe { removed.drop_in_place() };
    }
}

impl<TItem, TAllocator: Allocator> Drop for DynamicArray<TItem, TAllocator> {
    fn drop(&mut self) {
        unsafe { raw::drop_buffer(&self.allocator, self.buffer, self.capacity, self.len) };
    }
}
