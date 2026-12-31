#![cfg(feature = "std")]

use std::{collections::HashMap as StdHashMap, rc::Rc};

use mora_lib::{
    hash_map::{FlatHashMap, HashMap},
    primitives::{KVP, Length},
};

fn length(value: u32) -> Length {
    Length::new(value).unwrap()
}

/// Tests every implementation of [`HashMap`] the same way.
macro_rules! test_map {
    ( $name: ident, $map: ident ) => {
        mod $name {
            use super::*;

            /// Hides the concrete type, so that inherent methods are not used by
            /// accident.
            fn empty<TKey: std::hash::Hash + Eq, TValue>() -> impl HashMap<Key = TKey, Value = TValue> {
                $map::new()
            }

            #[test]
            fn inserts_and_looks_up() {
                let mut map = empty::<String, u32>();
                assert!(map.is_empty());
                assert_eq!(map.capacity(), Length::ZERO);

                assert_eq!(map.try_insert("a".to_owned(), 1), Ok(None));
                assert_eq!(map.insert("b".to_owned(), 2), None);
                assert_eq!(map.insert("a".to_owned(), 3), Some(1));

                assert_eq!(map.len(), length(2));
                assert!(map.capacity() >= map.len());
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
            fn replacing_keeps_the_stored_key_and_does_not_grow() {
                let mut map = empty::<Rc<u32>, u32>();
                let first = Rc::new(0);
                map.insert(first.clone(), 0);
                let mut next = 1;
                while map.len() < map.capacity() {
                    map.insert(Rc::new(next), 0);
                    next += 1;
                }

                let capacity = map.capacity();
                assert_eq!(map.insert(Rc::new(0), 7), Some(0));
                assert_eq!(*map.get_or_insert_with(Rc::new(0), || unreachable!()), 7);
                assert_eq!(map.capacity(), capacity);
                assert!(Rc::ptr_eq(map.get_entry(&0).unwrap().key, &first));

                // A new key does grow it.
                map.insert(Rc::new(next), 0);
                assert!(map.capacity() > capacity);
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
                let mut map = empty::<String, u32>();
                map.insert("a".to_owned(), 1);
                map.insert("b".to_owned(), 2);

                assert_eq!(map.remove("a"), Some(1));
                assert_eq!(map.remove("a"), None);
                assert_eq!(map.remove_entry("b").map(KVP::unpack), Some(("b".to_owned(), 2)));
                assert_eq!(map.remove_entry("b"), None);
                assert!(map.is_empty());
            }

            #[test]
            fn iterates_retains_and_clears() {
                let mut map = empty::<u32, u32>();
                for key in 0..10 {
                    map.insert(key, key);
                }

                for entry in map.iter_mut() {
                    *entry.value *= 2;
                }
                assert_eq!(map.iter().len(), 10);
                let mut entries: Vec<_> = map.iter().map(|entry| (*entry.key, *entry.value)).collect();
                entries.sort_unstable();
                assert_eq!(entries, (0..10).map(|key| (key, key * 2)).collect::<Vec<_>>());

                map.retain(|key, value| {
                    *value += 1;
                    key % 2 == 0
                });
                assert_eq!(map.len(), length(5));
                assert_eq!(map.get(&4), Some(&9));
                assert_eq!(map.get(&3), None);

                let capacity = map.capacity();
                map.clear();
                assert!(map.is_empty());
                assert!(map.capacity() >= capacity);
            }
        }
    };
}

test_map!(std_hashmap, StdHashMap);
test_map!(flat_hashmap, FlatHashMap);
