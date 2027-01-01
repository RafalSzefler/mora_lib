//! The hash table itself: the "Swiss table" algorithm from Abseil.
//!
//! A table with `capacity` slots, where `capacity` is `2^n - 1`, is a single
//! allocation:
//!
//! ```text
//! | padding | slot[capacity - 1] ... slot[0] | ctrl[0] ... ctrl[capacity - 1] | SENTINEL | clones |
//!                                            ^ `RawTable::ctrl`
//! ```
//!
//! `clones` are copies of the first `Group::WIDTH - 1` control bytes, so that a
//! group can be loaded starting from any position. If there are fewer slots than
//! that, then the remaining bytes are always [`EMPTY`]. Unlike in Abseil, slots
//! are stored backwards, and before control bytes. This way both can be accessed
//! through a single pointer, without knowing the capacity.
//!
//! A hash is split into two parts: the lowest bits tell where to start probing,
//! and the 7 highest ones are the tag stored in the control byte. Groups are
//! probed quadratically, until one with an [`EMPTY`] byte is found. There always
//! is one, because at most 7/8 of slots are either full or [`DELETED`].

use core::{
    alloc::{Allocator, Layout},
    hint::cold_path,
    marker::PhantomData,
    mem,
    ptr::{self, NonNull},
};

use mora_lib_macros::stable_repr;

use crate::{arrays::AllocationError, primitives::Length};

use super::group::{BitMask, DELETED, EMPTY, Group, SENTINEL};

/// The smallest capacity to grow to on insert, so that tiny tables don't
/// reallocate on each of the first few of these.
const MIN_GROWN_CAPACITY: u64 = 3;

/// Control bytes of all tables without slots. Never written to.
static EMPTY_TABLE: [u8; Group::WIDTH] = {
    let mut ctrl = [EMPTY; Group::WIDTH];
    ctrl[0] = SENTINEL;
    ctrl
};

/// Returns the greatest number of slots that can be either full or [`DELETED`].
#[inline]
const fn max_load(capacity: u32) -> u32 {
    if Group::WIDTH == 8 && capacity == 7 {
        // All bytes of a group are used, and one of these has to be empty.
        return 6;
    }
    // For smaller tables there are empty bytes past the clones.
    capacity - capacity / 8
}

/// Returns the smallest valid capacity with [`max_load`] of at least `len`. May
/// be greater than `u32::MAX`.
#[inline]
const fn capacity_for(len: u32) -> u64 {
    let len = len as u64;
    if len == 0 {
        return 0;
    }
    if Group::WIDTH == 8 && len == 7 {
        return 15;
    }
    let slots = len + (len - 1) / 7;
    u64::MAX >> slots.leading_zeros()
}

/// Returns the part of the hash that is stored in control bytes.
#[inline(always)]
const fn tag(hash: u64) -> u8 {
    (hash >> 57) as u8
}

/// Positions of consecutive groups to look at.
struct Probe {
    position: usize,
    stride: usize,
    mask: usize,
}

impl Probe {
    /// Returns the slot at the given offset in the current group.
    #[inline(always)]
    const fn slot(&self, offset: usize) -> usize {
        (self.position + offset) & self.mask
    }

    /// Visits every group exactly once, before it starts to repeat itself.
    #[inline(always)]
    fn advance(&mut self) {
        self.stride += Group::WIDTH;
        self.position = (self.position + self.stride) & self.mask;
        debug_assert!(self.stride <= self.mask, "the table has no empty slots");
    }
}

/// Neither frees the memory, nor drops items by itself. Every method that takes
/// an allocator has to be given the same one each time.
#[stable_repr(root=crate)]
pub(super) struct RawTable<TItem> {
    ctrl: NonNull<u8>,
    /// The number of slots, either zero or `2^n - 1`. Also the mask for
    /// positions, one of which belongs to the sentinel.
    capacity: u32,
    /// The number of [`EMPTY`] slots that can still be filled.
    growth_left: u32,
    len: Length,
    marker: PhantomData<TItem>,
}

impl<TItem> RawTable<TItem> {
    /// Creates an empty table, without allocating.
    #[inline]
    pub(super) const fn new() -> Self {
        Self {
            ctrl: NonNull::from_ref(&EMPTY_TABLE).cast(),
            capacity: 0,
            growth_left: 0,
            len: Length::ZERO,
            marker: PhantomData,
        }
    }

    /// Creates an empty table with room for at least `len` items.
    pub(super) fn with_room_for<TAllocator: Allocator>(
        len: Length,
        allocator: &TAllocator,
    ) -> Result<Self, AllocationError> {
        Self::allocate(capacity_for(len.into_u32()), allocator)
    }

    /// `capacity` has to be a valid one, except that it may be too big.
    fn allocate<TAllocator: Allocator>(capacity: u64, allocator: &TAllocator) -> Result<Self, AllocationError> {
        if capacity == 0 {
            return Ok(Self::new());
        }
        let capacity = u32::try_from(capacity).map_err(|_| AllocationError::CapacityOverflow)?;
        let (layout, ctrl_offset) = Self::layout(capacity).ok_or(AllocationError::CapacityOverflow)?;
        let buffer = allocator
            .allocate(layout)
            .map_err(|_| AllocationError::OutOfMemory)?
            .cast::<u8>();

        let mut table = Self {
            ctrl: unsafe { buffer.add(ctrl_offset) },
            capacity,
            growth_left: 0,
            len: Length::ZERO,
            marker: PhantomData,
        };
        unsafe { table.reset() };
        Ok(table)
    }

    /// Returns the layout of the allocation, and the offset of control bytes.
    #[inline]
    fn layout(capacity: u32) -> Option<(Layout, usize)> {
        let capacity = capacity as usize;
        let align = align_of::<TItem>().max(Group::WIDTH);
        let ctrl_offset = capacity
            .checked_mul(size_of::<TItem>())?
            .checked_next_multiple_of(align)?;
        let size = ctrl_offset.checked_add(capacity)?.checked_add(Group::WIDTH)?;
        Some((Layout::from_size_align(size, align).ok()?, ctrl_offset))
    }

    /// Frees the memory, without dropping items.
    ///
    /// # Safety
    ///
    /// The table can't be used afterwards.
    #[inline]
    pub(super) unsafe fn deallocate<TAllocator: Allocator>(&self, allocator: &TAllocator) {
        if self.capacity != 0 {
            unsafe {
                // Has already succeeded when the table was allocated.
                let (layout, ctrl_offset) = Self::layout(self.capacity).unwrap_unchecked();
                allocator.deallocate(self.ctrl.sub(ctrl_offset), layout);
            }
        }
    }

    /// Drops items and frees the memory, even if dropping panics.
    ///
    /// # Safety
    ///
    /// The table can't be used afterwards. `remaining` has to iterate over
    /// initialized items of this table, that are not going to be used either.
    #[inline]
    pub(super) unsafe fn destroy<TAllocator: Allocator>(&self, remaining: RawIter<TItem>, allocator: &TAllocator) {
        let _guard = DeallocateOnDrop { table: self, allocator };
        unsafe { remaining.drop_items() };
    }

    /// Returns the number of items.
    #[inline(always)]
    pub(super) const fn len(&self) -> Length {
        self.len
    }

    /// Returns the number of items that fit without rehashing.
    #[inline(always)]
    pub(super) const fn room(&self) -> Length {
        // Not greater than `max_load(u32::MAX)`, and so than `Length::MAX`.
        unsafe { Length::new_unchecked(self.len.into_u32() + self.growth_left) }
    }

    /// Returns the mask that wraps positions around.
    #[inline(always)]
    const fn mask(&self) -> usize {
        self.capacity as usize
    }

    /// Returns `true` if every group contains all control bytes.
    #[inline(always)]
    const fn is_single_group(&self) -> bool {
        self.mask() < Group::WIDTH
    }

    /// Returns a pointer to the item in the given slot.
    ///
    /// # Safety
    ///
    /// `slot` must be less than the capacity.
    #[inline(always)]
    pub(super) const unsafe fn item(&self, slot: usize) -> NonNull<TItem> {
        // Two steps, so that the last one becomes a constant displacement.
        unsafe { self.ctrl.cast::<TItem>().sub(slot).sub(1) }
    }

    /// Returns the control byte at the given position.
    ///
    /// # Safety
    ///
    /// `position` must not be greater than the capacity.
    #[inline(always)]
    const unsafe fn ctrl(&self, position: usize) -> u8 {
        unsafe { self.ctrl.add(position).read() }
    }

    /// Sets the control byte together with its clone.
    ///
    /// # Safety
    ///
    /// `slot` must be less than the capacity.
    #[inline(always)]
    const unsafe fn set_ctrl(&mut self, slot: usize, value: u8) {
        const CLONES: usize = Group::WIDTH - 1;
        // If there is no clone, then this is `slot` again.
        let clone = (slot.wrapping_sub(CLONES) & self.mask()) + (CLONES & self.mask());
        unsafe {
            self.ctrl.add(slot).write(value);
            self.ctrl.add(clone).write(value);
        }
    }

    /// Returns the group that starts at the given position.
    ///
    /// # Safety
    ///
    /// `position` must not be greater than the capacity.
    #[inline(always)]
    unsafe fn group(&self, position: usize) -> Group {
        unsafe { Group::load(self.ctrl.add(position).as_ptr()) }
    }

    /// Makes all slots empty, without dropping items.
    ///
    /// # Safety
    ///
    /// The table must be allocated.
    unsafe fn reset(&mut self) {
        unsafe {
            self.ctrl.write_bytes(EMPTY, self.mask() + Group::WIDTH);
            self.ctrl.add(self.mask()).write(SENTINEL);
        }
        self.len = Length::ZERO;
        self.growth_left = max_load(self.capacity);
    }

    /// Starts probing for the given hash.
    #[inline(always)]
    #[allow(clippy::cast_possible_truncation)]
    const fn probe(&self, hash: u64) -> Probe {
        Probe {
            position: hash as usize & self.mask(),
            stride: 0,
            mask: self.mask(),
        }
    }

    /// Returns the slot of the item with the given hash, for which `eq` returns
    /// `true`.
    #[inline(always)]
    pub(super) fn find(&self, hash: u64, mut eq: impl FnMut(&TItem) -> bool) -> Option<usize> {
        let mut probe = self.probe(hash);
        loop {
            let group = unsafe { self.group(probe.position) };
            for offset in group.match_tag(tag(hash)) {
                let slot = probe.slot(offset);
                if eq(unsafe { self.item(slot).as_ref() }) {
                    return Some(slot);
                }
                cold_path();
            }
            if group.match_empty().has_any() {
                return None;
            }
            cold_path();
            probe.advance();
        }
    }

    /// Same as [`RawTable::find`], but if there is no such item, then returns
    /// `Err` with the slot to pass to [`RawTable::prepare_insert`].
    #[inline(always)]
    pub(super) fn find_or_vacant(&self, hash: u64, mut eq: impl FnMut(&TItem) -> bool) -> Result<usize, usize> {
        let mut probe = self.probe(hash);
        loop {
            let group = unsafe { self.group(probe.position) };
            for offset in group.match_tag(tag(hash)) {
                let slot = probe.slot(offset);
                if eq(unsafe { self.item(slot).as_ref() }) {
                    return Ok(slot);
                }
                cold_path();
            }
            if group.match_empty().has_any() {
                if probe.stride == 0 {
                    return Err(probe.slot(group.match_empty_or_deleted().lowest()));
                }
                cold_path();
                // One of the previous groups may have a deleted slot.
                return Err(self.find_vacant(hash));
            }
            cold_path();
            probe.advance();
        }
    }

    /// Returns the first slot that is not full.
    ///
    /// If all of them are, which is possible only for tiny tables, then returns
    /// any position up to, and including, the sentinel.
    #[inline(always)]
    fn find_vacant(&self, hash: u64) -> usize {
        let mut probe = self.probe(hash);
        loop {
            let vacant = unsafe { self.group(probe.position) }.match_empty_or_deleted();
            if vacant.has_any() {
                return probe.slot(vacant.lowest());
            }
            cold_path();
            probe.advance();
        }
    }

    /// Makes room for an item if there is none, and returns the slot to pass to
    /// [`RawTable::insert`].
    ///
    /// On error the table is not modified.
    ///
    /// # Safety
    ///
    /// `vacant` must come from [`RawTable::find_or_vacant`], called with the
    /// same `hash`. The table must not be modified in between.
    #[inline(always)]
    pub(super) unsafe fn prepare_insert<TAllocator: Allocator>(
        &mut self,
        hash: u64,
        vacant: usize,
        hash_item: impl Fn(&TItem) -> u64,
        allocator: &TAllocator,
    ) -> Result<usize, AllocationError> {
        // Deleted slots can always be reused. This also rejects positions of
        // the sentinel and of full slots, since there is no growth left then.
        if self.growth_left == 0 && unsafe { self.ctrl(vacant) } != DELETED {
            cold_path();
            self.rehash(1, hash_item, allocator)?;
            return Ok(self.find_vacant(hash));
        }
        Ok(vacant)
    }

    /// # Safety
    ///
    /// `slot` must come from [`RawTable::prepare_insert`], called with the same
    /// `hash`. The table must not be modified in between.
    #[inline(always)]
    pub(super) unsafe fn insert(&mut self, hash: u64, slot: usize, item: TItem) {
        unsafe {
            self.growth_left -= u32::from(self.ctrl(slot) == EMPTY);
            self.set_ctrl(slot, tag(hash));
            self.item(slot).write(item);
            self.len = Length::new_unchecked(self.len.into_u32() + 1);
        }
    }

    /// Marks the slot as not full, without dropping the item.
    ///
    /// # Safety
    ///
    /// The slot must be full. The item must not be used afterwards, unless it
    /// is moved out.
    #[inline(always)]
    pub(super) unsafe fn erase(&mut self, slot: usize) {
        unsafe {
            let reusable = self.was_never_in_full_group(slot);
            self.set_ctrl(slot, if reusable { EMPTY } else { DELETED });
            self.growth_left += u32::from(reusable);
            self.len = Length::new_unchecked(self.len.into_u32() - 1);
        }
    }

    /// Returns `true` if every group with this slot has an empty one. Then no
    /// probe sequence has ever gone past it, and so there is no need for a
    /// tombstone.
    ///
    /// # Safety
    ///
    /// `slot` must be less than the capacity.
    #[inline(always)]
    unsafe fn was_never_in_full_group(&self, slot: usize) -> bool {
        if self.is_single_group() {
            return true;
        }
        let before = slot.wrapping_sub(Group::WIDTH) & self.mask();
        let (before, after) = unsafe { (self.group(before).match_empty(), self.group(slot).match_empty()) };
        // If there are none, then this is at least the width.
        before.leading_zeros() + after.lowest() < Group::WIDTH
    }

    /// Makes room for at least `additional` more items.
    #[inline]
    pub(super) fn reserve<TAllocator: Allocator>(
        &mut self,
        additional: Length,
        hash_item: impl Fn(&TItem) -> u64,
        allocator: &TAllocator,
    ) -> Result<(), AllocationError> {
        if additional.into_u32() <= self.growth_left {
            return Ok(());
        }
        self.rehash(additional.into_u32(), hash_item, allocator)
    }

    /// Makes room for at least `additional` more items, assuming that there is
    /// none: either by getting rid of tombstones, or by growing.
    #[cold]
    #[inline(never)]
    fn rehash<TAllocator: Allocator>(
        &mut self,
        additional: u32,
        hash_item: impl Fn(&TItem) -> u64,
        allocator: &TAllocator,
    ) -> Result<(), AllocationError> {
        let required = self
            .len
            .into_u32()
            .checked_add(additional)
            .ok_or(AllocationError::CapacityOverflow)?;

        // Abseil does it up to a load of 25/32, which saves memory. But then few
        // slots are reclaimed at a time, and so a nearly full table, with items
        // constantly being replaced, is rehashed over and over. Here at least
        // half of the usable slots are reclaimed, like in the standard library.
        if !self.is_single_group() && required <= max_load(self.capacity) / 2 {
            self.rehash_in_place(hash_item);
            return Ok(());
        }

        let grown = (u64::from(self.capacity) * 2 + 1).max(MIN_GROWN_CAPACITY);
        let result = self.resize(capacity_for(required).max(grown), &hash_item, allocator);
        if result.is_err() && required <= max_load(self.capacity) {
            // There is enough room, it is just worth to have more of it.
            self.rehash_in_place(hash_item);
            return Ok(());
        }
        result
    }

    /// Reallocates the table so that there is no room for more items than
    /// necessary, unless that wouldn't make it smaller.
    pub(super) fn shrink<TAllocator: Allocator>(
        &mut self,
        hash_item: impl Fn(&TItem) -> u64,
        allocator: &TAllocator,
    ) -> Result<(), AllocationError> {
        let capacity = capacity_for(self.len.into_u32());
        if capacity >= u64::from(self.capacity) {
            return Ok(());
        }
        self.resize(capacity, &hash_item, allocator)
    }

    /// Moves all items to a new table. `capacity` has to be a valid one, except
    /// that it may be too big, and all items have to fit.
    fn resize<TAllocator: Allocator>(
        &mut self,
        capacity: u64,
        hash_item: impl Fn(&TItem) -> u64,
        allocator: &TAllocator,
    ) -> Result<(), AllocationError> {
        // Items are owned by the old table until everything is moved. And so the
        // length of the new one is not updated until then.
        let mut guard = DestroyOnDrop {
            table: Self::allocate(capacity, allocator)?,
            allocator,
        };
        let table = &mut guard.table;
        for item in self.iter() {
            let hash = hash_item(unsafe { item.as_ref() });
            let slot = table.find_vacant(hash);
            unsafe {
                table.set_ctrl(slot, tag(hash));
                table.item(slot).copy_from_nonoverlapping(item, 1);
            }
        }
        table.len = self.len;
        table.growth_left -= self.len.into_u32();

        let old = mem::replace(self, guard.into_table());
        unsafe { old.deallocate(allocator) };
        Ok(())
    }

    /// Gets rid of tombstones, without allocating.
    ///
    /// The table must not be a single group. These never have tombstones.
    fn rehash_in_place(&mut self, hash_item: impl Fn(&TItem) -> u64) {
        /// Drops items that are not at the right place yet if hashing panics.
        struct Guard<'a, TItem> {
            table: &'a mut RawTable<TItem>,
        }

        impl<TItem> Drop for Guard<'_, TItem> {
            fn drop(&mut self) {
                let table = &mut *self.table;
                // In case dropping panics too.
                table.growth_left = 0;
                for slot in 0..table.mask() {
                    unsafe {
                        if table.ctrl(slot) == DELETED {
                            table.set_ctrl(slot, EMPTY);
                            table.len = Length::new_unchecked(table.len.into_u32() - 1);
                            table.item(slot).drop_in_place();
                        }
                    }
                }
                table.growth_left = max_load(table.capacity) - table.len.into_u32();
            }
        }

        debug_assert!(!self.is_single_group());

        let mask = self.mask();
        // From now on "deleted" stands for "full, but not rehashed yet".
        unsafe {
            for ctrl in NonNull::slice_from_raw_parts(self.ctrl, mask).as_mut() {
                *ctrl = if *ctrl < EMPTY { DELETED } else { EMPTY };
            }
            self.ctrl
                .add(mask + 1)
                .copy_from_nonoverlapping(self.ctrl, Group::WIDTH - 1);
        }

        let guard = Guard { table: self };
        let table = &mut *guard.table;
        for slot in 0..mask {
            unsafe {
                while table.ctrl(slot) == DELETED {
                    let item = table.item(slot);
                    let hash = hash_item(item.as_ref());
                    let target = table.find_vacant(hash);

                    let start = table.probe(hash).position;
                    let group_of = |position: usize| (position.wrapping_sub(start) & mask) / Group::WIDTH;
                    if group_of(target) == group_of(slot) {
                        // Moving it wouldn't make it any faster to find.
                        table.set_ctrl(slot, tag(hash));
                        break;
                    }

                    let was_empty = table.ctrl(target) == EMPTY;
                    table.set_ctrl(target, tag(hash));
                    if was_empty {
                        table.set_ctrl(slot, EMPTY);
                        table.item(target).copy_from_nonoverlapping(item, 1);
                    } else {
                        // This slot has a different item now, handle it next.
                        table.item(target).swap(item);
                    }
                }
            }
        }
        table.growth_left = max_load(table.capacity) - table.len.into_u32();
        mem::forget(guard);
    }

    /// Drops all items, but keeps the memory.
    pub(super) fn clear(&mut self) {
        /// Makes slots empty even if dropping panics.
        struct Guard<'a, TItem> {
            table: &'a mut RawTable<TItem>,
        }

        impl<TItem> Drop for Guard<'_, TItem> {
            fn drop(&mut self) {
                unsafe { self.table.reset() };
            }
        }

        if self.capacity == 0 {
            return;
        }
        let guard = Guard { table: self };
        unsafe { guard.table.iter().drop_items() };
    }

    /// Clones all items to a new table.
    pub(super) fn try_clone<TAllocator: Allocator>(&self, allocator: &TAllocator) -> Result<Self, AllocationError>
    where
        TItem: Clone,
    {
        if self.len == Length::ZERO {
            return Ok(Self::new());
        }

        let mut guard = DestroyOnDrop {
            table: Self::allocate(u64::from(self.capacity), allocator)?,
            allocator,
        };
        let table = &mut guard.table;
        let mut slots = self.iter();
        while let Some(slot) = slots.next_slot() {
            unsafe {
                table.item(slot).write(self.item(slot).as_ref().clone());
                if mem::needs_drop::<TItem>() {
                    // In case the next clone panics. Any tag will do.
                    table.set_ctrl(slot, 0);
                    table.len = Length::new_unchecked(table.len.into_u32() + 1);
                }
            }
        }
        unsafe {
            table
                .ctrl
                .copy_from_nonoverlapping(self.ctrl, self.mask() + Group::WIDTH);
        }
        table.len = self.len;
        table.growth_left = self.growth_left;
        Ok(guard.into_table())
    }

    /// Returns an iterator over all items. It is not bound to the table by a
    /// lifetime.
    ///
    /// The current item can be erased, but no items can be inserted, while
    /// iterating.
    #[inline]
    pub(super) fn iter(&self) -> RawIter<TItem> {
        RawIter {
            ctrl: self.ctrl,
            full: unsafe { self.group(0) }.match_full(),
            start: 0,
            remaining: self.len.into_u32(),
            marker: PhantomData,
        }
    }
}

/// Iterates over full slots of a [`RawTable`].
pub(super) struct RawIter<TItem> {
    ctrl: NonNull<u8>,
    /// Slots of the current group that are not visited yet. For tiny tables it
    /// contains clones as well, but these are never reached, since they follow
    /// all of the slots.
    full: BitMask,
    /// The first slot of the current group.
    start: usize,
    remaining: u32,
    marker: PhantomData<TItem>,
}

impl<TItem> RawIter<TItem> {
    /// Returns the next slot, instead of the item in it.
    #[inline(always)]
    pub(super) fn next_slot(&mut self) -> Option<usize> {
        if self.remaining == 0 {
            return None;
        }
        self.remaining -= 1;
        loop {
            if let Some(offset) = self.full.next() {
                return Some(self.start + offset);
            }
            // There are more full slots, and so there is another group.
            self.start += Group::WIDTH;
            self.full = unsafe { Group::load(self.ctrl.add(self.start).as_ptr()) }.match_full();
        }
    }

    /// Drops the remaining items. If one of them panics, then the other ones are
    /// still dropped, just like it is with slices.
    ///
    /// # Safety
    ///
    /// The remaining items must be initialized, and must not be used afterwards.
    #[inline]
    unsafe fn drop_items(self) {
        struct Guard<TItem>(RawIter<TItem>);

        impl<TItem> Drop for Guard<TItem> {
            fn drop(&mut self) {
                for item in &mut self.0 {
                    unsafe { item.drop_in_place() };
                }
            }
        }

        if mem::needs_drop::<TItem>() {
            let mut guard = Guard(self);
            for item in &mut guard.0 {
                unsafe { item.drop_in_place() };
            }
        }
    }
}

impl<TItem> Clone for RawIter<TItem> {
    #[inline]
    fn clone(&self) -> Self {
        Self {
            full: self.full.clone(),
            ..*self
        }
    }
}

impl<TItem> Iterator for RawIter<TItem> {
    type Item = NonNull<TItem>;

    #[inline(always)]
    fn next(&mut self) -> Option<NonNull<TItem>> {
        self.next_slot()
            .map(|slot| unsafe { self.ctrl.cast::<TItem>().sub(slot + 1) })
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.remaining as usize, Some(self.remaining as usize))
    }
}

/// Frees the memory of a table, without dropping items.
struct DeallocateOnDrop<'a, TItem, TAllocator: Allocator> {
    table: &'a RawTable<TItem>,
    allocator: &'a TAllocator,
}

impl<TItem, TAllocator: Allocator> Drop for DeallocateOnDrop<'_, TItem, TAllocator> {
    fn drop(&mut self) {
        unsafe { self.table.deallocate(self.allocator) };
    }
}

/// Owns a table that is being filled. Drops as many items as its length says,
/// and frees the memory.
struct DestroyOnDrop<'a, TItem, TAllocator: Allocator> {
    table: RawTable<TItem>,
    allocator: &'a TAllocator,
}

impl<TItem, TAllocator: Allocator> DestroyOnDrop<'_, TItem, TAllocator> {
    /// Takes the table out, so that it is not destroyed.
    fn into_table(self) -> RawTable<TItem> {
        let guard = mem::ManuallyDrop::new(self);
        unsafe { ptr::read(&raw const guard.table) }
    }
}

impl<TItem, TAllocator: Allocator> Drop for DestroyOnDrop<'_, TItem, TAllocator> {
    fn drop(&mut self) {
        unsafe { self.table.destroy(self.table.iter(), self.allocator) };
    }
}
