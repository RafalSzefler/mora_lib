//! The [`OrderedMap`] trait: the common functionality of ordered maps.

use core::{borrow::Borrow, ops::RangeBounds};

use crate::primitives::{KVP, Length};

use super::InsertError;

/// A collection of key-value pairs with unique keys, that are kept in the
/// ascending order of their keys.
///
/// It says nothing about where the entries are stored, nor how they are looked
/// up. In particular it doesn't distinguish reasons for which there is no room
/// for an entry.
///
/// Keys can be looked up by any borrowed form of them, e.g. `String` keys by
/// `&str`. As [`Borrow`] requires, the borrowed form has to compare the same way
/// the key does.
///
/// Unlike [`Array`](crate::arrays::Array), this trait is not dyn-compatible.
///
/// # Examples
///
/// ```
/// use mora_lib::ordered_map::OrderedMap;
///
/// /// Returns the value of the greatest key that is not greater than `key`.
/// fn floor<TMap: OrderedMap<Key = u32>>(map: &TMap, key: u32) -> Option<&TMap::Value> {
///     map.range(..=key).next_back().map(|entry| entry.value)
/// }
/// ```
pub trait OrderedMap {
    /// The type of keys.
    type Key: Ord;

    /// The type of values.
    type Value;

    /// Returns the number of entries.
    fn len(&self) -> Length;

    /// Returns the stored key equal to `key` together with its value, or `None`
    /// if there is no such key.
    fn get_entry<Q>(&self, key: &Q) -> Option<KVP<&Self::Key, &Self::Value>>
    where
        Self::Key: Borrow<Q>,
        Q: Ord + ?Sized;

    /// Returns a mutable reference to the value of `key`, or `None` if there is
    /// no such key.
    fn get_mut<Q>(&mut self, key: &Q) -> Option<&mut Self::Value>
    where
        Self::Key: Borrow<Q>,
        Q: Ord + ?Sized;

    /// Sets the value of `key`, and returns the previous one, or `None` if
    /// there was no such key.
    ///
    /// If the key is already present, then the stored one is kept, and `key` is
    /// dropped. This never fails, even if there is no room for another entry.
    ///
    /// # Errors
    ///
    /// Returns [`InsertError`] with `key` and `value` inside if there is no room
    /// for a new entry, and none can be made. The map is not modified then.
    #[allow(clippy::type_complexity)]
    fn try_insert(
        &mut self,
        key: Self::Key,
        value: Self::Value,
    ) -> Result<Option<Self::Value>, InsertError<KVP<Self::Key, Self::Value>>>;

    /// Returns a mutable reference to the value of `key`, inserting the result
    /// of `make` first if there is no such key.
    ///
    /// # Errors
    ///
    /// Returns [`InsertError`] with `key` inside if there is no room for a new
    /// entry, and none can be made. `make` is not called, and the map is not
    /// modified then.
    fn try_get_or_insert_with(
        &mut self,
        key: Self::Key,
        make: impl FnOnce() -> Self::Value,
    ) -> Result<&mut Self::Value, InsertError<Self::Key>>;

    /// Removes `key` and returns the stored key together with its value, or
    /// `None` if there is no such key.
    fn remove_entry<Q>(&mut self, key: &Q) -> Option<KVP<Self::Key, Self::Value>>
    where
        Self::Key: Borrow<Q>,
        Q: Ord + ?Sized;

    /// Removes the entry with the least key and returns it, or `None` if there
    /// are no entries.
    fn pop_first(&mut self) -> Option<KVP<Self::Key, Self::Value>>;

    /// Removes the entry with the greatest key and returns it, or `None` if
    /// there are no entries.
    fn pop_last(&mut self) -> Option<KVP<Self::Key, Self::Value>>;

    /// Drops all entries for which `keep` returns `false`. The entries are
    /// visited in the ascending order of keys.
    fn retain(&mut self, keep: impl FnMut(&Self::Key, &mut Self::Value) -> bool);

    /// Returns an iterator over all entries, in the ascending order of keys.
    fn iter(&self) -> impl DoubleEndedIterator<Item = KVP<&Self::Key, &Self::Value>> + ExactSizeIterator;

    /// Returns an iterator over all entries, with mutable values, in the
    /// ascending order of keys.
    fn iter_mut(&mut self) -> impl DoubleEndedIterator<Item = KVP<&Self::Key, &mut Self::Value>> + ExactSizeIterator;

    /// Returns an iterator over entries with keys inside of `range`, in the
    /// ascending order of keys.
    ///
    /// # Panics
    ///
    /// Panics if the start of `range` is greater than its end, or if they are
    /// equal and both excluded.
    fn range<Q, TRange>(&self, range: TRange) -> impl DoubleEndedIterator<Item = KVP<&Self::Key, &Self::Value>>
    where
        Self::Key: Borrow<Q>,
        Q: Ord + ?Sized,
        TRange: RangeBounds<Q>;

    /// Returns an iterator over entries with keys inside of `range`, with
    /// mutable values, in the ascending order of keys.
    ///
    /// # Panics
    ///
    /// Panics if the start of `range` is greater than its end, or if they are
    /// equal and both excluded.
    fn range_mut<Q, TRange>(
        &mut self,
        range: TRange,
    ) -> impl DoubleEndedIterator<Item = KVP<&Self::Key, &mut Self::Value>>
    where
        Self::Key: Borrow<Q>,
        Q: Ord + ?Sized,
        TRange: RangeBounds<Q>;

    /// Returns the entry with the least key, or `None` if there are no entries.
    ///
    /// By default it takes the first item of [`OrderedMap::iter`].
    /// Implementations should override it if they can do better.
    #[inline]
    fn first(&self) -> Option<KVP<&Self::Key, &Self::Value>> {
        self.iter().next()
    }

    /// Returns the entry with the greatest key, or `None` if there are no
    /// entries.
    ///
    /// By default it takes the last item of [`OrderedMap::iter`].
    /// Implementations should override it if they can do better.
    #[inline]
    fn last(&self) -> Option<KVP<&Self::Key, &Self::Value>> {
        self.iter().next_back()
    }

    /// Returns the value of `key`, or `None` if there is no such key.
    #[inline]
    fn get<Q>(&self, key: &Q) -> Option<&Self::Value>
    where
        Self::Key: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        self.get_entry(key).map(|entry| entry.value)
    }

    /// Returns `true` if `key` is present.
    #[inline]
    fn contains_key<Q>(&self, key: &Q) -> bool
    where
        Self::Key: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        self.get_entry(key).is_some()
    }

    /// Sets the value of `key`, and returns the previous one, or `None` if
    /// there was no such key.
    ///
    /// # Panics
    ///
    /// Panics if there is no room for a new entry. See
    /// [`OrderedMap::try_insert`] for the version that doesn't.
    #[inline]
    fn insert(&mut self, key: Self::Key, value: Self::Value) -> Option<Self::Value> {
        match self.try_insert(key, value) {
            Ok(previous) => previous,
            Err(_) => insert_failed(),
        }
    }

    /// Returns a mutable reference to the value of `key`, inserting the result
    /// of `make` first if there is no such key.
    ///
    /// # Panics
    ///
    /// Panics if there is no room for a new entry. See
    /// [`OrderedMap::try_get_or_insert_with`] for the version that doesn't.
    #[inline]
    fn get_or_insert_with(&mut self, key: Self::Key, make: impl FnOnce() -> Self::Value) -> &mut Self::Value {
        match self.try_get_or_insert_with(key, make) {
            Ok(value) => value,
            Err(_) => insert_failed(),
        }
    }

    /// Removes `key` and returns its value, or `None` if there is no such key.
    #[inline]
    fn remove<Q>(&mut self, key: &Q) -> Option<Self::Value>
    where
        Self::Key: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        self.remove_entry(key).map(|entry| entry.value)
    }

    /// Drops all entries.
    ///
    /// By default it visits them one by one. Implementations should override it
    /// if they can do better.
    #[inline]
    fn clear(&mut self) {
        self.retain(|_, _| false);
    }

    /// Returns `true` if there are no entries.
    #[inline]
    fn is_empty(&self) -> bool {
        self.len() == Length::ZERO
    }
}

/// Panics because there is no room for another entry.
#[cold]
#[inline(never)]
fn insert_failed() -> ! {
    panic!("tried to insert into an ordered map without room for another entry.");
}
