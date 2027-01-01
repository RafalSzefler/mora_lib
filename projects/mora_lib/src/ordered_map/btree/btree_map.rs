//! The [`BTreeMap`] type: a safe map on top of `RawTree`.

use core::{
    alloc::Allocator,
    borrow::Borrow,
    cmp::Ordering,
    fmt::{Debug, Formatter},
    hash::{Hash, Hasher},
    iter::FusedIterator,
    marker::PhantomData,
    mem::{self, ManuallyDrop},
    ops::RangeBounds,
    ptr,
};

use mora_lib_macros::stable_repr;

use crate::{
    arrays::AllocationError,
    ordered_map::{InsertError, OrderedMap},
    primitives::{KVP, Length},
};

use super::raw_tree::{Entry, RawRange, RawTree};

/// Defines the map with the default node size, and with `Global` as the default
/// allocator, if the `std` feature is enabled.
///
/// The struct has to be defined twice, because `#[stable_repr]` doesn't support
/// `#[cfg]` on generic parameters.
macro_rules! define_map {
    (
        $( #[$meta: meta] )*
        pub struct $name: ident {
            $( $field: ident : $ty: ty ),+ $(,)?
        }
    ) => {
        #[cfg(feature = "std")]
        $( #[$meta] )*
        pub struct $name<TKey, TValue, const TNodeSize: usize = 11, TAllocator: Allocator = std::alloc::Global> {
            $( $field: $ty ),+
        }

        #[cfg(not(feature = "std"))]
        $( #[$meta] )*
        pub struct $name<TKey, TValue, const TNodeSize: usize, TAllocator: Allocator> {
            $( $field: $ty ),+
        }
    };
}

define_map! {
    /// An ordered map with a stable layout, based on a B-tree: the counterpart of
    /// [`BTreeMap`](https://doc.rust-lang.org/std/collections/struct.BTreeMap.html)
    /// from the standard library, but with a customizable size of nodes.
    ///
    /// It doesn't allocate until the first entry is inserted.
    ///
    /// Any keys, values and allocators can be used, but the map is
    /// [`StableRepr`](crate::stable_repr::StableRepr) only if all of them are.
    /// Not only the map, but also the memory it points to has a stable layout
    /// then.
    ///
    /// # Size of nodes
    ///
    /// `TNodeSize` is the greatest number of entries in a single node, and every
    /// node except for the root is at least half full. It has to be in the range
    /// `2..=65536`, which is checked at compile time. With the `std` feature the
    /// default is 11, the same as in the standard library.
    ///
    /// Each node is a separate allocation, with room for all `TNodeSize` entries
    /// from the beginning. Bigger nodes mean fewer allocations, a lower tree, and
    /// faster iteration. On the other hand inserting and removing moves up to
    /// `TNodeSize` entries within a node, and so big nodes are suitable for maps
    /// that are mostly read.
    ///
    /// ```
    /// use std::alloc::Global;
    /// use mora_lib::ordered_map::{BTreeMap, OrderedMap};
    ///
    /// let mut map = BTreeMap::<_, _, 64, _>::new_in(Global);
    /// map.insert(1, "one");
    /// assert_eq!(map.get(&1), Some(&"one"));
    /// ```
    ///
    /// ```compile_fail
    /// use std::alloc::Global;
    /// use mora_lib::ordered_map::BTreeMap;
    ///
    /// let map = BTreeMap::<u32, u32, 65537, _>::new_in(Global);
    /// ```
    ///
    /// # Examples
    ///
    /// ```
    /// # #[cfg(feature = "std")] {
    /// use mora_lib::ordered_map::{BTreeMap, OrderedMap};
    ///
    /// let mut map = BTreeMap::new();
    /// map.insert(3, "c");
    /// map.insert(1, "a");
    /// map.insert(2, "b");
    /// assert_eq!(map.insert(2, "B"), Some("b"));
    /// assert_eq!(map.first().unwrap().value, &"a");
    /// assert!(map.range(2..).map(|entry| *entry.value).eq(["B", "c"]));
    /// assert_eq!(map.remove(&3), Some("c"));
    /// # }
    /// ```
    #[stable_repr(root=crate)]
    #[must_use]
    pub struct BTreeMap {
        tree: RawTree<TKey, TValue, TNodeSize>,
        allocator: TAllocator,
    }
}

// SAFETY: the map owns its entries, just like `Vec` does.
unsafe impl<TKey: Send, TValue: Send, const TNodeSize: usize, TAllocator: Allocator + Send> Send
    for BTreeMap<TKey, TValue, TNodeSize, TAllocator>
{
}
unsafe impl<TKey: Sync, TValue: Sync, const TNodeSize: usize, TAllocator: Allocator + Sync> Sync
    for BTreeMap<TKey, TValue, TNodeSize, TAllocator>
{
}

#[cfg(feature = "std")]
impl<TKey, TValue> BTreeMap<TKey, TValue> {
    /// Creates an empty map with the default size of nodes, without allocating.
    /// See [`BTreeMap::new_in`] for the version with a custom one.
    #[inline]
    pub const fn new() -> Self {
        Self::new_in(std::alloc::Global)
    }
}

impl<TKey, TValue, const TNodeSize: usize, TAllocator: Allocator> BTreeMap<TKey, TValue, TNodeSize, TAllocator> {
    /// Creates an empty map, without allocating.
    #[inline]
    pub const fn new_in(allocator: TAllocator) -> Self {
        Self {
            tree: RawTree::new(),
            allocator,
        }
    }

    /// Returns the underlying allocator.
    #[inline]
    pub const fn allocator(&self) -> &TAllocator {
        &self.allocator
    }

    /// Returns an iterator over all entries, in the ascending order of keys.
    #[inline]
    pub fn iter(&self) -> Iter<'_, TKey, TValue, TNodeSize> {
        Iter {
            range: Range {
                inner: self.tree.all(),
                marker: PhantomData,
            },
            remaining: self.tree.len().into_usize(),
        }
    }

    /// Returns an iterator over all entries, with mutable values, in the
    /// ascending order of keys.
    #[inline]
    pub fn iter_mut(&mut self) -> IterMut<'_, TKey, TValue, TNodeSize> {
        IterMut {
            range: RangeMut {
                inner: self.tree.all(),
                marker: PhantomData,
            },
            remaining: self.tree.len().into_usize(),
        }
    }

    /// Returns an iterator over entries with keys inside of `range`, in the
    /// ascending order of keys.
    ///
    /// # Panics
    ///
    /// Panics if the start of `range` is greater than its end, or if they are
    /// equal and both excluded.
    #[inline]
    pub fn range<Q, TRange>(&self, range: TRange) -> Range<'_, TKey, TValue, TNodeSize>
    where
        TKey: Borrow<Q>,
        Q: Ord + ?Sized,
        TRange: RangeBounds<Q>,
    {
        Range {
            inner: self.tree.range(range.start_bound(), range.end_bound()),
            marker: PhantomData,
        }
    }

    /// Returns an iterator over entries with keys inside of `range`, with
    /// mutable values, in the ascending order of keys.
    ///
    /// # Panics
    ///
    /// Panics if the start of `range` is greater than its end, or if they are
    /// equal and both excluded.
    #[inline]
    pub fn range_mut<Q, TRange>(&mut self, range: TRange) -> RangeMut<'_, TKey, TValue, TNodeSize>
    where
        TKey: Borrow<Q>,
        Q: Ord + ?Sized,
        TRange: RangeBounds<Q>,
    {
        RangeMut {
            inner: self.tree.range(range.start_bound(), range.end_bound()),
            marker: PhantomData,
        }
    }

    /// Removes the entry and returns it.
    ///
    /// # Safety
    ///
    /// It has to be an entry of this map.
    #[inline]
    unsafe fn remove_at(&mut self, entry: Entry<TKey, TValue, TNodeSize>) -> KVP<TKey, TValue> {
        KVP::pack(unsafe { self.tree.remove(entry, &self.allocator).0 })
    }
}

/// Never holds more than [`Length::MAX`] entries: inserting fails then, just
/// like it does when an allocation fails.
impl<TKey: Ord, TValue, const TNodeSize: usize, TAllocator: Allocator> OrderedMap
    for BTreeMap<TKey, TValue, TNodeSize, TAllocator>
{
    type Key = TKey;
    type Value = TValue;

    #[inline]
    fn len(&self) -> Length {
        self.tree.len()
    }

    #[inline]
    fn get_entry<Q>(&self, key: &Q) -> Option<KVP<&TKey, &TValue>>
    where
        TKey: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        let entry = self.tree.find(key).ok()?;
        Some(unsafe { as_ref(entry) })
    }

    #[inline]
    fn get_mut<Q>(&mut self, key: &Q) -> Option<&mut TValue>
    where
        TKey: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        let entry = self.tree.find(key).ok()?;
        Some(unsafe { entry.value().as_mut() })
    }

    #[inline]
    fn try_insert(&mut self, key: TKey, value: TValue) -> Result<Option<TValue>, InsertError<KVP<TKey, TValue>>> {
        match self.tree.find(&key) {
            Ok(entry) => Ok(Some(mem::replace(unsafe { entry.value().as_mut() }, value))),
            Err(edge) => unsafe {
                let Ok(spare) = self.tree.prepare_insert(edge, &self.allocator) else {
                    return Err(InsertError {
                        value: KVP { key, value },
                    });
                };
                self.tree.insert(edge, key, value, spare);
                Ok(None)
            },
        }
    }

    #[inline]
    fn try_get_or_insert_with(
        &mut self,
        key: TKey,
        make: impl FnOnce() -> TValue,
    ) -> Result<&mut TValue, InsertError<TKey>> {
        let mut value = match self.tree.find(&key) {
            Ok(entry) => unsafe { entry.value() },
            Err(edge) => unsafe {
                let Ok(spare) = self.tree.prepare_insert(edge, &self.allocator) else {
                    return Err(InsertError { value: key });
                };
                // Nothing is inserted yet, and so it's fine for `make` to panic.
                let value = make();
                self.tree.insert(edge, key, value, spare)
            },
        };
        Ok(unsafe { value.as_mut() })
    }

    #[inline]
    fn remove_entry<Q>(&mut self, key: &Q) -> Option<KVP<TKey, TValue>>
    where
        TKey: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        let entry = self.tree.find(key).ok()?;
        Some(unsafe { self.remove_at(entry) })
    }

    #[inline]
    fn pop_first(&mut self) -> Option<KVP<TKey, TValue>> {
        let entry = self.tree.first()?;
        Some(unsafe { self.remove_at(entry) })
    }

    #[inline]
    fn pop_last(&mut self) -> Option<KVP<TKey, TValue>> {
        let entry = self.tree.last()?;
        Some(unsafe { self.remove_at(entry) })
    }

    #[inline]
    fn retain(&mut self, keep: impl FnMut(&TKey, &mut TValue) -> bool) {
        self.tree.retain(keep, &self.allocator);
    }

    #[inline]
    fn iter(&self) -> impl DoubleEndedIterator<Item = KVP<&TKey, &TValue>> + ExactSizeIterator {
        self.iter()
    }

    #[inline]
    fn iter_mut(&mut self) -> impl DoubleEndedIterator<Item = KVP<&TKey, &mut TValue>> + ExactSizeIterator {
        self.iter_mut()
    }

    #[inline]
    fn range<Q, TRange>(&self, range: TRange) -> impl DoubleEndedIterator<Item = KVP<&TKey, &TValue>>
    where
        TKey: Borrow<Q>,
        Q: Ord + ?Sized,
        TRange: RangeBounds<Q>,
    {
        self.range(range)
    }

    #[inline]
    fn range_mut<Q, TRange>(&mut self, range: TRange) -> impl DoubleEndedIterator<Item = KVP<&TKey, &mut TValue>>
    where
        TKey: Borrow<Q>,
        Q: Ord + ?Sized,
        TRange: RangeBounds<Q>,
    {
        self.range_mut(range)
    }

    #[inline]
    fn first(&self) -> Option<KVP<&TKey, &TValue>> {
        self.tree.first().map(|entry| unsafe { as_ref(entry) })
    }

    #[inline]
    fn last(&self) -> Option<KVP<&TKey, &TValue>> {
        self.tree.last().map(|entry| unsafe { as_ref(entry) })
    }

    /// Drops all entries, and frees the memory.
    #[inline]
    fn clear(&mut self) {
        // Has to be replaced first, in case dropping an entry panics.
        let tree = mem::replace(&mut self.tree, RawTree::new());
        unsafe { tree.destroy(tree.all(), &self.allocator) };
    }
}

impl<TKey, TValue, const TNodeSize: usize, TAllocator: Allocator> Drop
    for BTreeMap<TKey, TValue, TNodeSize, TAllocator>
{
    #[inline]
    fn drop(&mut self) {
        unsafe { self.tree.destroy(self.tree.all(), &self.allocator) };
    }
}

/// Panics if the allocation fails.
impl<TKey, TValue, const TNodeSize: usize, TAllocator> Clone for BTreeMap<TKey, TValue, TNodeSize, TAllocator>
where
    TKey: Clone,
    TValue: Clone,
    TAllocator: Allocator + Clone,
{
    fn clone(&self) -> Self {
        let allocator = self.allocator.clone();
        match self.tree.try_clone(&allocator) {
            Ok(tree) => Self { tree, allocator },
            Err(error) => allocation_failed(error),
        }
    }
}

impl<TKey, TValue, const TNodeSize: usize, TAllocator: Allocator + Default> Default
    for BTreeMap<TKey, TValue, TNodeSize, TAllocator>
{
    #[inline]
    fn default() -> Self {
        Self::new_in(TAllocator::default())
    }
}

impl<TKey: Debug, TValue: Debug, const TNodeSize: usize, TAllocator: Allocator> Debug
    for BTreeMap<TKey, TValue, TNodeSize, TAllocator>
{
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        f.debug_map().entries(self.iter().map(KVP::unpack)).finish()
    }
}

impl<TKey: PartialEq, TValue: PartialEq, const TNodeSize: usize, TAllocator: Allocator> PartialEq
    for BTreeMap<TKey, TValue, TNodeSize, TAllocator>
{
    fn eq(&self, other: &Self) -> bool {
        self.tree.len() == other.tree.len() && self.iter().eq(other.iter())
    }
}

impl<TKey: Eq, TValue: Eq, const TNodeSize: usize, TAllocator: Allocator> Eq
    for BTreeMap<TKey, TValue, TNodeSize, TAllocator>
{
}

/// Compares entries lexicographically.
impl<TKey: PartialOrd, TValue: PartialOrd, const TNodeSize: usize, TAllocator: Allocator> PartialOrd
    for BTreeMap<TKey, TValue, TNodeSize, TAllocator>
{
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        let other = other.iter().map(KVP::unpack);
        self.iter().map(KVP::unpack).partial_cmp(other)
    }
}

/// Compares entries lexicographically.
impl<TKey: Ord, TValue: Ord, const TNodeSize: usize, TAllocator: Allocator> Ord
    for BTreeMap<TKey, TValue, TNodeSize, TAllocator>
{
    fn cmp(&self, other: &Self) -> Ordering {
        let other = other.iter().map(KVP::unpack);
        self.iter().map(KVP::unpack).cmp(other)
    }
}

impl<TKey: Hash, TValue: Hash, const TNodeSize: usize, TAllocator: Allocator> Hash
    for BTreeMap<TKey, TValue, TNodeSize, TAllocator>
{
    fn hash<THasher: Hasher>(&self, state: &mut THasher) {
        self.tree.len().hash(state);
        for entry in self {
            entry.hash(state);
        }
    }
}

/// Panics if there is no room for a new entry.
impl<TKey: Ord, TValue, const TNodeSize: usize, TAllocator: Allocator> Extend<(TKey, TValue)>
    for BTreeMap<TKey, TValue, TNodeSize, TAllocator>
{
    fn extend<I: IntoIterator<Item = (TKey, TValue)>>(&mut self, entries: I) {
        for (key, value) in entries {
            self.insert(key, value);
        }
    }
}

/// Panics if there is no room for a new entry.
impl<TKey: Ord, TValue, const TNodeSize: usize, TAllocator: Allocator + Default> FromIterator<(TKey, TValue)>
    for BTreeMap<TKey, TValue, TNodeSize, TAllocator>
{
    fn from_iter<I: IntoIterator<Item = (TKey, TValue)>>(entries: I) -> Self {
        let mut map = Self::default();
        map.extend(entries);
        map
    }
}

/// An iterator over entries of a [`BTreeMap`] with keys from a given range.
#[must_use]
pub struct Range<'a, TKey, TValue, const TNodeSize: usize> {
    inner: RawRange<TKey, TValue, TNodeSize>,
    marker: PhantomData<&'a KVP<TKey, TValue>>,
}

/// An iterator over entries of a [`BTreeMap`] with keys from a given range, with
/// mutable values.
#[must_use]
pub struct RangeMut<'a, TKey, TValue, const TNodeSize: usize> {
    inner: RawRange<TKey, TValue, TNodeSize>,
    marker: PhantomData<&'a mut KVP<TKey, TValue>>,
}

/// An iterator over entries of a [`BTreeMap`].
#[must_use]
pub struct Iter<'a, TKey, TValue, const TNodeSize: usize> {
    range: Range<'a, TKey, TValue, TNodeSize>,
    remaining: usize,
}

/// An iterator over entries of a [`BTreeMap`], with mutable values.
#[must_use]
pub struct IterMut<'a, TKey, TValue, const TNodeSize: usize> {
    range: RangeMut<'a, TKey, TValue, TNodeSize>,
    remaining: usize,
}

/// An iterator that moves entries out of a [`BTreeMap`]. The memory is freed when
/// it is dropped.
#[must_use]
pub struct IntoIter<TKey, TValue, const TNodeSize: usize, TAllocator: Allocator> {
    range: RawRange<TKey, TValue, TNodeSize>,
    remaining: usize,
    tree: RawTree<TKey, TValue, TNodeSize>,
    allocator: TAllocator,
}

// SAFETY: these are equivalent to, respectively, a shared reference, a mutable
// reference, and the map itself. `Iter` and `IterMut` just wrap the first two.
unsafe impl<TKey: Sync, TValue: Sync, const TNodeSize: usize> Send for Range<'_, TKey, TValue, TNodeSize> {}
unsafe impl<TKey: Sync, TValue: Sync, const TNodeSize: usize> Sync for Range<'_, TKey, TValue, TNodeSize> {}
unsafe impl<TKey: Send, TValue: Send, const TNodeSize: usize> Send for RangeMut<'_, TKey, TValue, TNodeSize> {}
unsafe impl<TKey: Sync, TValue: Sync, const TNodeSize: usize> Sync for RangeMut<'_, TKey, TValue, TNodeSize> {}
unsafe impl<TKey: Send, TValue: Send, const TNodeSize: usize, TAllocator: Allocator + Send> Send
    for IntoIter<TKey, TValue, TNodeSize, TAllocator>
{
}
unsafe impl<TKey: Sync, TValue: Sync, const TNodeSize: usize, TAllocator: Allocator + Sync> Sync
    for IntoIter<TKey, TValue, TNodeSize, TAllocator>
{
}

/// # Safety
///
/// The entry has to be valid, and not mutably borrowed, for `'a`.
#[inline(always)]
unsafe fn as_ref<'a, TKey, TValue, const TNodeSize: usize>(
    entry: Entry<TKey, TValue, TNodeSize>,
) -> KVP<&'a TKey, &'a TValue> {
    unsafe {
        KVP {
            key: entry.key().as_ref(),
            value: entry.value().as_ref(),
        }
    }
}

/// # Safety
///
/// The entry has to be valid, and not borrowed, for `'a`.
#[inline(always)]
unsafe fn as_mut<'a, TKey, TValue, const TNodeSize: usize>(
    entry: Entry<TKey, TValue, TNodeSize>,
) -> KVP<&'a TKey, &'a mut TValue> {
    unsafe {
        KVP {
            key: entry.key().as_ref(),
            value: entry.value().as_mut(),
        }
    }
}

/// # Safety
///
/// The entry has to be valid, and can't be used afterwards.
#[inline(always)]
unsafe fn read<TKey, TValue, const TNodeSize: usize>(entry: Entry<TKey, TValue, TNodeSize>) -> KVP<TKey, TValue> {
    unsafe {
        KVP {
            key: entry.key().read(),
            value: entry.value().read(),
        }
    }
}

impl<TKey, TValue, const TNodeSize: usize> Clone for Range<'_, TKey, TValue, TNodeSize> {
    #[inline]
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
            marker: PhantomData,
        }
    }
}

impl<TKey, TValue, const TNodeSize: usize> Clone for Iter<'_, TKey, TValue, TNodeSize> {
    #[inline]
    fn clone(&self) -> Self {
        Self {
            range: self.range.clone(),
            remaining: self.remaining,
        }
    }
}

impl<'a, TKey, TValue, const TNodeSize: usize> Iterator for Range<'a, TKey, TValue, TNodeSize> {
    type Item = KVP<&'a TKey, &'a TValue>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        unsafe { self.inner.next().map(|entry| as_ref(entry)) }
    }
}

impl<TKey, TValue, const TNodeSize: usize> DoubleEndedIterator for Range<'_, TKey, TValue, TNodeSize> {
    #[inline]
    fn next_back(&mut self) -> Option<Self::Item> {
        unsafe { self.inner.next_back().map(|entry| as_ref(entry)) }
    }
}

impl<'a, TKey, TValue, const TNodeSize: usize> Iterator for RangeMut<'a, TKey, TValue, TNodeSize> {
    type Item = KVP<&'a TKey, &'a mut TValue>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        unsafe { self.inner.next().map(|entry| as_mut(entry)) }
    }
}

impl<TKey, TValue, const TNodeSize: usize> DoubleEndedIterator for RangeMut<'_, TKey, TValue, TNodeSize> {
    #[inline]
    fn next_back(&mut self) -> Option<Self::Item> {
        unsafe { self.inner.next_back().map(|entry| as_mut(entry)) }
    }
}

impl<TKey, TValue, const TNodeSize: usize> FusedIterator for Range<'_, TKey, TValue, TNodeSize> {}
impl<TKey, TValue, const TNodeSize: usize> FusedIterator for RangeMut<'_, TKey, TValue, TNodeSize> {}

/// Implements iterators that know the number of remaining entries.
macro_rules! impl_exact_size_iterator {
    ( [$( $generics: tt )*] $name: ty, $item: ty, |$self: ident| $next: expr, $next_back: expr ) => {
        impl<$( $generics )*> Iterator for $name {
            type Item = $item;

            #[inline]
            fn next(&mut $self) -> Option<Self::Item> {
                let entry = $next?;
                $self.remaining -= 1;
                Some(entry)
            }

            #[inline]
            fn size_hint(&self) -> (usize, Option<usize>) {
                (self.remaining, Some(self.remaining))
            }
        }

        impl<$( $generics )*> DoubleEndedIterator for $name {
            #[inline]
            fn next_back(&mut $self) -> Option<Self::Item> {
                let entry = $next_back?;
                $self.remaining -= 1;
                Some(entry)
            }
        }

        impl<$( $generics )*> ExactSizeIterator for $name {}
        impl<$( $generics )*> FusedIterator for $name {}
    };
}

impl_exact_size_iterator!(
    ['a, TKey, TValue, const TNodeSize: usize] Iter<'a, TKey, TValue, TNodeSize>,
    KVP<&'a TKey, &'a TValue>,
    |self| self.range.next(),
    self.range.next_back()
);
impl_exact_size_iterator!(
    ['a, TKey, TValue, const TNodeSize: usize] IterMut<'a, TKey, TValue, TNodeSize>,
    KVP<&'a TKey, &'a mut TValue>,
    |self| self.range.next(),
    self.range.next_back()
);
impl_exact_size_iterator!(
    [TKey, TValue, const TNodeSize: usize, TAllocator: Allocator] IntoIter<TKey, TValue, TNodeSize, TAllocator>,
    KVP<TKey, TValue>,
    |self| unsafe { self.range.next().map(|entry| read(entry)) },
    unsafe { self.range.next_back().map(|entry| read(entry)) }
);

impl<TKey, TValue, const TNodeSize: usize, TAllocator: Allocator> Drop
    for IntoIter<TKey, TValue, TNodeSize, TAllocator>
{
    #[inline]
    fn drop(&mut self) {
        unsafe { self.tree.destroy(self.range.clone(), &self.allocator) };
    }
}

impl<'a, TKey, TValue, const TNodeSize: usize, TAllocator: Allocator> IntoIterator
    for &'a BTreeMap<TKey, TValue, TNodeSize, TAllocator>
{
    type Item = KVP<&'a TKey, &'a TValue>;
    type IntoIter = Iter<'a, TKey, TValue, TNodeSize>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<'a, TKey, TValue, const TNodeSize: usize, TAllocator: Allocator> IntoIterator
    for &'a mut BTreeMap<TKey, TValue, TNodeSize, TAllocator>
{
    type Item = KVP<&'a TKey, &'a mut TValue>;
    type IntoIter = IterMut<'a, TKey, TValue, TNodeSize>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

impl<TKey, TValue, const TNodeSize: usize, TAllocator: Allocator> IntoIterator
    for BTreeMap<TKey, TValue, TNodeSize, TAllocator>
{
    type Item = KVP<TKey, TValue>;
    type IntoIter = IntoIter<TKey, TValue, TNodeSize, TAllocator>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        let map = ManuallyDrop::new(self);
        // SAFETY: everything is moved out, and the map is not dropped.
        unsafe {
            IntoIter {
                range: map.tree.all(),
                remaining: map.tree.len().into_usize(),
                tree: ptr::read(&raw const map.tree),
                allocator: ptr::read(&raw const map.allocator),
            }
        }
    }
}

/// Panics because of an allocation error.
#[cold]
#[inline(never)]
fn allocation_failed(error: AllocationError) -> ! {
    panic!("failed to allocate memory for an ordered map: {error}");
}
