//! The [`InlineArray`] type: an array that allocates only when it gets long.

use core::{
    alloc::Allocator,
    mem::{ManuallyDrop, MaybeUninit},
    ptr::{self, NonNull},
    slice,
};

use mora_lib_macros::stable_repr;

use crate::{primitives::Length, stable_repr::StableRepr};

use super::{AllocationError, Array, PushError, raw};

/// Either inlined items or a pointer to an allocated buffer. Which one it is
/// has to be tracked by the owner.
#[repr(C)]
union Storage<TItem, const N: usize> {
    inlined: ManuallyDrop<[MaybeUninit<TItem>; N]>,
    buffer: NonNull<TItem>,
}

// SAFETY: it is `#[repr(C)]`, and all of its fields are `StableRepr`. It can't
// use `#[stable_repr]`, since that doesn't support unions.
unsafe impl<TItem: StableRepr, const N: usize> StableRepr for Storage<TItem, N> {
    const CHECK: () = {
        crate::hidden::is_stable_repr::<ManuallyDrop<[MaybeUninit<TItem>; N]>>();
        crate::hidden::is_stable_repr::<NonNull<TItem>>();
    };
}

define_array! {
    /// A growable array, that keeps up to `N` elements inside of the struct.
    ///
    /// It allocates only when it needs room for more than `N` elements. All of
    /// them are moved to the allocated buffer then, and never come back, even
    /// if the array gets shorter. From there it at least doubles its capacity
    /// when it runs out of room.
    ///
    /// The inlined elements share memory with the pointer to the buffer, so
    /// those that fit in the size of a pointer are stored for free.
    ///
    /// Any items and allocators can be used, but the array is
    /// [`StableRepr`](crate::stable_repr::StableRepr) only if both of them are.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::alloc::Global;
    /// use mora_lib::arrays::{Array, InlineArray};
    ///
    /// let mut array = InlineArray::<_, 2, _>::new_in(Global);
    /// array.push(1);
    /// array.push(2);
    /// assert!(array.is_inlined());
    /// array.push(3);
    /// assert!(!array.is_inlined());
    /// assert_eq!(array.as_slice(), [1, 2, 3]);
    /// ```
    #[stable_repr(root=crate)]
    #[must_use]
    pub struct InlineArray<TItem, const N: usize> {
        storage: Storage<TItem, N>,
        len: Length,
        // Equal to `N` if items are inlined, and greater otherwise.
        capacity: Length,
        allocator: TAllocator,
    }
}

impl_slice_traits!(InlineArray<TItem, const N: usize>);

// SAFETY: the array owns its items, just like `Vec` does.
unsafe impl<TItem: Send, const N: usize, TAllocator: Allocator + Send> Send for InlineArray<TItem, N, TAllocator> {}
unsafe impl<TItem: Sync, const N: usize, TAllocator: Allocator + Sync> Sync for InlineArray<TItem, N, TAllocator> {}

#[cfg(feature = "std")]
impl<TItem, const N: usize> InlineArray<TItem, N> {
    /// Creates an empty array, without allocating.
    #[inline]
    pub const fn new() -> Self {
        Self::new_in(std::alloc::Global)
    }

    /// Creates an empty array with room for `capacity` elements, or `N` if
    /// that is greater.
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
impl<TItem, const N: usize> Default for InlineArray<TItem, N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<TItem, const N: usize, TAllocator: Allocator> InlineArray<TItem, N, TAllocator> {
    /// `N` as [`Length`]. Fails to compile if it is out of range.
    const INLINE_CAPACITY: Length = {
        assert!(N <= Length::MAX.into_usize(), "`N` is greater than `Length::MAX`");
        #[allow(clippy::cast_possible_truncation)]
        unsafe {
            Length::new_unchecked(N as u32)
        }
    };

    /// Creates an empty array, without allocating.
    #[inline]
    pub const fn new_in(allocator: TAllocator) -> Self {
        Self {
            storage: Storage {
                inlined: ManuallyDrop::new([const { MaybeUninit::uninit() }; N]),
            },
            len: Length::ZERO,
            capacity: Self::INLINE_CAPACITY,
            allocator,
        }
    }

    /// Creates an empty array with room for `capacity` elements, or `N` if
    /// that is greater.
    ///
    /// # Panics
    ///
    /// Panics if the allocation fails. See
    /// [`InlineArray::try_with_capacity_in`] for the version that doesn't.
    #[inline]
    pub fn with_capacity_in(capacity: Length, allocator: TAllocator) -> Self {
        match Self::try_with_capacity_in(capacity, allocator) {
            Ok(array) => array,
            Err(error) => raw::allocation_failed(error),
        }
    }

    /// Creates an empty array with room for `capacity` elements, or `N` if
    /// that is greater.
    ///
    /// # Errors
    ///
    /// Returns [`AllocationError`] if the allocation fails.
    pub fn try_with_capacity_in(capacity: Length, allocator: TAllocator) -> Result<Self, AllocationError> {
        let mut array = Self::new_in(allocator);
        if capacity > Self::INLINE_CAPACITY {
            array.storage.buffer = raw::allocate(&array.allocator, capacity)?;
            array.capacity = capacity;
        }
        Ok(array)
    }

    /// Returns the underlying allocator.
    #[inline]
    pub const fn allocator(&self) -> &TAllocator {
        &self.allocator
    }

    /// Returns `true` if elements are kept inside of the struct.
    #[inline]
    #[must_use]
    pub const fn is_inlined(&self) -> bool {
        self.capacity.into_u32() == Self::INLINE_CAPACITY.into_u32()
    }

    /// Makes room for at least `additional` more elements.
    ///
    /// # Panics
    ///
    /// Panics if the allocation fails. See [`InlineArray::try_reserve`] for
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

    /// Moves elements to a bigger buffer, with room for at least `additional` more of
    /// them. Has to be called only if there is not enough of it.
    #[cold]
    #[inline(never)]
    fn grow(&mut self, additional: Length) -> Result<(), AllocationError> {
        // Always greater than the current capacity, and so than `N`.
        let capacity = raw::grown_capacity(self.capacity, self.len, additional)?;
        let buffer = if self.is_inlined() {
            let buffer = raw::allocate::<TItem, _>(&self.allocator, capacity)?;
            unsafe { ptr::copy_nonoverlapping(self.as_ptr(), buffer.as_ptr(), self.len.into_usize()) };
            buffer
        } else {
            unsafe { raw::grow(&self.allocator, self.storage.buffer, self.capacity, capacity)? }
        };
        self.storage.buffer = buffer;
        self.capacity = capacity;
        Ok(())
    }

    /// Returns a pointer to the first element, no matter where it is stored.
    #[inline(always)]
    const fn as_ptr(&self) -> *const TItem {
        if self.is_inlined() {
            (&raw const self.storage).cast()
        } else {
            unsafe { self.storage.buffer.as_ptr() }
        }
    }

    /// Returns a mutable pointer to the first element, no matter where it is stored.
    #[inline(always)]
    const fn as_mut_ptr(&mut self) -> *mut TItem {
        if self.is_inlined() {
            (&raw mut self.storage).cast()
        } else {
            unsafe { self.storage.buffer.as_ptr() }
        }
    }
}

impl<TItem, const N: usize, TAllocator: Allocator> Array for InlineArray<TItem, N, TAllocator> {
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
        unsafe { slice::from_raw_parts(self.as_ptr(), self.len.into_usize()) }
    }

    #[inline]
    fn as_mut_slice(&mut self) -> &mut [TItem] {
        unsafe { slice::from_raw_parts_mut(self.as_mut_ptr(), self.len.into_usize()) }
    }

    #[inline]
    fn try_push(&mut self, value: TItem) -> Result<(), PushError<TItem>> {
        if self.len == self.capacity && self.grow(raw::ONE).is_err() {
            return Err(PushError { value });
        }
        unsafe {
            self.as_mut_ptr().add(self.len.into_usize()).write(value);
            // Doesn't exceed the capacity, and so `Length::MAX`.
            self.len = Length::new_unchecked(self.len.into_u32() + 1);
        }
        Ok(())
    }

    #[inline]
    fn try_push_array<const M: usize>(&mut self, values: [TItem; M]) -> Result<(), PushError<[TItem; M]>> {
        let Ok(additional) = Length::try_from(M) else {
            return Err(PushError { value: values });
        };
        if self.try_reserve(additional).is_err() {
            return Err(PushError { value: values });
        }
        unsafe {
            self.as_mut_ptr()
                .add(self.len.into_usize())
                .cast::<[TItem; M]>()
                .write(values);
            // Doesn't exceed the capacity, and so `Length::MAX`.
            self.len = Length::new_unchecked(self.len.into_u32() + additional.into_u32());
        }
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
        unsafe {
            raw::write_clones(self.as_mut_ptr().add(self.len.into_usize()), values);
            // Doesn't exceed the capacity, and so `Length::MAX`.
            self.len = Length::new_unchecked(self.len.into_u32() + additional.into_u32());
        }
        Ok(())
    }

    #[inline]
    fn try_pop(&mut self) -> Option<TItem> {
        let last = self.len.into_u32().checked_sub(1)?;
        unsafe {
            self.len = Length::new_unchecked(last);
            Some(self.as_ptr().add(self.len.into_usize()).read())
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

impl<TItem, const N: usize, TAllocator: Allocator> Drop for InlineArray<TItem, N, TAllocator> {
    fn drop(&mut self) {
        if self.is_inlined() {
            self.clear();
        } else {
            unsafe { raw::drop_buffer(&self.allocator, self.storage.buffer, self.capacity, self.len) };
        }
    }
}
