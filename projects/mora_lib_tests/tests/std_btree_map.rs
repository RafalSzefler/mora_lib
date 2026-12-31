#![deny(warnings)]
#![warn(clippy::all, clippy::pedantic)]
#![cfg(feature = "std")]

use std::{
    collections::BTreeMap as StdBTreeMap,
    ops::Bound,
    panic::{AssertUnwindSafe, catch_unwind},
    rc::Rc,
};

use mora_lib::{
    ordered_map::{BTreeMap, OrderedMap},
    primitives::{KVP, Length},
};

fn length(value: u32) -> Length {
    Length::new(value).unwrap()
}

/// Tests every implementation of [`OrderedMap`] the same way.
macro_rules! test_map {
    ( $name: ident, $map: ident ) => {
        mod $name {
            use super::*;

            /// Hides the concrete type, so that inherent methods are not used by
            /// accident.
            fn empty<TKey: Ord, TValue>() -> impl OrderedMap<Key = TKey, Value = TValue> {
                $map::new()
            }

            fn filled(keys: impl IntoIterator<Item = u32>) -> impl OrderedMap<Key = u32, Value = u32> {
                let mut map = empty();
                for key in keys {
                    map.insert(key, key * 10);
                }
                map
            }

            #[test]
            fn inserts_and_looks_up() {
                let mut map = empty::<String, u32>();
                assert!(map.is_empty());

                assert_eq!(map.try_insert("a".to_owned(), 1), Ok(None));
                assert_eq!(map.insert("b".to_owned(), 2), None);
                assert_eq!(map.insert("a".to_owned(), 3), Some(1));

                assert_eq!(map.len(), length(2));
                assert_eq!(map.get("a"), Some(&3));
                assert_eq!(map.get("c"), None);
                assert!(map.contains_key("b"));
                assert!(!map.contains_key("c"));
                assert_eq!(map.get_entry("b").map(KVP::unpack), Some((&"b".to_owned(), &2)));

                *map.get_mut("b").unwrap() = 5;
                assert_eq!(map.get("b"), Some(&5));
                assert_eq!(map.get_mut("c"), None);
            }

            #[test]
            fn replacing_keeps_the_stored_key() {
                let mut map = empty::<Rc<u32>, u32>();
                let first = Rc::new(0);
                map.insert(first.clone(), 0);
                assert_eq!(map.insert(Rc::new(0), 7), Some(0));
                assert_eq!(*map.get_or_insert_with(Rc::new(0), || unreachable!()), 7);
                assert!(Rc::ptr_eq(map.get_entry(&0).unwrap().key, &first));
            }

            #[test]
            fn get_or_insert_with_inserts_only_missing_keys() {
                let mut map = empty::<&str, u32>();
                for word in ["a", "b", "a"] {
                    *map.get_or_insert_with(word, || 0) += 1;
                }
                assert_eq!(map.get("a"), Some(&2));
                assert_eq!(map.get("b"), Some(&1));
                assert_eq!(map.try_get_or_insert_with("a", || unreachable!()), Ok(&mut 2));
            }

            #[test]
            fn removes() {
                let mut map = filled(0..5);
                assert_eq!(map.remove(&2), Some(20));
                assert_eq!(map.remove(&2), None);
                assert_eq!(map.remove_entry(&3).map(KVP::unpack), Some((3, 30)));
                assert_eq!(map.remove_entry(&3), None);
                assert_eq!(map.pop_first().map(KVP::unpack), Some((0, 0)));
                assert_eq!(map.pop_last().map(KVP::unpack), Some((4, 40)));
                assert_eq!(map.pop_last().map(KVP::unpack), Some((1, 10)));
                assert_eq!(map.pop_first(), None);
                assert_eq!(map.pop_last(), None);
                assert!(map.is_empty());
            }

            #[test]
            fn iterates_in_order() {
                let mut map = filled((0..50).rev());
                for entry in map.iter_mut() {
                    *entry.value += 1;
                }
                assert_eq!(map.iter().len(), 50);
                let expected = (0..50).map(|key| (key, key * 10 + 1));
                assert!(
                    map.iter()
                        .map(|entry| (*entry.key, *entry.value))
                        .eq(expected.clone())
                );
                assert!(
                    map.iter()
                        .rev()
                        .map(|entry| (*entry.key, *entry.value))
                        .eq(expected.rev())
                );
                assert_eq!(map.first().map(KVP::unpack), Some((&0, &1)));
                assert_eq!(map.last().map(KVP::unpack), Some((&49, &491)));
            }

            #[test]
            fn returns_ranges() {
                let mut map = filled(0..50);
                for entry in map.range_mut(10..=20) {
                    *entry.value = 0;
                }
                assert_eq!(map.iter().filter(|entry| *entry.value == 0).count(), 12);
                let range = (Bound::Excluded(9), Bound::Excluded(13));
                assert!(map.range(range).map(|entry| *entry.key).eq(10..13));
                assert!(map.range(45..).rev().map(|entry| *entry.key).eq((45..50).rev()));
                assert_eq!(map.range(60..).count(), 0);

                let invalid = (Bound::Excluded(5), Bound::Excluded(5));
                assert!(catch_unwind(AssertUnwindSafe(|| map.range(invalid).count())).is_err());
            }

            #[test]
            fn retains_and_clears() {
                let mut map = filled(0..50);
                let mut visited = Vec::new();
                map.retain(|key, value| {
                    visited.push(*key);
                    *value += 1;
                    key % 2 == 0
                });
                assert!(visited.into_iter().eq(0..50));
                assert_eq!(map.len(), length(25));
                assert_eq!(map.get(&4), Some(&41));
                assert_eq!(map.get(&3), None);

                map.clear();
                assert!(map.is_empty());
                assert_eq!(map.first(), None);
                assert_eq!(map.last(), None);
            }
        }
    };
}

test_map!(std_btree_map, StdBTreeMap);
test_map!(btree_map, BTreeMap);
