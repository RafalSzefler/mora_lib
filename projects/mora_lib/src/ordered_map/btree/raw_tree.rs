//! The B-tree itself.
//!
//! Every node has at most `TNodeSize` entries, and every one except for the root
//! has at least half of that. All leaves are at the same depth. Entries are
//! stored in internal nodes too, not only in leaves.
//!
//! Between any two consecutive entries there is exactly one [`Edge`], i.e. a
//! position in a leaf. That's because neighbours of an entry from an internal
//! node are always in leaves.

use core::{
    alloc::Allocator,
    borrow::Borrow,
    cmp::Ordering,
    mem::{self, needs_drop},
    ops::Bound,
    ptr::{self, NonNull},
};

use mora_lib_macros::stable_repr;

use crate::{arrays::AllocationError, primitives::Length};

use super::node::{Node, NodePtr};

/// A position in a leaf: before the entry with the given index, or after all of
/// them. Dangling if the tree has no nodes.
pub(super) struct Edge<TKey, TValue, const TNodeSize: usize> {
    node: NodePtr<TKey, TValue, TNodeSize>,
    index: usize,
}

/// A position of an existing entry.
pub(super) struct Entry<TKey, TValue, const TNodeSize: usize> {
    node: NodePtr<TKey, TValue, TNodeSize>,
    index: usize,
    /// The height of the node.
    height: u32,
}

impl<TKey, TValue, const TNodeSize: usize> Clone for Edge<TKey, TValue, TNodeSize> {
    #[inline(always)]
    fn clone(&self) -> Self {
        *self
    }
}

impl<TKey, TValue, const TNodeSize: usize> Copy for Edge<TKey, TValue, TNodeSize> {}

impl<TKey, TValue, const TNodeSize: usize> PartialEq for Edge<TKey, TValue, TNodeSize> {
    #[inline(always)]
    fn eq(&self, other: &Self) -> bool {
        self.node == other.node && self.index == other.index
    }
}

impl<TKey, TValue, const TNodeSize: usize> Clone for Entry<TKey, TValue, TNodeSize> {
    #[inline(always)]
    fn clone(&self) -> Self {
        *self
    }
}

impl<TKey, TValue, const TNodeSize: usize> Copy for Entry<TKey, TValue, TNodeSize> {}

impl<TKey, TValue, const TNodeSize: usize> Edge<TKey, TValue, TNodeSize> {
    /// The only edge of a tree without nodes.
    const DANGLING: Self = Self {
        node: NodePtr::dangling(),
        index: 0,
    };

    /// Returns the first edge of the subtree.
    #[inline]
    unsafe fn first(mut node: NodePtr<TKey, TValue, TNodeSize>, height: u32) -> Self {
        for _ in 0..height {
            node = unsafe { node.child(0) };
        }
        Self { node, index: 0 }
    }

    /// Returns the last edge of the subtree.
    #[inline]
    unsafe fn last(mut node: NodePtr<TKey, TValue, TNodeSize>, height: u32) -> Self {
        unsafe {
            for _ in 0..height {
                node = node.child(node.len());
            }
            Self {
                node,
                index: node.len(),
            }
        }
    }

    /// Returns the entry after this edge. The edge must not be dangling.
    #[inline]
    unsafe fn next_entry(self) -> Option<Entry<TKey, TValue, TNodeSize>> {
        let Self { mut node, mut index } = self;
        let mut height = 0;
        unsafe {
            while index == node.len() {
                (node, index) = node.parent()?;
                height += 1;
            }
        }
        Some(Entry { node, index, height })
    }

    /// Returns the entry before this edge. The edge must not be dangling.
    #[inline]
    unsafe fn previous_entry(self) -> Option<Entry<TKey, TValue, TNodeSize>> {
        let Self { mut node, mut index } = self;
        let mut height = 0;
        while index == 0 {
            (node, index) = unsafe { node.parent()? };
            height += 1;
        }
        Some(Entry {
            node,
            index: index - 1,
            height,
        })
    }
}

impl<TKey, TValue, const TNodeSize: usize> Entry<TKey, TValue, TNodeSize> {
    /// # Safety
    ///
    /// The entry must be still there.
    #[inline(always)]
    pub(super) unsafe fn key(self) -> NonNull<TKey> {
        unsafe { self.node.key(self.index) }
    }

    /// # Safety
    ///
    /// The entry must be still there.
    #[inline(always)]
    pub(super) unsafe fn value(self) -> NonNull<TValue> {
        unsafe { self.node.value(self.index) }
    }

    /// Returns the edge before this entry.
    #[inline]
    unsafe fn edge_before(self) -> Edge<TKey, TValue, TNodeSize> {
        match self.height.checked_sub(1) {
            None => Edge {
                node: self.node,
                index: self.index,
            },
            Some(height) => unsafe { Edge::last(self.node.child(self.index), height) },
        }
    }

    /// Returns the edge after this entry.
    #[inline]
    unsafe fn edge_after(self) -> Edge<TKey, TValue, TNodeSize> {
        match self.height.checked_sub(1) {
            None => Edge {
                node: self.node,
                index: self.index + 1,
            },
            Some(height) => unsafe { Edge::first(self.node.child(self.index + 1), height) },
        }
    }
}

/// Entries between two edges. Neither borrows nor owns them.
pub(super) struct RawRange<TKey, TValue, const TNodeSize: usize> {
    /// Never after `back`.
    front: Edge<TKey, TValue, TNodeSize>,
    back: Edge<TKey, TValue, TNodeSize>,
}

impl<TKey, TValue, const TNodeSize: usize> Clone for RawRange<TKey, TValue, TNodeSize> {
    #[inline]
    fn clone(&self) -> Self {
        Self { ..*self }
    }
}

impl<TKey, TValue, const TNodeSize: usize> RawRange<TKey, TValue, TNodeSize> {
    /// A range without entries, that doesn't need any tree.
    const EMPTY: Self = Self {
        front: Edge::DANGLING,
        back: Edge::DANGLING,
    };

    /// All entries of the subtree.
    #[inline]
    unsafe fn all(node: NodePtr<TKey, TValue, TNodeSize>, height: u32) -> Self {
        unsafe {
            Self {
                front: Edge::first(node, height),
                back: Edge::last(node, height),
            }
        }
    }

    /// Removes the first entry from the range, and returns it.
    ///
    /// # Safety
    ///
    /// The tree must not have been modified since the range was created.
    #[inline]
    pub(super) unsafe fn next(&mut self) -> Option<Entry<TKey, TValue, TNodeSize>> {
        if self.front == self.back {
            return None;
        }
        unsafe {
            let entry = self.front.next_entry()?;
            self.front = entry.edge_after();
            Some(entry)
        }
    }

    /// Removes the last entry from the range, and returns it.
    ///
    /// # Safety
    ///
    /// The tree must not have been modified since the range was created.
    #[inline]
    pub(super) unsafe fn next_back(&mut self) -> Option<Entry<TKey, TValue, TNodeSize>> {
        if self.front == self.back {
            return None;
        }
        unsafe {
            let entry = self.back.previous_entry()?;
            self.back = entry.edge_before();
            Some(entry)
        }
    }
}

/// Nodes allocated in advance, so that inserting can't fail halfway. Those that
/// are not used are freed on drop.
///
/// It is a list, linked through parents, with nodes of consecutive heights.
pub(super) struct SpareNodes<'a, TKey, TValue, const TNodeSize: usize, TAllocator: Allocator> {
    /// The first and the last node.
    ends: Option<(NodePtr<TKey, TValue, TNodeSize>, NodePtr<TKey, TValue, TNodeSize>)>,
    /// The height of the first node.
    height: u32,
    allocator: &'a TAllocator,
}

impl<TKey, TValue, const TNodeSize: usize, TAllocator: Allocator> SpareNodes<'_, TKey, TValue, TNodeSize, TAllocator> {
    /// Allocates a node with the given height, one greater than the last one.
    #[cold]
    fn allocate(&mut self, height: u32) -> Result<(), AllocationError> {
        let node = NodePtr::allocate(height, self.allocator)?;
        self.ends = match self.ends {
            None => Some((node, node)),
            Some((first, last)) => {
                unsafe { last.set_parent(Some(node), 0) };
                Some((first, node))
            }
        };
        Ok(())
    }

    /// Removes the first node, if any.
    #[inline]
    fn pop(&mut self) -> Option<NodePtr<TKey, TValue, TNodeSize>> {
        let (first, last) = self.ends?;
        unsafe {
            self.ends = first.parent().map(|(next, _)| (next, last));
            first.set_parent(None, 0);
        }
        self.height += 1;
        Some(first)
    }

    /// Removes the first node, without checking if there is one.
    ///
    /// # Safety
    ///
    /// There must be a node left.
    #[inline]
    unsafe fn take(&mut self) -> NodePtr<TKey, TValue, TNodeSize> {
        let node = self.pop();
        debug_assert!(node.is_some(), "not enough nodes were allocated");
        unsafe { node.unwrap_unchecked() }
    }
}

impl<TKey, TValue, const TNodeSize: usize, TAllocator: Allocator> Drop
    for SpareNodes<'_, TKey, TValue, TNodeSize, TAllocator>
{
    #[inline]
    fn drop(&mut self) {
        while let Some(node) = self.pop() {
            unsafe { node.deallocate(self.height - 1, self.allocator) };
        }
    }
}

/// Neither frees the memory, nor drops entries by itself. Every method that
/// takes an allocator has to be given the same one each time.
#[stable_repr(root=crate)]
pub(super) struct RawTree<TKey, TValue, const TNodeSize: usize> {
    /// Null until the first entry is inserted. It is `*const` only to be
    /// covariant.
    root: *const Node<TKey, TValue, TNodeSize>,
    /// The height of the root. Leaves have height zero.
    height: u32,
    len: Length,
}

impl<TKey, TValue, const TNodeSize: usize> RawTree<TKey, TValue, TNodeSize> {
    /// The least number of entries in nodes other than the root. Fails to
    /// compile if `TNodeSize` is out of range.
    const MIN_LEN: usize = {
        assert!(TNodeSize >= 2, "`TNodeSize` is less than 2");
        assert!(TNodeSize <= 1 << 16, "`TNodeSize` is greater than 2^16");
        TNodeSize / 2
    };

    /// Creates an empty tree, without allocating.
    #[inline]
    pub(super) const fn new() -> Self {
        // Not only to insert, but even to create a map, the size has to be valid.
        let _ = Self::MIN_LEN;
        Self {
            root: ptr::null(),
            height: 0,
            len: Length::ZERO,
        }
    }

    /// Returns the number of entries.
    #[inline(always)]
    pub(super) const fn len(&self) -> Length {
        self.len
    }

    /// Returns the root, if there is one.
    #[inline(always)]
    fn root(&self) -> Option<NodePtr<TKey, TValue, TNodeSize>> {
        NodePtr::from_ptr(self.root)
    }

    /// Returns the entry with the given key, or the edge to insert it at.
    #[inline]
    pub(super) fn find<Q>(&self, key: &Q) -> Result<Entry<TKey, TValue, TNodeSize>, Edge<TKey, TValue, TNodeSize>>
    where
        TKey: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        let Some(mut node) = self.root() else {
            return Err(Edge::DANGLING);
        };
        let mut height = self.height;
        loop {
            match unsafe { node.search(key) } {
                Ok(index) => return Ok(Entry { node, index, height }),
                Err(index) if height == 0 => return Err(Edge { node, index }),
                Err(index) => node = unsafe { node.child(index) },
            }
            height -= 1;
        }
    }

    /// Returns the entry with the least key.
    #[inline]
    pub(super) fn first(&self) -> Option<Entry<TKey, TValue, TNodeSize>> {
        unsafe { Edge::first(self.root()?, self.height).next_entry() }
    }

    /// Returns the entry with the greatest key.
    #[inline]
    pub(super) fn last(&self) -> Option<Entry<TKey, TValue, TNodeSize>> {
        unsafe { Edge::last(self.root()?, self.height).previous_entry() }
    }

    /// Returns all entries.
    #[inline]
    pub(super) fn all(&self) -> RawRange<TKey, TValue, TNodeSize> {
        self.root()
            .map_or(RawRange::EMPTY, |root| unsafe { RawRange::all(root, self.height) })
    }

    /// Returns entries with keys inside of the range.
    ///
    /// # Panics
    ///
    /// Panics if `start` is greater than `end`, or if they are equal and both
    /// excluded.
    pub(super) fn range<Q>(&self, start: Bound<&Q>, end: Bound<&Q>) -> RawRange<TKey, TValue, TNodeSize>
    where
        TKey: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        if let (Bound::Included(first) | Bound::Excluded(first), Bound::Included(last) | Bound::Excluded(last)) =
            (start, end)
        {
            match first.cmp(last) {
                Ordering::Less => {}
                Ordering::Equal => assert!(
                    matches!(start, Bound::Included(_)) || matches!(end, Bound::Included(_)),
                    "range start and end are equal and excluded"
                ),
                Ordering::Greater => panic!("range start is greater than range end"),
            }
        }
        let Some(root) = self.root() else {
            return RawRange::EMPTY;
        };

        let mut front = Edge { node: root, index: 0 };
        let mut back = front;
        for height in (0..=self.height).rev() {
            unsafe {
                front.index = match start {
                    Bound::Unbounded => 0,
                    Bound::Included(key) => front.node.search(key).unwrap_or_else(|index| index),
                    Bound::Excluded(key) => front.node.search(key).map_or_else(|index| index, |index| index + 1),
                };
                back.index = match end {
                    Bound::Unbounded => back.node.len(),
                    Bound::Included(key) => back.node.search(key).map_or_else(|index| index, |index| index + 1),
                    Bound::Excluded(key) => back.node.search(key).unwrap_or_else(|index| index),
                };
                // Otherwise the same entry could be returned from both ends. Once
                // the nodes are different, their order can't change anymore.
                assert!(
                    front.node != back.node || front.index <= back.index,
                    "`Ord` is implemented incorrectly for the key"
                );
                if height > 0 {
                    front.node = front.node.child(front.index);
                    back.node = back.node.child(back.index);
                }
            }
        }
        RawRange { front, back }
    }

    /// Allocates all nodes that are needed to insert an entry at `edge`.
    ///
    /// # Safety
    ///
    /// `edge` has to be returned by [`RawTree::find`], and the tree can't be
    /// modified since then.
    #[inline]
    pub(super) unsafe fn prepare_insert<'a, TAllocator: Allocator>(
        &self,
        edge: Edge<TKey, TValue, TNodeSize>,
        allocator: &'a TAllocator,
    ) -> Result<SpareNodes<'a, TKey, TValue, TNodeSize, TAllocator>, AllocationError> {
        if self.len == Length::MAX {
            return Err(AllocationError::CapacityOverflow);
        }
        let mut spare = SpareNodes {
            ends: None,
            height: 0,
            allocator,
        };
        if self.root.is_null() {
            spare.allocate(0)?;
            return Ok(spare);
        }
        let mut node = edge.node;
        let mut height = 0;
        while unsafe { node.len() } == TNodeSize {
            spare.allocate(height)?;
            height += 1;
            let Some((parent, _)) = (unsafe { node.parent() }) else {
                // The root is split, and so there has to be a new one.
                spare.allocate(height)?;
                break;
            };
            node = parent;
        }
        Ok(spare)
    }

    /// Inserts an entry, and returns a pointer to its value.
    ///
    /// # Safety
    ///
    /// `spare` has to be returned by [`RawTree::prepare_insert`] for the same
    /// edge, and the tree can't be modified since then.
    #[inline]
    pub(super) unsafe fn insert<TAllocator: Allocator>(
        &mut self,
        edge: Edge<TKey, TValue, TNodeSize>,
        key: TKey,
        value: TValue,
        mut spare: SpareNodes<'_, TKey, TValue, TNodeSize, TAllocator>,
    ) -> NonNull<TValue> {
        unsafe {
            // Less than `Length::MAX`, or else preparing would have failed.
            self.len = Length::new_unchecked(self.len.into_u32() + 1);
            let Edge { mut node, index } = edge;
            if self.root.is_null() {
                node = spare.take();
                self.root = node.as_ptr();
            }
            if node.len() < TNodeSize {
                node.insert(index, (key, value), None);
                return node.value(index);
            }
            self.insert_splitting(Edge { node, index }, (key, value), spare)
        }
    }

    /// Inserts an entry into a full leaf.
    unsafe fn insert_splitting<TAllocator: Allocator>(
        &mut self,
        edge: Edge<TKey, TValue, TNodeSize>,
        mut entry: (TKey, TValue),
        mut spare: SpareNodes<'_, TKey, TValue, TNodeSize, TAllocator>,
    ) -> NonNull<TValue> {
        let middle = Self::MIN_LEN;
        let Edge { mut node, mut index } = edge;
        // The node to insert right after `entry`, unless `node` is a leaf.
        let mut child = None;
        // Where the value of the original entry is, once it is known.
        let mut inserted = None;
        unsafe {
            while node.len() == TNodeSize {
                let right = spare.take();
                // Together with the new entry there are `TNodeSize + 1` of them.
                // The one at `middle` goes to the parent.
                match index.cmp(&middle) {
                    Ordering::Less => {
                        node.move_entries(middle, right, 0, TNodeSize - middle);
                        if child.is_some() {
                            node.move_children(middle, right, 0, TNodeSize - middle + 1);
                        }
                        right.set_len(TNodeSize - middle);
                        let separator = node.read_entry(middle - 1);
                        node.set_len(middle - 1);
                        node.insert(index, mem::replace(&mut entry, separator), child);
                        inserted.get_or_insert(node.value(index));
                    }
                    Ordering::Equal => {
                        node.move_entries(middle, right, 0, TNodeSize - middle);
                        if let Some(child) = child {
                            right.set_child(0, child);
                            node.move_children(middle + 1, right, 1, TNodeSize - middle);
                        }
                        right.set_len(TNodeSize - middle);
                        node.set_len(middle);
                    }
                    Ordering::Greater => {
                        node.move_entries(middle + 1, right, 0, TNodeSize - middle - 1);
                        if child.is_some() {
                            node.move_children(middle + 1, right, 0, TNodeSize - middle);
                        }
                        right.set_len(TNodeSize - middle - 1);
                        let separator = node.read_entry(middle);
                        node.set_len(middle);
                        let index = index - middle - 1;
                        right.insert(index, mem::replace(&mut entry, separator), child);
                        inserted.get_or_insert(right.value(index));
                    }
                }
                child = Some(right);
                (node, index) = if let Some(parent) = node.parent() {
                    parent
                } else {
                    let root = spare.take();
                    root.set_child(0, node);
                    self.root = root.as_ptr();
                    self.height += 1;
                    (root, 0)
                };
            }
            node.insert(index, entry, child);
            inserted.unwrap_or_else(|| node.value(index))
        }
    }

    /// Removes an entry. Returns it together with the edge it was at.
    ///
    /// # Safety
    ///
    /// The entry must be still there.
    pub(super) unsafe fn remove<TAllocator: Allocator>(
        &mut self,
        entry: Entry<TKey, TValue, TNodeSize>,
        allocator: &TAllocator,
    ) -> ((TKey, TValue), Edge<TKey, TValue, TNodeSize>) {
        let Entry { node, index, height } = entry;
        unsafe {
            self.len = Length::new_unchecked(self.len.into_u32() - 1);
            let removed = node.read_entry(index);
            if height == 0 {
                let len = node.len() - 1;
                node.move_entries(index + 1, node, index, len - index);
                node.set_len(len);
                return (removed, self.rebalance(Edge { node, index }, allocator));
            }
            // Replace it with the previous entry, which is the last one in a leaf.
            let Edge { node: leaf, index: len } = entry.edge_before();
            node.write_entry(index, leaf.read_entry(len - 1));
            leaf.set_len(len - 1);
            let edge = Edge {
                node: leaf,
                index: len - 1,
            };
            // This edge is now before the replacement, wherever that ended up.
            let edge = self.rebalance(edge, allocator);
            let replacement = edge.next_entry().unwrap_unchecked();
            (removed, replacement.edge_after())
        }
    }

    /// Restores the minimal length of nodes, after an entry was removed from the
    /// leaf of `edge`. Returns the same edge, which may be in another leaf now.
    #[inline]
    unsafe fn rebalance<TAllocator: Allocator>(
        &mut self,
        mut edge: Edge<TKey, TValue, TNodeSize>,
        allocator: &TAllocator,
    ) -> Edge<TKey, TValue, TNodeSize> {
        let mut node = edge.node;
        let mut height = 0;
        unsafe {
            while node.len() < Self::MIN_LEN {
                let Some((parent, index)) = node.parent() else {
                    if node.len() == 0 && height > 0 {
                        let root = node.child(0);
                        root.set_parent(None, 0);
                        self.root = root.as_ptr();
                        self.height -= 1;
                        node.deallocate(height, allocator);
                    }
                    break;
                };
                if index > 0 {
                    let left = parent.child(index - 1);
                    let left_len = left.len();
                    if left_len > Self::MIN_LEN {
                        let count = Self::take_from_left(parent, index - 1, height);
                        if height == 0 {
                            edge.index += count;
                        }
                        break;
                    }
                    if height == 0 {
                        edge.node = left;
                        edge.index += left_len + 1;
                    }
                    Self::merge(parent, index - 1, height, allocator);
                } else {
                    if parent.child(1).len() > Self::MIN_LEN {
                        Self::take_from_right(parent, 0, height);
                        break;
                    }
                    Self::merge(parent, 0, height, allocator);
                }
                node = parent;
                height += 1;
            }
        }
        edge
    }

    /// Evens out children around the entry of `parent` with the given index, by
    /// moving entries from the left one to the right one. Returns the number of
    /// these. `height` is the one of children.
    unsafe fn take_from_left(parent: NodePtr<TKey, TValue, TNodeSize>, index: usize, height: u32) -> usize {
        unsafe {
            let (left, right) = (parent.child(index), parent.child(index + 1));
            let (left_len, right_len) = (left.len(), right.len());
            // More than one, so that it doesn't happen on every removal.
            let count = (left_len - right_len) / 2;
            let rest = left_len - count;

            right.move_entries(0, right, count, right_len);
            right.write_entry(count - 1, parent.read_entry(index));
            left.move_entries(rest + 1, right, 0, count - 1);
            parent.write_entry(index, left.read_entry(rest));
            if height > 0 {
                right.move_children(0, right, count, right_len + 1);
                left.move_children(rest + 1, right, 0, count);
            }
            left.set_len(rest);
            right.set_len(right_len + count);
            count
        }
    }

    /// The same as [`RawTree::take_from_left`], but in the other direction.
    unsafe fn take_from_right(parent: NodePtr<TKey, TValue, TNodeSize>, index: usize, height: u32) {
        unsafe {
            let (left, right) = (parent.child(index), parent.child(index + 1));
            let (left_len, right_len) = (left.len(), right.len());
            let count = (right_len - left_len) / 2;
            let rest = right_len - count;

            left.write_entry(left_len, parent.read_entry(index));
            right.move_entries(0, left, left_len + 1, count - 1);
            parent.write_entry(index, right.read_entry(count - 1));
            right.move_entries(count, right, 0, rest);
            if height > 0 {
                right.move_children(0, left, left_len + 1, count);
                right.move_children(count, right, 0, rest + 1);
            }
            left.set_len(left_len + count);
            right.set_len(rest);
        }
    }

    /// Moves the entry of `parent` with the given index, and everything from the
    /// child after it, to the child before it. `height` is the one of children.
    unsafe fn merge<TAllocator: Allocator>(
        parent: NodePtr<TKey, TValue, TNodeSize>,
        index: usize,
        height: u32,
        allocator: &TAllocator,
    ) {
        unsafe {
            let (left, right) = (parent.child(index), parent.child(index + 1));
            let (left_len, right_len) = (left.len(), right.len());
            left.write_entry(left_len, parent.read_entry(index));
            right.move_entries(0, left, left_len + 1, right_len);
            if height > 0 {
                right.move_children(0, left, left_len + 1, right_len + 1);
            }
            left.set_len(left_len + 1 + right_len);
            right.deallocate(height, allocator);

            let parent_len = parent.len() - 1;
            parent.move_entries(index + 1, parent, index, parent_len - index);
            parent.move_children(index + 2, parent, index + 1, parent_len - index);
            parent.set_len(parent_len);
        }
    }

    /// Drops all entries for which `keep` returns `false`. The tree is valid
    /// even if `keep` or dropping an entry panics.
    #[inline]
    pub(super) fn retain<TAllocator: Allocator>(
        &mut self,
        mut keep: impl FnMut(&TKey, &mut TValue) -> bool,
        allocator: &TAllocator,
    ) {
        let Some(root) = self.root() else {
            return;
        };
        unsafe {
            let mut edge = Edge::first(root, self.height);
            while let Some(entry) = edge.next_entry() {
                edge = if keep(entry.key().as_ref(), entry.value().as_mut()) {
                    entry.edge_after()
                } else {
                    self.remove(entry, allocator).1
                };
            }
        }
    }

    /// Drops entries and frees the memory, even if dropping panics.
    ///
    /// # Safety
    ///
    /// The tree can't be used afterwards. `remaining` has to be a range of
    /// initialized entries of this tree, that are not going to be used either.
    #[inline]
    pub(super) unsafe fn destroy<TAllocator: Allocator>(
        &self,
        remaining: RawRange<TKey, TValue, TNodeSize>,
        allocator: &TAllocator,
    ) {
        if let Some(root) = self.root() {
            unsafe { destroy(root, self.height, remaining, allocator) };
        }
    }

    /// Clones the tree together with its structure. If that fails or panics,
    /// then everything that was already cloned is dropped.
    pub(super) fn try_clone<TAllocator: Allocator>(&self, allocator: &TAllocator) -> Result<Self, AllocationError>
    where
        TKey: Clone,
        TValue: Clone,
    {
        let root = match self.root() {
            // Trees that used to have entries don't need a node either.
            Some(root) if self.len != Length::ZERO => unsafe { clone_subtree(root, self.height, allocator)?.as_ptr() },
            _ => return Ok(Self::new()),
        };
        Ok(Self { root, ..*self })
    }
}

/// Frees all nodes of the subtree, without dropping entries.
unsafe fn deallocate<TKey, TValue, const TNodeSize: usize, TAllocator: Allocator>(
    node: NodePtr<TKey, TValue, TNodeSize>,
    height: u32,
    allocator: &TAllocator,
) {
    unsafe {
        if height > 0 {
            for index in 0..=node.len() {
                deallocate(node.child(index), height - 1, allocator);
            }
        }
        node.deallocate(height, allocator);
    }
}

/// Drops `remaining` and frees all nodes of the subtree. If dropping an entry
/// panics, then the other ones are still dropped, just like it is with slices.
unsafe fn destroy<TKey, TValue, const TNodeSize: usize, TAllocator: Allocator>(
    node: NodePtr<TKey, TValue, TNodeSize>,
    height: u32,
    remaining: RawRange<TKey, TValue, TNodeSize>,
    allocator: &TAllocator,
) {
    struct Guard<'a, TKey, TValue, const TNodeSize: usize, TAllocator: Allocator> {
        node: NodePtr<TKey, TValue, TNodeSize>,
        height: u32,
        remaining: RawRange<TKey, TValue, TNodeSize>,
        allocator: &'a TAllocator,
    }

    impl<TKey, TValue, const TNodeSize: usize, TAllocator: Allocator> Guard<'_, TKey, TValue, TNodeSize, TAllocator> {
        #[inline]
        unsafe fn drop_entries(&mut self) {
            if needs_drop::<TKey>() || needs_drop::<TValue>() {
                unsafe {
                    while let Some(entry) = self.remaining.next() {
                        drop(entry.node.read_entry(entry.index));
                    }
                }
            }
        }
    }

    impl<TKey, TValue, const TNodeSize: usize, TAllocator: Allocator> Drop
        for Guard<'_, TKey, TValue, TNodeSize, TAllocator>
    {
        #[inline]
        fn drop(&mut self) {
            unsafe {
                // There are none left, unless dropping one of them panicked.
                self.drop_entries();
                deallocate(self.node, self.height, self.allocator);
            }
        }
    }

    let mut guard = Guard {
        node,
        height,
        remaining,
        allocator,
    };
    unsafe { guard.drop_entries() };
}

/// Clones the subtree. The result has no parent.
unsafe fn clone_subtree<TKey: Clone, TValue: Clone, const TNodeSize: usize, TAllocator: Allocator>(
    source: NodePtr<TKey, TValue, TNodeSize>,
    height: u32,
    allocator: &TAllocator,
) -> Result<NodePtr<TKey, TValue, TNodeSize>, AllocationError> {
    /// A subtree, that is valid except that nodes may have too few entries.
    struct Guard<'a, TKey, TValue, const TNodeSize: usize, TAllocator: Allocator> {
        node: NodePtr<TKey, TValue, TNodeSize>,
        height: u32,
        allocator: &'a TAllocator,
    }

    impl<TKey, TValue, const TNodeSize: usize, TAllocator: Allocator> Drop
        for Guard<'_, TKey, TValue, TNodeSize, TAllocator>
    {
        fn drop(&mut self) {
            unsafe {
                let entries = RawRange::all(self.node, self.height);
                destroy(self.node, self.height, entries, self.allocator);
            }
        }
    }

    unsafe {
        // Even without entries an internal node needs a child to be valid.
        let first_child = match height.checked_sub(1) {
            None => None,
            Some(height) => Some(Guard {
                node: clone_subtree(source.child(0), height, allocator)?,
                height,
                allocator,
            }),
        };
        let node = NodePtr::allocate(height, allocator)?;
        if let Some(child) = first_child {
            node.set_child(0, child.node);
            mem::forget(child);
        }
        let guard = Guard {
            node,
            height,
            allocator,
        };
        for index in 0..source.len() {
            let entry = (source.key(index).as_ref().clone(), source.value(index).as_ref().clone());
            let child = match height.checked_sub(1) {
                None => None,
                Some(height) => Some(clone_subtree(source.child(index + 1), height, allocator)?),
            };
            node.insert(index, entry, child);
        }
        mem::forget(guard);
        Ok(node)
    }
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use std::{alloc::Global, vec::Vec};

    use super::*;

    type Tree<const TNodeSize: usize> = RawTree<u32, u32, TNodeSize>;

    /// Checks lengths and links of the subtree, and collects its keys.
    unsafe fn check_node<const TNodeSize: usize>(
        node: NodePtr<u32, u32, TNodeSize>,
        height: u32,
        is_root: bool,
        keys: &mut Vec<u32>,
    ) {
        unsafe {
            let len = node.len();
            assert!(len <= TNodeSize);
            assert!(is_root || len >= Tree::<TNodeSize>::MIN_LEN);
            assert!(height == 0 || len > 0);
            for index in 0..=len {
                if height > 0 {
                    let child = node.child(index);
                    assert!(child.parent() == Some((node, index)));
                    check_node(child, height - 1, false, keys);
                }
                if index < len {
                    keys.push(node.key(index).read());
                }
            }
        }
    }

    fn check<const TNodeSize: usize>(tree: &Tree<TNodeSize>) {
        let mut keys = Vec::new();
        if let Some(root) = tree.root() {
            unsafe {
                assert!(root.parent().is_none());
                check_node(root, tree.height, true, &mut keys);
            }
        }
        assert_eq!(keys.len(), tree.len().into_usize());
        assert!(keys.is_sorted_by(|a, b| a < b));
    }

    fn keeps_invariants<const TNodeSize: usize>() {
        let mut tree = Tree::<TNodeSize>::new();
        let keys = if cfg!(miri) { 60 } else { 600 };
        let mut random = 1_u32;
        // First mostly inserts, and then mostly removes.
        for limit in [3, 1] {
            for _ in 0..keys * 4 {
                random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let key = (random >> 8) % keys;
                match tree.find(&key) {
                    Ok(entry) if (random >> 4) % 4 >= limit => unsafe {
                        let ((removed, _), edge) = tree.remove(entry, &Global);
                        assert_eq!(removed, key);
                        assert!(edge.next_entry().is_none_or(|next| next.key().read() > key));
                        assert!(edge.previous_entry().is_none_or(|previous| previous.key().read() < key));
                    },
                    Err(edge) if (random >> 4) % 4 < limit => unsafe {
                        let spare = tree.prepare_insert(edge, &Global).unwrap();
                        assert_eq!(tree.insert(edge, key, !key, spare).read(), !key);
                    },
                    _ => {}
                }
                check(&tree);
            }
            let clone = tree.try_clone(&Global).unwrap();
            check(&clone);
            unsafe { clone.destroy(clone.all(), &Global) };
        }
        tree.retain(|key, _| key % 3 == 0, &Global);
        check(&tree);
        unsafe { tree.destroy(tree.all(), &Global) };
    }

    #[test]
    fn invariants_are_kept() {
        keeps_invariants::<2>();
        keeps_invariants::<3>();
        keeps_invariants::<4>();
        keeps_invariants::<5>();
        keeps_invariants::<11>();
        keeps_invariants::<32>();
    }
}
