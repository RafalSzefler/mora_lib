//! Helpers for managing buffers of `TItem`.
//!
//! Buffers of size zero, i.e. with zero capacity or with zero-sized items, are
//! never allocated, and are represented by dangling pointers.

use core::{
    alloc::{Allocator, Layout},
    mem::MaybeUninit,
    ptr::{self, NonNull},
    slice,
};

use crate::primitives::Length;

use super::AllocationError;

/// The number of elements to make room for on push.
pub(super) const ONE: Length = unsafe { Length::new_unchecked(1) };

/// The smallest capacity to grow to, so that tiny arrays don't reallocate on
/// each of the first few pushes.
const MIN_GROWN_CAPACITY: u32 = 4;

/// Returns the capacity to grow to, in order to fit `additional` elements on
/// top of `len`: at least twice the `capacity`, unless [`Length::MAX`] is hit.
pub(super) fn grown_capacity(capacity: Length, len: Length, additional: Length) -> Result<Length, AllocationError> {
    let required = len
        .into_u32()
        .checked_add(additional.into_u32())
        .ok_or(AllocationError::CapacityOverflow)?;
    let doubled = capacity
        .into_u32()
        .saturating_mul(2)
        .clamp(MIN_GROWN_CAPACITY, Length::MAX.into_u32());
    Length::new(required.max(doubled)).map_err(|_| AllocationError::CapacityOverflow)
}

/// Allocates a buffer for `capacity` items.
pub(super) fn allocate<TItem, TAllocator: Allocator>(
    allocator: &TAllocator,
    capacity: Length,
) -> Result<NonNull<TItem>, AllocationError> {
    let layout = Layout::array::<TItem>(capacity.into_usize()).map_err(|_| AllocationError::CapacityOverflow)?;
    if layout.size() == 0 {
        return Ok(NonNull::dangling());
    }
    match allocator.allocate(layout) {
        Ok(buffer) => Ok(buffer.cast()),
        Err(_) => Err(AllocationError::OutOfMemory),
    }
}

/// Moves a buffer to a bigger one. On error the old buffer remains valid.
///
/// # Safety
///
/// `buffer` must come from this module, with the same `allocator`, `TItem` and
/// `old_capacity`. `new_capacity` must not be less than `old_capacity`.
pub(super) unsafe fn grow<TItem, TAllocator: Allocator>(
    allocator: &TAllocator,
    buffer: NonNull<TItem>,
    old_capacity: Length,
    new_capacity: Length,
) -> Result<NonNull<TItem>, AllocationError> {
    let old_layout = unsafe { existing_layout::<TItem>(old_capacity) };
    if old_layout.size() == 0 {
        return allocate(allocator, new_capacity);
    }

    let new_layout = Layout::array::<TItem>(new_capacity.into_usize()).map_err(|_| AllocationError::CapacityOverflow)?;
    match unsafe { allocator.grow(buffer.cast(), old_layout, new_layout) } {
        Ok(buffer) => Ok(buffer.cast()),
        Err(_) => Err(AllocationError::OutOfMemory),
    }
}

/// Clones `values` to `target`. If cloning panics, then the already created
/// clones are dropped.
///
/// # Safety
///
/// `target` must be aligned and valid for writes of `values.len()` items, and
/// must not overlap with `values`.
#[inline]
pub(super) unsafe fn write_clones<TItem: Clone>(target: *mut TItem, values: &[TItem]) {
    let target = unsafe { slice::from_raw_parts_mut(target.cast::<MaybeUninit<TItem>>(), values.len()) };
    target.write_clone_of_slice(values);
}

/// Drops `len` items, and then deallocates the buffer, even if dropping items
/// panics.
///
/// # Safety
///
/// `buffer` must come from this module, with the same `allocator`, `TItem` and
/// `capacity`. The first `len` items must be initialized. Neither the buffer
/// nor the items can be used afterwards.
pub(super) unsafe fn drop_buffer<TItem, TAllocator: Allocator>(
    allocator: &TAllocator,
    buffer: NonNull<TItem>,
    capacity: Length,
    len: Length,
) {
    struct Guard<'a, TItem, TAllocator: Allocator> {
        allocator: &'a TAllocator,
        buffer: NonNull<TItem>,
        capacity: Length,
    }

    impl<TItem, TAllocator: Allocator> Drop for Guard<'_, TItem, TAllocator> {
        fn drop(&mut self) {
            let layout = unsafe { existing_layout::<TItem>(self.capacity) };
            if layout.size() != 0 {
                unsafe { self.allocator.deallocate(self.buffer.cast(), layout) };
            }
        }
    }

    let _guard = Guard {
        allocator,
        buffer,
        capacity,
    };
    unsafe { ptr::slice_from_raw_parts_mut(buffer.as_ptr(), len.into_usize()).drop_in_place() };
}

/// Returns the layout of an already allocated buffer.
///
/// # Safety
///
/// `Layout::array::<TItem>(capacity)` must have already succeeded.
#[inline]
unsafe fn existing_layout<TItem>(capacity: Length) -> Layout {
    unsafe { Layout::array::<TItem>(capacity.into_usize()).unwrap_unchecked() }
}

/// Panics because of an allocation error. Not inlined, since it is rarely needed.
#[cold]
#[inline(never)]
pub(super) fn allocation_failed(error: AllocationError) -> ! {
    panic!("failed to allocate memory for an array: {error}");
}
