//! Implementation of [`HashMap`] for the map from the standard library.

use core::{
    borrow::Borrow,
    hash::{BuildHasher, Hash},
    mem,
};
use std::collections::HashMap as StdHashMap;

use crate::primitives::{KVP, Length};

use super::{HashMap, InsertError};

/// Returns `true` if a new entry fits without growing.
#[inline]
fn has_room<TKey, TValue, THasher>(map: &StdHashMap<TKey, TValue, THasher>) -> bool {
    map.len() < map.capacity().min(Length::MAX.into_usize())
}

/// Makes room for a new entry. Returns `false` if that is not possible.
#[cold]
#[inline(never)]
fn grow<TKey, TValue, THasher>(map: &mut StdHashMap<TKey, TValue, THasher>) -> bool
where
    TKey: Hash + Eq,
    THasher: BuildHasher,
{
    map.len() < Length::MAX.into_usize() && map.try_reserve(1).is_ok()
}

/// Never grows past [`Length::MAX`] entries: inserting fails then, just like it
/// does when an allocation fails.
///
/// Inherent methods take precedence over the ones defined by [`HashMap`], and so
/// e.g. `len()` returns `usize` unless it is called through the trait.
impl<TKey, TValue, THasher> HashMap for StdHashMap<TKey, TValue, THasher>
where
    TKey: Hash + Eq,
    THasher: BuildHasher,
{
    type Key = TKey;
    type Value = TValue;

    /// Returns the number of entries.
    ///
    /// # Panics
    ///
    /// Panics if there are more than [`Length::MAX`] entries, which is possible
    /// only if they were not inserted through [`HashMap`].
    #[inline]
    fn len(&self) -> Length {
        Length::try_from(self.len()).expect("the hash map has more than `Length::MAX` entries")
    }

    /// Returns the number of entries that fit without growing, but not more
    /// than [`Length::MAX`].
    #[inline]
    fn capacity(&self) -> Length {
        Length::try_from(self.capacity()).unwrap_or(Length::MAX)
    }

    #[inline]
    fn get_entry<Q>(&self, key: &Q) -> Option<KVP<&TKey, &TValue>>
    where
        TKey: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.get_key_value(key).map(KVP::pack)
    }

    #[inline]
    fn get_mut<Q>(&mut self, key: &Q) -> Option<&mut TValue>
    where
        TKey: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.get_mut(key)
    }

    #[inline]
    fn try_insert(&mut self, key: TKey, value: TValue) -> Result<Option<TValue>, InsertError<KVP<TKey, TValue>>> {
        if !has_room(self) {
            // `StdHashMap::insert` allocates before looking the key up, and so
            // it can't be used to replace a value without room for a new entry.
            if let Some(previous) = self.get_mut(&key) {
                return Ok(Some(mem::replace(previous, value)));
            }
            if !grow(self) {
                return Err(InsertError {
                    value: KVP { key, value },
                });
            }
        }
        Ok(self.insert(key, value))
    }

    #[inline]
    fn try_get_or_insert_with(
        &mut self,
        key: TKey,
        make: impl FnOnce() -> TValue,
    ) -> Result<&mut TValue, InsertError<TKey>> {
        if !has_room(self) && !self.contains_key(&key) && !grow(self) {
            return Err(InsertError { value: key });
        }
        Ok(self.entry(key).or_insert_with(make))
    }

    #[inline]
    fn remove_entry<Q>(&mut self, key: &Q) -> Option<KVP<TKey, TValue>>
    where
        TKey: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.remove_entry(key).map(KVP::pack)
    }

    #[inline]
    fn retain(&mut self, keep: impl FnMut(&TKey, &mut TValue) -> bool) {
        self.retain(keep);
    }

    #[inline]
    fn iter(&self) -> impl ExactSizeIterator<Item = KVP<&TKey, &TValue>> {
        self.iter().map(KVP::pack)
    }

    #[inline]
    fn iter_mut(&mut self) -> impl ExactSizeIterator<Item = KVP<&TKey, &mut TValue>> {
        self.iter_mut().map(KVP::pack)
    }

    #[inline]
    fn clear(&mut self) {
        self.clear();
    }
}
