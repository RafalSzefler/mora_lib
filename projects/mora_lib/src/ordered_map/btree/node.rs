//! Nodes of the tree, and moving entries and children between them.
//!
//! Nodes are accessed only through raw pointers. A reference to a [`Node`] would
//! not be allowed to access children of the [`InternalNode`] around it, and would
//! conflict with references to entries that are given to the user.

use core::{
    alloc::{Allocator, Layout},
    borrow::Borrow,
    cmp::Ordering,
    mem::{MaybeUninit, offset_of},
    ptr::{self, NonNull},
};

use mora_lib_macros::stable_repr;

use crate::arrays::AllocationError;

/// Binary search stops when there are at most that many keys left, and these
/// are compared one by one.
const LINEAR_SEARCH_LEN: usize = 8;

/// A leaf, or the common part of an [`InternalNode`].
///
/// Only the first `len` keys and values are initialized.
#[stable_repr(root=crate)]
pub(super) struct Node<TKey, TValue, const TNodeSize: usize> {
    /// Null for the root. It is `*const` only to be covariant.
    parent: *const InternalNode<TKey, TValue, TNodeSize>,
    /// The index of this node among children of the parent.
    parent_index: u32,
    len: u32,
    keys: [MaybeUninit<TKey>; TNodeSize],
    values: [MaybeUninit<TValue>; TNodeSize],
}

/// A node with `len + 1` children. The i-th child holds keys that are less than
/// the i-th key, and greater than the previous one.
#[stable_repr(root=crate)]
pub(super) struct InternalNode<TKey, TValue, const TNodeSize: usize> {
    // Has to be the first field, so that pointers can be cast.
    node: Node<TKey, TValue, TNodeSize>,
    // Together these are an array of length `TNodeSize + 1`, which can't be
    // expressed directly.
    first_child: MaybeUninit<NonNull<Node<TKey, TValue, TNodeSize>>>,
    other_children: [MaybeUninit<NonNull<Node<TKey, TValue, TNodeSize>>>; TNodeSize],
}

impl<TKey, TValue, const TNodeSize: usize> InternalNode<TKey, TValue, TNodeSize> {
    /// The offset of the array of children, in bytes. Verifies the layout that
    /// [`NodePtr`] relies on.
    const CHILDREN_OFFSET: usize = {
        assert!(offset_of!(Self, node) == 0);
        let first = offset_of!(Self, first_child);
        assert!(offset_of!(Self, other_children) == first + size_of::<NonNull<u8>>());
        first
    };
}

/// A pointer to a node, either a leaf or an internal one.
///
/// # Safety
///
/// All unsafe methods require the node to be allocated, and indices to be in
/// bounds. Those that access children require the node to be an internal one.
/// Methods that move entries or children do not update lengths, unless stated
/// otherwise, and leave the source uninitialized.
pub(super) struct NodePtr<TKey, TValue, const TNodeSize: usize>(NonNull<Node<TKey, TValue, TNodeSize>>);

impl<TKey, TValue, const TNodeSize: usize> Clone for NodePtr<TKey, TValue, TNodeSize> {
    #[inline(always)]
    fn clone(&self) -> Self {
        *self
    }
}

impl<TKey, TValue, const TNodeSize: usize> Copy for NodePtr<TKey, TValue, TNodeSize> {}

impl<TKey, TValue, const TNodeSize: usize> PartialEq for NodePtr<TKey, TValue, TNodeSize> {
    #[inline(always)]
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl<TKey, TValue, const TNodeSize: usize> NodePtr<TKey, TValue, TNodeSize> {
    /// Returns a pointer that must not be used.
    #[inline(always)]
    pub(super) const fn dangling() -> Self {
        Self(NonNull::dangling())
    }

    /// Returns `None` if the pointer is null.
    #[inline(always)]
    pub(super) fn from_ptr(node: *const Node<TKey, TValue, TNodeSize>) -> Option<Self> {
        NonNull::new(node.cast_mut()).map(Self)
    }

    /// Returns the underlying pointer.
    #[inline(always)]
    pub(super) const fn as_ptr(self) -> *const Node<TKey, TValue, TNodeSize> {
        self.0.as_ptr()
    }

    /// Leaves have height zero.
    #[inline]
    const fn layout(height: u32) -> Layout {
        if height == 0 {
            Layout::new::<Node<TKey, TValue, TNodeSize>>()
        } else {
            Layout::new::<InternalNode<TKey, TValue, TNodeSize>>()
        }
    }

    /// Allocates a node without entries, children and a parent.
    pub(super) fn allocate<TAllocator: Allocator>(height: u32, allocator: &TAllocator) -> Result<Self, AllocationError> {
        let node = allocator
            .allocate(Self::layout(height))
            .map_err(|_| AllocationError::OutOfMemory)?
            .cast::<Node<TKey, TValue, TNodeSize>>();
        // Nodes may be big, and so these are never created on the stack.
        unsafe {
            (&raw mut (*node.as_ptr()).parent).write(ptr::null());
            (&raw mut (*node.as_ptr()).parent_index).write(0);
            (&raw mut (*node.as_ptr()).len).write(0);
        }
        Ok(Self(node))
    }

    /// Frees the memory of this node only, without dropping entries.
    #[inline]
    pub(super) unsafe fn deallocate<TAllocator: Allocator>(self, height: u32, allocator: &TAllocator) {
        unsafe { allocator.deallocate(self.0.cast(), Self::layout(height)) };
    }

    /// Returns the number of entries.
    #[inline(always)]
    pub(super) unsafe fn len(self) -> usize {
        unsafe { (*self.0.as_ptr()).len as usize }
    }

    /// Sets the number of entries, without touching these.
    #[inline(always)]
    #[allow(clippy::cast_possible_truncation)]
    pub(super) unsafe fn set_len(self, len: usize) {
        debug_assert!(len <= TNodeSize);
        unsafe { (*self.0.as_ptr()).len = len as u32 };
    }

    /// Returns the parent, and the index of this node among its children.
    #[inline(always)]
    pub(super) unsafe fn parent(self) -> Option<(Self, usize)> {
        unsafe {
            let parent = Self::from_ptr((*self.0.as_ptr()).parent.cast())?;
            Some((parent, (*self.0.as_ptr()).parent_index as usize))
        }
    }

    /// `None` makes it a root.
    #[inline(always)]
    #[allow(clippy::cast_possible_truncation)]
    pub(super) unsafe fn set_parent(self, parent: Option<Self>, index: usize) {
        unsafe {
            (*self.0.as_ptr()).parent = parent.map_or(ptr::null(), |parent| parent.as_ptr().cast());
            (*self.0.as_ptr()).parent_index = index as u32;
        }
    }

    /// Returns a pointer to the key, which may be uninitialized.
    #[inline(always)]
    pub(super) unsafe fn key(self, index: usize) -> NonNull<TKey> {
        unsafe { NonNull::new_unchecked((&raw mut (*self.0.as_ptr()).keys).cast::<TKey>().add(index)) }
    }

    /// Returns a pointer to the value, which may be uninitialized.
    #[inline(always)]
    pub(super) unsafe fn value(self, index: usize) -> NonNull<TValue> {
        unsafe { NonNull::new_unchecked((&raw mut (*self.0.as_ptr()).values).cast::<TValue>().add(index)) }
    }

    /// Returns a pointer to the place where the child is stored.
    #[inline(always)]
    unsafe fn child_slot(self, index: usize) -> NonNull<Self> {
        let offset = InternalNode::<TKey, TValue, TNodeSize>::CHILDREN_OFFSET;
        // `Self` is just a wrapper for `NonNull`.
        const { assert!(size_of::<Self>() == size_of::<NonNull<u8>>()) };
        unsafe { self.0.byte_add(offset).cast::<Self>().add(index) }
    }

    /// Returns the child with the given index.
    #[inline(always)]
    pub(super) unsafe fn child(self, index: usize) -> Self {
        unsafe { self.child_slot(index).read() }
    }

    /// Sets the child, and makes this node its parent.
    #[inline]
    pub(super) unsafe fn set_child(self, index: usize, child: Self) {
        unsafe {
            self.child_slot(index).write(child);
            child.set_parent(Some(self), index);
        }
    }

    /// Moves the entry out.
    #[inline(always)]
    pub(super) unsafe fn read_entry(self, index: usize) -> (TKey, TValue) {
        unsafe { (self.key(index).read(), self.value(index).read()) }
    }

    /// Overwrites the entry, without dropping the previous one.
    #[inline(always)]
    pub(super) unsafe fn write_entry(self, index: usize, (key, value): (TKey, TValue)) {
        unsafe {
            self.key(index).write(key);
            self.value(index).write(value);
        }
    }

    /// Moves `count` entries starting from `index` to `target`, which may be the
    /// same node.
    #[inline]
    pub(super) unsafe fn move_entries(self, index: usize, target: Self, target_index: usize, count: usize) {
        debug_assert!(index + count <= TNodeSize && target_index + count <= TNodeSize);
        unsafe {
            self.key(index).copy_to(target.key(target_index), count);
            self.value(index).copy_to(target.value(target_index), count);
        }
    }

    /// Moves `count` children starting from `index` to `target`, which may be
    /// the same node, and makes it their parent.
    #[inline]
    pub(super) unsafe fn move_children(self, index: usize, target: Self, target_index: usize, count: usize) {
        debug_assert!(index + count <= TNodeSize + 1 && target_index + count <= TNodeSize + 1);
        unsafe {
            self.child_slot(index).copy_to(target.child_slot(target_index), count);
            for index in target_index..target_index + count {
                target.child(index).set_parent(Some(target), index);
            }
        }
    }

    /// Inserts an entry, together with the child after it if the node is an
    /// internal one, and updates the length. The node must not be full.
    #[inline]
    pub(super) unsafe fn insert(self, index: usize, entry: (TKey, TValue), child: Option<Self>) {
        unsafe {
            let len = self.len();
            self.move_entries(index, self, index + 1, len - index);
            self.write_entry(index, entry);
            if let Some(child) = child {
                self.move_children(index + 1, self, index + 2, len - index);
                self.set_child(index + 1, child);
            }
            self.set_len(len + 1);
        }
    }

    /// Returns the index of `key`, or of the first greater one if it's not
    /// there. That is also the index of the child that may contain `key`.
    ///
    /// The result is in bounds even if [`Ord`] is implemented incorrectly.
    #[inline]
    pub(super) unsafe fn search<Q>(self, key: &Q) -> Result<usize, usize>
    where
        TKey: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        let mut start = 0;
        let mut end = unsafe { self.len() };
        while end - start > LINEAR_SEARCH_LEN {
            let middle = usize::midpoint(start, end);
            match key.cmp(unsafe { self.key(middle).as_ref() }.borrow()) {
                Ordering::Less => end = middle,
                Ordering::Equal => return Ok(middle),
                Ordering::Greater => start = middle + 1,
            }
        }
        while start < end {
            match key.cmp(unsafe { self.key(start).as_ref() }.borrow()) {
                Ordering::Less => break,
                Ordering::Equal => return Ok(start),
                Ordering::Greater => start += 1,
            }
        }
        Err(start)
    }
}
