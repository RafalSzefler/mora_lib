//! The [`HashMap`] trait: the common functionality of hash maps.

use core::{borrow::Borrow, hash::Hash};

use crate::primitives::{KVP, Length};

use super::InsertError;

/// A collection of key-value pairs with unique keys, that are looked up by
/// their hashes.
///
/// It says nothing about where the entries are stored, nor how the keys are
/// hashed. In particular it doesn't distinguish reasons for which there is no
/// room for an entry.
///
/// Keys can be looked up by any borrowed form of them, e.g. `String` keys by
/// `&str`. As [`Borrow`] requires, the borrowed form has to hash and compare
/// the same way the key does.
///
/// Unlike [`Array`](crate::arrays::Array), this trait is not dyn-compatible.
///
/// # Examples
///
/// ```
/// use mora_lib::hash_map::HashMap;
///
/// fn count<'a>(map: &mut impl HashMap<Key = &'a str, Value = u32>, words: &[&'a str]) {
///     for word in words {
///         *map.get_or_insert_with(word, || 0) += 1;
///     }
/// }
/// ```
pub trait HashMap {
    /// The type of keys.
    type Key: Hash + Eq;

    /// The type of values.
    type Value;

    /// Returns the number of entries.
    fn len(&self) -> Length;

    /// Returns the number of entries that fit without growing. It is never
    /// less than [`HashMap::len`].
    fn capacity(&self) -> Length;

    /// Returns the stored key equal to `key` together with its value, or `None`
    /// if there is no such key.
    fn get_entry<Q>(&self, key: &Q) -> Option<KVP<&Self::Key, &Self::Value>>
    where
        Self::Key: Borrow<Q>,
        Q: Hash + Eq + ?Sized;

    /// Returns a mutable reference to the value of `key`, or `None` if there is
    /// no such key.
    fn get_mut<Q>(&mut self, key: &Q) -> Option<&mut Self::Value>
    where
        Self::Key: Borrow<Q>,
        Q: Hash + Eq + ?Sized;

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
        Q: Hash + Eq + ?Sized;

    /// Drops all entries for which `keep` returns `false`. The entries are
    /// visited in an unspecified order.
    fn retain(&mut self, keep: impl FnMut(&Self::Key, &mut Self::Value) -> bool);

    /// Returns an iterator over all entries, in an unspecified order.
    fn iter(&self) -> impl ExactSizeIterator<Item = KVP<&Self::Key, &Self::Value>>;

    /// Returns an iterator over all entries, with mutable values, in an
    /// unspecified order.
    fn iter_mut(&mut self) -> impl ExactSizeIterator<Item = KVP<&Self::Key, &mut Self::Value>>;

    /// Returns the value of `key`, or `None` if there is no such key.
    #[inline]
    fn get<Q>(&self, key: &Q) -> Option<&Self::Value>
    where
        Self::Key: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.get_entry(key).map(|entry| entry.value)
    }

    /// Returns `true` if `key` is present.
    #[inline]
    fn contains_key<Q>(&self, key: &Q) -> bool
    where
        Self::Key: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.get_entry(key).is_some()
    }

    /// Sets the value of `key`, and returns the previous one, or `None` if
    /// there was no such key.
    ///
    /// # Panics
    ///
    /// Panics if there is no room for a new entry. See [`HashMap::try_insert`]
    /// for the version that doesn't.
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
    /// [`HashMap::try_get_or_insert_with`] for the version that doesn't.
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
        Q: Hash + Eq + ?Sized,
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
    panic!("tried to insert into a hash map without room for another entry.");
}
