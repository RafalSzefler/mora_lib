//! The [`FlatHashMap`] type: a safe map on top of `RawTable`.

use core::{
    alloc::Allocator,
    borrow::Borrow,
    fmt::{Debug, Formatter},
    hash::{BuildHasher, Hash},
    iter::FusedIterator,
    marker::PhantomData,
    mem::{self, ManuallyDrop},
    ptr,
};

use mora_lib_macros::stable_repr;

use crate::{
    arrays::AllocationError,
    primitives::{KVP, Length},
};

use super::{
    HashMap, InsertError,
    raw_table::{RawIter, RawTable},
};
#[cfg(any(feature = "std", doc))]
use crate::hashers::BuildSipHasher;

/// Defines the map with `Global` as the default allocator if the `std` feature
/// is enabled.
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
        pub struct $name<TKey, TValue, THasher: BuildHasher = BuildSipHasher<1, 3>, TAllocator: Allocator = std::alloc::Global> {
            $( $field: $ty ),+
        }

        #[cfg(not(feature = "std"))]
        $( #[$meta] )*
        pub struct $name<TKey, TValue, THasher: BuildHasher, TAllocator: Allocator> {
            $( $field: $ty ),+
        }
    };
}

define_map! {
    /// A growable hash map with a stable layout, that follows the design of
    /// [`absl::flat_hash_map`](https://abseil.io/about/design/swisstables): the
    /// counterpart of [`HashMap`](https://doc.rust-lang.org/std/collections/struct.HashMap.html)
    /// from the standard library.
    ///
    /// Entries are stored directly in a single allocation, together with one
    /// byte of metadata for each slot. These bytes are matched in groups, with
    /// SIMD instructions if possible. At most 7/8 of slots are used. It doesn't
    /// allocate until the first entry is inserted.
    ///
    /// Any keys, values, hashers and allocators can be used, but the map is
    /// [`StableRepr`](crate::stable_repr::StableRepr) only if all of them are.
    /// Those from [`hashers`](crate::hashers) are.
    ///
    /// # Default hasher
    ///
    /// With the `std` feature the default hasher is [`BuildSipHasher<1, 3>`](BuildSipHasher).
    /// It uses the same algorithm as [`RandomState`](https://doc.rust-lang.org/std/hash/struct.RandomState.html),
    /// the default one in the standard library, but it has a stable layout. Every
    /// map, except for clones, gets different random keys. Without `std` there is
    /// no default, and the hasher has to be chosen explicitly.
    ///
    /// It is designed to resist deliberate collisions: whoever controls the keys
    /// of the map, but doesn't know the keys of the hasher, shouldn't be able to
    /// make many of them have the same hash. Otherwise each operation could take
    /// time linear in the number of entries, which allows denial-of-service
    /// attacks. That makes the default suitable for keys from untrusted sources,
    /// such as network requests or uploaded files.
    ///
    /// The price is speed, especially for short keys such as integers. If all
    /// keys can be trusted, then [`BuildMixHasher`](crate::hashers::BuildMixHasher)
    /// is a few times faster. **It doesn't protect against deliberate collisions**
    /// though: some keys, e.g. strings or `u128`s, can be crafted to collide
    /// regardless of its seed.
    ///
    /// ```
    /// use std::alloc::Global;
    /// use mora_lib::{hashers::BuildMixHasher, hash_map::{FlatHashMap, HashMap}};
    ///
    /// let mut map = FlatHashMap::with_hasher_in(BuildMixHasher::default(), Global);
    /// map.insert(1, "trusted");
    /// assert_eq!(map.get(&1), Some(&"trusted"));
    /// ```
    ///
    /// # Stability of the layout
    ///
    /// Not only the map, but also the memory it points to has a stable layout.
    /// It depends on the target though, because groups have 16 bytes if SSE2 is
    /// available, and 8 bytes otherwise. Note that sharing a map also requires
    /// both sides to agree on how the keys are hashed, and implementations of
    /// [`Hash`] in the standard library don't guarantee that between releases.
    ///
    /// # Examples
    ///
    /// ```
    /// # #[cfg(feature = "std")] {
    /// use mora_lib::hash_map::{FlatHashMap, HashMap};
    ///
    /// let mut map = FlatHashMap::new();
    /// map.insert("one", 1);
    /// map.insert("two", 2);
    /// assert_eq!(map.insert("one", 3), Some(1));
    /// assert_eq!(map.get("one"), Some(&3));
    /// assert_eq!(map.remove("two"), Some(2));
    /// assert_eq!(map.get("two"), None);
    /// # }
    /// ```
    #[stable_repr(root=crate)]
    #[must_use]
    pub struct FlatHashMap {
        table: RawTable<KVP<TKey, TValue>>,
        hasher: THasher,
        allocator: TAllocator,
    }
}

// SAFETY: the map owns its entries, just like `Vec` does.
unsafe impl<TKey: Send, TValue: Send, THasher: BuildHasher + Send, TAllocator: Allocator + Send> Send
    for FlatHashMap<TKey, TValue, THasher, TAllocator>
{
}
unsafe impl<TKey: Sync, TValue: Sync, THasher: BuildHasher + Sync, TAllocator: Allocator + Sync> Sync
    for FlatHashMap<TKey, TValue, THasher, TAllocator>
{
}

#[cfg(feature = "std")]
impl<TKey, TValue> FlatHashMap<TKey, TValue> {
    /// Creates an empty map with the default hasher, without allocating.
    #[inline]
    pub fn new() -> Self {
        Self::with_hasher_in(BuildSipHasher::default(), std::alloc::Global)
    }

    /// Creates an empty map with the default hasher, and with room for at least
    /// `capacity` entries.
    ///
    /// # Panics
    ///
    /// Panics if the allocation fails.
    #[inline]
    pub fn with_capacity(capacity: Length) -> Self {
        Self::with_capacity_and_hasher_in(capacity, BuildSipHasher::default(), std::alloc::Global)
    }
}

impl<TKey, TValue, THasher: BuildHasher, TAllocator: Allocator> FlatHashMap<TKey, TValue, THasher, TAllocator> {
    /// Creates an empty map, without allocating.
    #[inline]
    pub const fn with_hasher_in(hasher: THasher, allocator: TAllocator) -> Self {
        Self {
            table: RawTable::new(),
            hasher,
            allocator,
        }
    }

    /// Creates an empty map with room for at least `capacity` entries.
    ///
    /// # Panics
    ///
    /// Panics if the allocation fails. See
    /// [`FlatHashMap::try_with_capacity_and_hasher_in`] for the version that
    /// doesn't.
    #[inline]
    pub fn with_capacity_and_hasher_in(capacity: Length, hasher: THasher, allocator: TAllocator) -> Self {
        match Self::try_with_capacity_and_hasher_in(capacity, hasher, allocator) {
            Ok(map) => map,
            Err(error) => allocation_failed(error),
        }
    }

    /// Creates an empty map with room for at least `capacity` entries.
    ///
    /// # Errors
    ///
    /// Returns [`AllocationError`] if the allocation fails.
    pub fn try_with_capacity_and_hasher_in(
        capacity: Length,
        hasher: THasher,
        allocator: TAllocator,
    ) -> Result<Self, AllocationError> {
        Ok(Self {
            table: RawTable::with_room_for(capacity, &allocator)?,
            hasher,
            allocator,
        })
    }

    /// Returns the underlying hasher.
    #[inline]
    pub const fn hasher(&self) -> &THasher {
        &self.hasher
    }

    /// Returns the underlying allocator.
    #[inline]
    pub const fn allocator(&self) -> &TAllocator {
        &self.allocator
    }

    /// Returns an iterator over all entries, in an unspecified order.
    #[inline]
    pub fn iter(&self) -> Iter<'_, TKey, TValue> {
        Iter {
            inner: self.table.iter(),
            marker: PhantomData,
        }
    }

    /// Returns an iterator over all entries, with mutable values, in an
    /// unspecified order.
    #[inline]
    pub fn iter_mut(&mut self) -> IterMut<'_, TKey, TValue> {
        IterMut {
            inner: self.table.iter(),
            marker: PhantomData,
        }
    }
}

/// Returns the function that hashes entries of a map.
#[inline(always)]
fn entry_hasher<TKey: Hash, TValue, THasher: BuildHasher>(hasher: &THasher) -> impl Fn(&KVP<TKey, TValue>) -> u64 {
    move |entry| hasher.hash_one(&entry.key)
}

impl<TKey, TValue, THasher, TAllocator> FlatHashMap<TKey, TValue, THasher, TAllocator>
where
    TKey: Hash + Eq,
    THasher: BuildHasher,
    TAllocator: Allocator,
{
    /// Makes room for at least `additional` more entries.
    ///
    /// # Panics
    ///
    /// Panics if the allocation fails. See [`FlatHashMap::try_reserve`] for the
    /// version that doesn't.
    #[inline]
    pub fn reserve(&mut self, additional: Length) {
        if let Err(error) = self.try_reserve(additional) {
            allocation_failed(error);
        }
    }

    /// Makes room for at least `additional` more entries.
    ///
    /// # Errors
    ///
    /// Returns [`AllocationError`] if the allocation fails. The map is not
    /// modified then.
    #[inline]
    pub fn try_reserve(&mut self, additional: Length) -> Result<(), AllocationError> {
        self.table
            .reserve(additional, entry_hasher(&self.hasher), &self.allocator)
    }

    /// Frees as much of unused memory as possible. If that requires an
    /// allocation, and it fails, then the map is not modified.
    pub fn shrink_to_fit(&mut self) {
        // The map is still valid on error, just bigger than necessary.
        let _ = self.table.shrink(entry_hasher(&self.hasher), &self.allocator);
    }

    /// Returns the slot of `key`.
    #[inline(always)]
    fn find<Q>(&self, key: &Q) -> Option<usize>
    where
        TKey: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.table
            .find(self.hasher.hash_one(key), |entry| entry.key.borrow() == key)
    }
}

/// Never holds more than [`Length::MAX`] entries: inserting fails then, just
/// like it does when an allocation fails.
impl<TKey, TValue, THasher, TAllocator> HashMap for FlatHashMap<TKey, TValue, THasher, TAllocator>
where
    TKey: Hash + Eq,
    THasher: BuildHasher,
    TAllocator: Allocator,
{
    type Key = TKey;
    type Value = TValue;

    #[inline]
    fn len(&self) -> Length {
        self.table.len()
    }

    /// Returns the number of entries that fit without growing. Removing an entry
    /// may decrease it, until the map is rehashed.
    #[inline]
    fn capacity(&self) -> Length {
        self.table.room()
    }

    #[inline]
    fn get_entry<Q>(&self, key: &Q) -> Option<KVP<&TKey, &TValue>>
    where
        TKey: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        let slot = self.find(key)?;
        let KVP { key, value } = unsafe { self.table.item(slot).as_ref() };
        Some(KVP { key, value })
    }

    #[inline]
    fn get_mut<Q>(&mut self, key: &Q) -> Option<&mut TValue>
    where
        TKey: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        let slot = self.find(key)?;
        Some(unsafe { &mut self.table.item(slot).as_mut().value })
    }

    #[inline]
    fn try_insert(&mut self, key: TKey, value: TValue) -> Result<Option<TValue>, InsertError<KVP<TKey, TValue>>> {
        let hash = self.hasher.hash_one(&key);
        match self.table.find_or_vacant(hash, |entry| entry.key == key) {
            Ok(slot) => {
                let entry = unsafe { self.table.item(slot).as_mut() };
                Ok(Some(mem::replace(&mut entry.value, value)))
            }
            Err(vacant) => unsafe {
                let hash_item = entry_hasher(&self.hasher);
                let Ok(slot) = self.table.prepare_insert(hash, vacant, hash_item, &self.allocator) else {
                    return Err(InsertError {
                        value: KVP { key, value },
                    });
                };
                self.table.insert(hash, slot, KVP { key, value });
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
        let hash = self.hasher.hash_one(&key);
        let slot = match self.table.find_or_vacant(hash, |entry| entry.key == key) {
            Ok(slot) => slot,
            Err(vacant) => unsafe {
                let hash_item = entry_hasher(&self.hasher);
                let Ok(slot) = self.table.prepare_insert(hash, vacant, hash_item, &self.allocator) else {
                    return Err(InsertError { value: key });
                };
                // Nothing is inserted yet, and so it's fine for `make` to panic.
                let value = make();
                self.table.insert(hash, slot, KVP { key, value });
                slot
            },
        };
        Ok(unsafe { &mut self.table.item(slot).as_mut().value })
    }

    #[inline]
    fn remove_entry<Q>(&mut self, key: &Q) -> Option<KVP<TKey, TValue>>
    where
        TKey: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        let slot = self.find(key)?;
        unsafe {
            self.table.erase(slot);
            Some(self.table.item(slot).read())
        }
    }

    #[inline]
    fn retain(&mut self, mut keep: impl FnMut(&TKey, &mut TValue) -> bool) {
        let mut slots = self.table.iter();
        while let Some(slot) = slots.next_slot() {
            unsafe {
                let mut item = self.table.item(slot);
                let KVP { key, value } = item.as_mut();
                if !keep(key, value) {
                    // Has to be erased first, in case dropping it panics.
                    self.table.erase(slot);
                    item.drop_in_place();
                }
            }
        }
    }

    #[inline]
    fn iter(&self) -> impl ExactSizeIterator<Item = KVP<&TKey, &TValue>> {
        self.iter()
    }

    #[inline]
    fn iter_mut(&mut self) -> impl ExactSizeIterator<Item = KVP<&TKey, &mut TValue>> {
        self.iter_mut()
    }

    /// Drops all entries, but keeps the allocated memory.
    #[inline]
    fn clear(&mut self) {
        self.table.clear();
    }
}

impl<TKey, TValue, THasher: BuildHasher, TAllocator: Allocator> Drop for FlatHashMap<TKey, TValue, THasher, TAllocator> {
    #[inline]
    fn drop(&mut self) {
        unsafe { self.table.destroy(self.table.iter(), &self.allocator) };
    }
}

/// The clone has the same hasher, including its random keys or seed, if any.
///
/// Panics if the allocation fails.
impl<TKey, TValue, THasher, TAllocator> Clone for FlatHashMap<TKey, TValue, THasher, TAllocator>
where
    TKey: Clone,
    TValue: Clone,
    THasher: BuildHasher + Clone,
    TAllocator: Allocator + Clone,
{
    fn clone(&self) -> Self {
        let hasher = self.hasher.clone();
        let allocator = self.allocator.clone();
        match self.table.try_clone(&allocator) {
            Ok(table) => Self {
                table,
                hasher,
                allocator,
            },
            Err(error) => allocation_failed(error),
        }
    }
}

impl<TKey, TValue, THasher, TAllocator> Default for FlatHashMap<TKey, TValue, THasher, TAllocator>
where
    THasher: BuildHasher + Default,
    TAllocator: Allocator + Default,
{
    #[inline]
    fn default() -> Self {
        Self::with_hasher_in(THasher::default(), TAllocator::default())
    }
}

impl<TKey: Debug, TValue: Debug, THasher: BuildHasher, TAllocator: Allocator> Debug
    for FlatHashMap<TKey, TValue, THasher, TAllocator>
{
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        f.debug_map().entries(self.iter().map(KVP::unpack)).finish()
    }
}

impl<TKey, TValue, THasher, TAllocator> PartialEq for FlatHashMap<TKey, TValue, THasher, TAllocator>
where
    TKey: Hash + Eq,
    TValue: PartialEq,
    THasher: BuildHasher,
    TAllocator: Allocator,
{
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len()
            && self
                .iter()
                .all(|entry| other.get(entry.key).is_some_and(|value| *entry.value == *value))
    }
}

impl<TKey, TValue, THasher, TAllocator> Eq for FlatHashMap<TKey, TValue, THasher, TAllocator>
where
    TKey: Hash + Eq,
    TValue: Eq,
    THasher: BuildHasher,
    TAllocator: Allocator,
{
}

/// Panics if there is no room for a new entry.
impl<TKey, TValue, THasher, TAllocator> Extend<(TKey, TValue)> for FlatHashMap<TKey, TValue, THasher, TAllocator>
where
    TKey: Hash + Eq,
    THasher: BuildHasher,
    TAllocator: Allocator,
{
    fn extend<I: IntoIterator<Item = (TKey, TValue)>>(&mut self, entries: I) {
        let entries = entries.into_iter();
        // Keys may repeat, so if there already are any, then assume that half of
        // the new ones do.
        let expected = entries.size_hint().0;
        let expected = if self.is_empty() {
            expected
        } else {
            expected.div_ceil(2)
        };
        // It is only an optimization, and the hint may be wrong.
        let _ = Length::try_from(expected).map(|expected| self.try_reserve(expected));
        for (key, value) in entries {
            self.insert(key, value);
        }
    }
}

/// Panics if there is no room for a new entry.
impl<TKey, TValue, THasher, TAllocator> FromIterator<(TKey, TValue)> for FlatHashMap<TKey, TValue, THasher, TAllocator>
where
    TKey: Hash + Eq,
    THasher: BuildHasher + Default,
    TAllocator: Allocator + Default,
{
    fn from_iter<I: IntoIterator<Item = (TKey, TValue)>>(entries: I) -> Self {
        let mut map = Self::default();
        map.extend(entries);
        map
    }
}

/// An iterator over entries of a [`FlatHashMap`].
#[must_use]
pub struct Iter<'a, TKey, TValue> {
    inner: RawIter<KVP<TKey, TValue>>,
    marker: PhantomData<&'a KVP<TKey, TValue>>,
}

/// An iterator over entries of a [`FlatHashMap`], with mutable values.
#[must_use]
pub struct IterMut<'a, TKey, TValue> {
    inner: RawIter<KVP<TKey, TValue>>,
    marker: PhantomData<&'a mut KVP<TKey, TValue>>,
}

/// An iterator that moves entries out of a [`FlatHashMap`].
#[must_use]
pub struct IntoIter<TKey, TValue, TAllocator: Allocator> {
    inner: RawIter<KVP<TKey, TValue>>,
    table: RawTable<KVP<TKey, TValue>>,
    allocator: TAllocator,
}

// SAFETY: these are equivalent to, respectively, a shared reference, a mutable
// reference, and the map itself.
unsafe impl<TKey: Sync, TValue: Sync> Send for Iter<'_, TKey, TValue> {}
unsafe impl<TKey: Sync, TValue: Sync> Sync for Iter<'_, TKey, TValue> {}
unsafe impl<TKey: Send, TValue: Send> Send for IterMut<'_, TKey, TValue> {}
unsafe impl<TKey: Sync, TValue: Sync> Sync for IterMut<'_, TKey, TValue> {}
unsafe impl<TKey: Send, TValue: Send, TAllocator: Allocator + Send> Send for IntoIter<TKey, TValue, TAllocator> {}
unsafe impl<TKey: Sync, TValue: Sync, TAllocator: Allocator + Sync> Sync for IntoIter<TKey, TValue, TAllocator> {}

impl<TKey, TValue> Clone for Iter<'_, TKey, TValue> {
    #[inline]
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
            marker: PhantomData,
        }
    }
}

impl<'a, TKey, TValue> Iterator for Iter<'a, TKey, TValue> {
    type Item = KVP<&'a TKey, &'a TValue>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        let KVP { key, value } = unsafe { self.inner.next()?.as_ref() };
        Some(KVP { key, value })
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.inner.size_hint()
    }
}

impl<'a, TKey, TValue> Iterator for IterMut<'a, TKey, TValue> {
    type Item = KVP<&'a TKey, &'a mut TValue>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        let KVP { key, value } = unsafe { self.inner.next()?.as_mut() };
        Some(KVP { key, value })
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.inner.size_hint()
    }
}

impl<TKey, TValue, TAllocator: Allocator> Iterator for IntoIter<TKey, TValue, TAllocator> {
    type Item = KVP<TKey, TValue>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        self.inner.next().map(|item| unsafe { item.read() })
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.inner.size_hint()
    }
}

impl<TKey, TValue> ExactSizeIterator for Iter<'_, TKey, TValue> {}
impl<TKey, TValue> ExactSizeIterator for IterMut<'_, TKey, TValue> {}
impl<TKey, TValue, TAllocator: Allocator> ExactSizeIterator for IntoIter<TKey, TValue, TAllocator> {}

impl<TKey, TValue> FusedIterator for Iter<'_, TKey, TValue> {}
impl<TKey, TValue> FusedIterator for IterMut<'_, TKey, TValue> {}
impl<TKey, TValue, TAllocator: Allocator> FusedIterator for IntoIter<TKey, TValue, TAllocator> {}

impl<TKey, TValue, TAllocator: Allocator> Drop for IntoIter<TKey, TValue, TAllocator> {
    #[inline]
    fn drop(&mut self) {
        unsafe { self.table.destroy(self.inner.clone(), &self.allocator) };
    }
}

impl<'a, TKey, TValue, THasher: BuildHasher, TAllocator: Allocator> IntoIterator
    for &'a FlatHashMap<TKey, TValue, THasher, TAllocator>
{
    type Item = KVP<&'a TKey, &'a TValue>;
    type IntoIter = Iter<'a, TKey, TValue>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<'a, TKey, TValue, THasher: BuildHasher, TAllocator: Allocator> IntoIterator
    for &'a mut FlatHashMap<TKey, TValue, THasher, TAllocator>
{
    type Item = KVP<&'a TKey, &'a mut TValue>;
    type IntoIter = IterMut<'a, TKey, TValue>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

impl<TKey, TValue, THasher: BuildHasher, TAllocator: Allocator> IntoIterator
    for FlatHashMap<TKey, TValue, THasher, TAllocator>
{
    type Item = KVP<TKey, TValue>;
    type IntoIter = IntoIter<TKey, TValue, TAllocator>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        let mut map = ManuallyDrop::new(self);
        unsafe {
            let iter = IntoIter {
                inner: map.table.iter(),
                table: ptr::read(&raw const map.table),
                allocator: ptr::read(&raw const map.allocator),
            };
            // Everything else is moved out.
            (&raw mut map.hasher).drop_in_place();
            iter
        }
    }
}

/// Panics because of an allocation error.
#[cold]
#[inline(never)]
fn allocation_failed(error: AllocationError) -> ! {
    panic!("failed to allocate memory for a hash map: {error}");
}
