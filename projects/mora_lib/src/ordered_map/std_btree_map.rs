//! Implementation of [`OrderedMap`] for the map from the standard library.

use core::{borrow::Borrow, mem, ops::RangeBounds};
use std::collections::BTreeMap as StdBTreeMap;

use crate::primitives::{KVP, Length};

use super::{InsertError, OrderedMap};

/// Returns `true` if there can be one more entry.
#[inline]
fn has_room<TKey, TValue>(map: &StdBTreeMap<TKey, TValue>) -> bool {
    map.len() < Length::MAX.into_usize()
}

/// Never grows past [`Length::MAX`] entries: inserting fails then. Unlike in
/// other implementations, a failed allocation is not reported as an error, but
/// handled by the standard library, which aborts by default.
///
/// Inherent methods take precedence over the ones defined by [`OrderedMap`], and
/// so e.g. `len()` returns `usize` unless it is called through the trait.
impl<TKey: Ord, TValue> OrderedMap for StdBTreeMap<TKey, TValue> {
    type Key = TKey;
    type Value = TValue;

    /// Returns the number of entries.
    ///
    /// # Panics
    ///
    /// Panics if there are more than [`Length::MAX`] entries, which is possible
    /// only if they were not inserted through [`OrderedMap`].
    #[inline]
    fn len(&self) -> Length {
        Length::try_from(self.len()).expect("the ordered map has more than `Length::MAX` entries")
    }

    #[inline]
    fn get_entry<Q>(&self, key: &Q) -> Option<KVP<&TKey, &TValue>>
    where
        TKey: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        self.get_key_value(key).map(KVP::pack)
    }

    #[inline]
    fn get_mut<Q>(&mut self, key: &Q) -> Option<&mut TValue>
    where
        TKey: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        self.get_mut(key)
    }

    #[inline]
    fn try_insert(&mut self, key: TKey, value: TValue) -> Result<Option<TValue>, InsertError<KVP<TKey, TValue>>> {
        if !has_room(self) {
            return match self.get_mut(&key) {
                Some(previous) => Ok(Some(mem::replace(previous, value))),
                None => Err(InsertError {
                    value: KVP { key, value },
                }),
            };
        }
        Ok(self.insert(key, value))
    }

    #[inline]
    fn try_get_or_insert_with(
        &mut self,
        key: TKey,
        make: impl FnOnce() -> TValue,
    ) -> Result<&mut TValue, InsertError<TKey>> {
        if !has_room(self) && !self.contains_key(&key) {
            return Err(InsertError { value: key });
        }
        Ok(self.entry(key).or_insert_with(make))
    }

    #[inline]
    fn remove_entry<Q>(&mut self, key: &Q) -> Option<KVP<TKey, TValue>>
    where
        TKey: Borrow<Q>,
        Q: Ord + ?Sized,
    {
        self.remove_entry(key).map(KVP::pack)
    }

    #[inline]
    fn pop_first(&mut self) -> Option<KVP<TKey, TValue>> {
        self.pop_first().map(KVP::pack)
    }

    #[inline]
    fn pop_last(&mut self) -> Option<KVP<TKey, TValue>> {
        self.pop_last().map(KVP::pack)
    }

    #[inline]
    fn retain(&mut self, keep: impl FnMut(&TKey, &mut TValue) -> bool) {
        self.retain(keep);
    }

    #[inline]
    fn iter(&self) -> impl DoubleEndedIterator<Item = KVP<&TKey, &TValue>> + ExactSizeIterator {
        self.iter().map(KVP::pack)
    }

    #[inline]
    fn iter_mut(&mut self) -> impl DoubleEndedIterator<Item = KVP<&TKey, &mut TValue>> + ExactSizeIterator {
        self.iter_mut().map(KVP::pack)
    }

    #[inline]
    fn range<Q, TRange>(&self, range: TRange) -> impl DoubleEndedIterator<Item = KVP<&TKey, &TValue>>
    where
        TKey: Borrow<Q>,
        Q: Ord + ?Sized,
        TRange: RangeBounds<Q>,
    {
        self.range(range).map(KVP::pack)
    }

    #[inline]
    fn range_mut<Q, TRange>(&mut self, range: TRange) -> impl DoubleEndedIterator<Item = KVP<&TKey, &mut TValue>>
    where
        TKey: Borrow<Q>,
        Q: Ord + ?Sized,
        TRange: RangeBounds<Q>,
    {
        self.range_mut(range).map(KVP::pack)
    }

    #[inline]
    fn first(&self) -> Option<KVP<&TKey, &TValue>> {
        self.first_key_value().map(KVP::pack)
    }

    #[inline]
    fn last(&self) -> Option<KVP<&TKey, &TValue>> {
        self.last_key_value().map(KVP::pack)
    }

    #[inline]
    fn clear(&mut self) {
        self.clear();
    }
}
