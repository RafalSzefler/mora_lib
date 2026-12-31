#![deny(warnings)]
#![warn(clippy::all, clippy::pedantic)]
#![allow(non_upper_case_globals)]

use std::{
    alloc::{AllocError, Allocator, Global, Layout},
    cell::{Cell, RefCell},
    cmp::Ordering,
    collections::{BTreeMap as StdBTreeMap, HashMap as StdHashMap},
    hash::BuildHasher,
    mem::size_of,
    ops::Bound,
    panic::{AssertUnwindSafe, catch_unwind},
    ptr::NonNull,
    rc::Rc,
};

use mora_lib::{
    hashers::BuildMixHasher,
    hidden::is_stable_repr,
    ordered_map::{BTreeMap, OrderedMap},
    primitives::{KVP, Length},
};

/// Runs the given generic test for various sizes of nodes.
macro_rules! for_node_sizes {
    ( $( $test: ident ),+ $(,)? ) => {
        $(
            #[test]
            fn $test() {
                generic::$test::<2>();
                generic::$test::<3>();
                generic::$test::<4>();
                generic::$test::<11>();
                generic::$test::<64>();
            }
        )+
    };
}

for_node_sizes!(
    behaves_like_std,
    ranges_are_the_same_as_in_std,
    iterates_from_both_ends,
    failed_allocations_do_not_modify_the_map,
    panics_do_not_leak,
    into_iter_drops_the_rest,
);

type Map<TKey, TValue, const TNodeSize: usize> = BTreeMap<TKey, TValue, TNodeSize, TestAllocator>;

/// Fails on demand, and checks that everything is deallocated, with the right
/// layout.
#[derive(Clone, Default)]
struct TestAllocator {
    live: Rc<RefCell<StdHashMap<usize, Layout>>>,
    /// The number of allocations until they start to fail.
    left: Rc<Cell<Option<u32>>>,
}

unsafe impl Allocator for TestAllocator {
    fn allocate(&self, layout: Layout) -> Result<NonNull<[u8]>, AllocError> {
        if let Some(left) = self.left.get() {
            self.left.set(Some(left.checked_sub(1).ok_or(AllocError)?));
        }
        let buffer = Global.allocate(layout)?;
        self.live.borrow_mut().insert(buffer.cast::<u8>().addr().get(), layout);
        Ok(buffer)
    }

    unsafe fn deallocate(&self, buffer: NonNull<u8>, layout: Layout) {
        assert_eq!(self.live.borrow_mut().remove(&buffer.addr().get()), Some(layout));
        unsafe { Global.deallocate(buffer, layout) };
    }
}

impl TestAllocator {
    fn live(&self) -> usize {
        self.live.borrow().len()
    }
}

/// An item that counts its live instances, and panics on demand.
struct Tracked {
    id: u32,
    state: Rc<State>,
}

#[derive(Default)]
struct State {
    live: Cell<usize>,
    /// The number of calls to compare, clone and drop until one of them panics.
    fuse: Cell<Option<u32>>,
}

impl State {
    fn burn(&self) {
        if let Some(left) = self.fuse.get() {
            self.fuse.set(left.checked_sub(1));
            assert!(left != 0, "burnt");
        }
    }

    fn item(self: &Rc<Self>, id: u32) -> Tracked {
        self.live.set(self.live.get() + 1);
        Tracked {
            id,
            state: self.clone(),
        }
    }
}

impl Drop for Tracked {
    fn drop(&mut self) {
        self.state.live.set(self.state.live.get() - 1);
        if !std::thread::panicking() {
            self.state.burn();
        }
    }
}

impl Clone for Tracked {
    fn clone(&self) -> Self {
        self.state.burn();
        self.state.item(self.id)
    }
}

impl PartialEq for Tracked {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for Tracked {}

impl PartialOrd for Tracked {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Tracked {
    fn cmp(&self, other: &Self) -> Ordering {
        self.state.burn();
        self.id.cmp(&other.id)
    }
}

/// A sequence of pseudorandom numbers.
struct Random(u64);

impl Random {
    /// Returns a number less than `limit`.
    fn below(&mut self, limit: u32) -> u32 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mixed = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        u32::try_from((mixed ^ (mixed >> 29)) >> 32).unwrap() % limit
    }
}

/// Miri is too slow for the full size.
const fn scaled(count: u32) -> u32 {
    if cfg!(miri) { count.div_ceil(20) } else { count }
}

fn assert_same<const TNodeSize: usize>(map: &Map<u32, String, TNodeSize>, expected: &StdBTreeMap<u32, String>) {
    assert_eq!(map.len().into_usize(), expected.len());
    assert!(map.iter().map(KVP::unpack).eq(expected));
    assert!(map.iter().rev().map(KVP::unpack).eq(expected.iter().rev()));
    assert_eq!(map.first().map(KVP::unpack), expected.first_key_value());
    assert_eq!(map.last().map(KVP::unpack), expected.last_key_value());
}

mod generic {
    use super::*;

    pub fn behaves_like_std<const TNodeSize: usize>() {
        let mut random = Random(1);
        let allocator = TestAllocator::default();
        let mut map = Map::<u32, String, TNodeSize>::new_in(allocator.clone());
        let mut expected = StdBTreeMap::new();
        let keys = scaled(1000);

        for step in 0..scaled(20_000) {
            let key = random.below(keys);
            let value = step.to_string();
            // Grows and shrinks alternately.
            let growing = (step / scaled(4000)).is_multiple_of(2);
            match random.below(10) {
                0 => {
                    let found = map.get_or_insert_with(key, || value.clone());
                    assert_eq!(found, expected.entry(key).or_insert(value));
                }
                1 => assert_eq!(map.remove(&key), expected.remove(&key)),
                2 => assert_eq!(map.get(&key), expected.get(&key)),
                3 => assert_eq!(map.get_mut(&key), expected.get_mut(&key)),
                4 if !growing => assert_eq!(map.pop_first().map(KVP::unpack), expected.pop_first()),
                5 if !growing => assert_eq!(map.pop_last().map(KVP::unpack), expected.pop_last()),
                _ if growing => assert_eq!(map.insert(key, value.clone()), expected.insert(key, value)),
                _ => assert_eq!(map.remove_entry(&key).map(KVP::unpack), expected.remove_entry(&key)),
            }
            if step % 50 == 0 {
                assert_same(&map, &expected);
            }
        }

        for divisor in [7, 2, 3] {
            map.extend((0..keys).map(|key| (key, key.to_string())));
            expected.extend((0..keys).map(|key| (key, key.to_string())));
            let mut visited = Vec::new();
            map.retain(|key, value| {
                visited.push(*key);
                value.push('!');
                key % divisor == 0
            });
            assert!(visited.into_iter().eq(0..keys));
            expected.retain(|key, value| {
                value.push('!');
                key % divisor == 0
            });
            assert_same(&map, &expected);
            assert_same(&map.clone(), &expected);
        }

        map.clear();
        assert!(map.is_empty());
        assert_eq!(allocator.live(), 0);
        map.insert(1, String::new());
        map.retain(|_, _| false);
        assert_same(&map.clone(), &StdBTreeMap::new());
        drop(map);
        assert_eq!(allocator.live(), 0);
    }

    pub fn ranges_are_the_same_as_in_std<const TNodeSize: usize>() {
        // Only even keys, so that bounds are both present and missing.
        let limit = if cfg!(miri) { 12 } else { 70 };
        let entries = (0..limit).step_by(2).map(|key| (key, key));
        let mut map: BTreeMap<u32, u32, TNodeSize, Global> = entries.clone().collect();
        let mut expected: StdBTreeMap<u32, u32> = entries.collect();

        let bounds = |key| [Bound::Included(key), Bound::Excluded(key), Bound::Unbounded];
        for start in 0..limit {
            for end in start..limit + 2 {
                for start in bounds(start) {
                    for end in bounds(end) {
                        if matches!((start, end), (Bound::Excluded(start), Bound::Excluded(end)) if start == end) {
                            continue;
                        }
                        let range = (start, end);
                        assert!(map.range(range).map(KVP::unpack).eq(expected.range(range)));
                        assert!(map.range(range).rev().map(KVP::unpack).eq(expected.range(range).rev()));
                        for entry in map.range_mut(range) {
                            *entry.value += 1;
                        }
                        expected.range_mut(range).for_each(|(_, value)| *value += 1);
                    }
                }
            }
        }
        assert!(map.iter().map(KVP::unpack).eq(&expected));
    }

    pub fn iterates_from_both_ends<const TNodeSize: usize>() {
        let count = scaled(500);
        let mut map: BTreeMap<u32, u32, TNodeSize, Global> = (0..count).map(|key| (key, key)).collect();

        // All mutable references are kept, so that Miri can check these.
        let mut values = Vec::new();
        let mut iter = map.iter_mut();
        while let Some(front) = iter.next() {
            values.push(front.value);
            values.extend(iter.next_back().map(|back| back.value));
            assert_eq!(iter.len() + values.len(), count as usize);
        }
        assert!(iter.next().is_none() && iter.next_back().is_none());
        for value in values {
            *value *= 2;
        }
        assert!(map.iter().all(|entry| *entry.value == entry.key * 2));

        let mut iter = map.into_iter();
        assert_eq!(iter.next().unwrap().unpack(), (0, 0));
        assert_eq!(iter.next_back().unwrap().unpack(), (count - 1, count * 2 - 2));
        assert!(iter.map(|entry| entry.key).eq(1..count - 1));
    }

    pub fn failed_allocations_do_not_modify_the_map<const TNodeSize: usize>() {
        let allocator = TestAllocator::default();
        let mut map = Map::<u32, u32, TNodeSize>::new_in(allocator.clone());
        let mut most_needed = 0;
        for key in 0..scaled(1000) {
            // Allow one more allocation each time, until it succeeds.
            for left in 0.. {
                let live = allocator.live();
                allocator.left.set(Some(left));
                let Err(error) = map.try_insert(key, key) else {
                    most_needed = most_needed.max(left);
                    break;
                };
                assert_eq!(error.value.unpack(), (key, key));
                allocator.left.set(Some(left));
                let error = map.try_get_or_insert_with(key, || unreachable!()).unwrap_err();
                assert_eq!(error.value, key);
                assert_eq!(allocator.live(), live);
                assert!(map.iter().map(|entry| *entry.key).eq(0..key));
            }
            // Replacing never allocates.
            allocator.left.set(Some(0));
            assert_eq!(map.try_insert(key, key), Ok(Some(key)));
        }
        // Trees with bigger nodes may be too low to split more than one of them.
        assert!(TNodeSize > 4 || most_needed > 2);

        for left in 0..allocator.live() {
            let live = allocator.live();
            allocator.left.set(Some(u32::try_from(left).unwrap()));
            assert!(catch_unwind(AssertUnwindSafe(|| map.clone())).is_err());
            assert_eq!(allocator.live(), live);
            if left > 20 {
                break;
            }
        }
    }

    pub fn panics_do_not_leak<const TNodeSize: usize>() {
        type TrackedMap<const TNodeSize: usize> = Map<Tracked, Tracked, TNodeSize>;

        fn check<const TNodeSize: usize>(operation: impl Fn(&mut TrackedMap<TNodeSize>, &Rc<State>)) {
            let count = if cfg!(miri) { 12 } else { 40 };
            for fuse in 0.. {
                let state = Rc::new(State::default());
                let allocator = TestAllocator::default();
                let mut map = TrackedMap::<TNodeSize>::new_in(allocator.clone());
                for id in 0..count {
                    map.insert(state.item(id * 2), state.item(id));
                }

                state.fuse.set(Some(fuse));
                let result = catch_unwind(AssertUnwindSafe(|| operation(&mut map, &state)));
                state.fuse.set(None);

                // The map is still usable, and nothing is lost.
                assert_eq!(map.iter().count(), map.len().into_usize());
                assert_eq!(state.live.get(), map.len().into_usize() * 2);
                assert!(map.iter().is_sorted_by(|a, b| a.key.id < b.key.id));
                map.insert(state.item(1), state.item(1));
                drop(map);
                assert_eq!(state.live.get(), 0);
                assert_eq!(allocator.live(), 0);
                if result.is_ok() {
                    break;
                }
            }
        }

        check::<TNodeSize>(|map, state| drop(map.insert(state.item(15), state.item(0))));
        check::<TNodeSize>(|map, state| {
            map.get_or_insert_with(state.item(15), || {
                state.burn();
                state.item(0)
            });
        });
        // Not `remove`: if dropping the key panics, then the compiler leaks the value
        // that is being returned.
        check::<TNodeSize>(|map, state| drop(map.remove_entry(&state.item(8))));
        check::<TNodeSize>(|map, _| map.retain(|key, _| key.id % 3 == 0));
        check::<TNodeSize>(|map, _| map.clear());
        check::<TNodeSize>(|map, _| drop(map.clone()));
        check::<TNodeSize>(|map, _| {
            let empty = TrackedMap::new_in(map.allocator().clone());
            drop(std::mem::replace(map, empty).into_iter());
        });
    }

    pub fn into_iter_drops_the_rest<const TNodeSize: usize>() {
        for (front, back) in [(0, 0), (3, 0), (0, 3), (5, 7), (20, 20)] {
            let state = Rc::new(State::default());
            let allocator = TestAllocator::default();
            let mut map = Map::<_, _, TNodeSize>::new_in(allocator.clone());
            map.extend((0..40).map(|id| (state.item(id), state.item(id))));
            let mut iter = map.into_iter();
            assert_eq!(iter.by_ref().take(front).count(), front);
            assert_eq!(iter.by_ref().rev().take(back).count(), back);
            assert_eq!(state.live.get(), iter.len() * 2);
            drop(iter);
            assert_eq!(state.live.get(), 0);
            assert_eq!(allocator.live(), 0);
        }
    }
}

#[mora_lib::macros::stable_repr]
struct StableAllocator;

unsafe impl Allocator for StableAllocator {
    fn allocate(&self, layout: Layout) -> Result<NonNull<[u8]>, AllocError> {
        Global.allocate(layout)
    }

    unsafe fn deallocate(&self, buffer: NonNull<u8>, layout: Layout) {
        unsafe { Global.deallocate(buffer, layout) };
    }
}

#[test]
fn layout_is_stable() {
    is_stable_repr::<BTreeMap<u32, u64, 11, StableAllocator>>();
    assert_eq!(
        size_of::<BTreeMap<u32, u64, 11, StableAllocator>>(),
        size_of::<usize>() + 8
    );
}

#[test]
fn is_covariant() {
    fn shorten<'a>(map: BTreeMap<&'static str, u32, 4, Global>) -> BTreeMap<&'a str, u32, 4, Global> {
        map
    }
    assert!(shorten(BTreeMap::new_in(Global)).is_empty());
}

#[test]
fn the_biggest_nodes_work() {
    let count = if cfg!(miri) { 100 } else { 200_000 };
    let mut map = BTreeMap::<u32, u32, 65536, Global>::new_in(Global);
    // Descending keys would move the whole node each time.
    map.extend((0..count).map(|key| (key, key)));
    assert_eq!(map.len().into_u32(), count);
    assert!((0..count).step_by(97).all(|key| map.get(&key) == Some(&key)));
    for key in (count / 4..count).rev() {
        assert_eq!(map.remove(&key), Some(key));
    }
    assert!(map.iter().map(|entry| *entry.key).eq(0..count / 4));
}

#[test]
fn zero_sized_entries_work() {
    let mut map = BTreeMap::<(), (), 2, Global>::new_in(Global);
    assert_eq!(map.insert((), ()), None);
    assert_eq!(map.insert((), ()), Some(()));
    assert_eq!(map.iter().len(), 1);
    assert_eq!(map.pop_last().map(KVP::unpack), Some(((), ())));
}

#[test]
fn keys_can_be_borrowed_and_are_kept_when_replaced() {
    let mut map = BTreeMap::<Rc<str>, u32, 4, Global>::new_in(Global);
    let key: Rc<str> = "b".into();
    map.insert(key.clone(), 1);
    map.insert("a".into(), 0);
    assert_eq!(map.insert("b".into(), 2), Some(1));
    assert!(Rc::ptr_eq(map.get_entry("b").unwrap().key, &key));
    let range = (Bound::Excluded("a"), Bound::Unbounded);
    assert_eq!(map.range::<str, _>(range).count(), 1);
    assert_eq!(map.remove("a"), Some(0));
    assert!(!map.contains_key("a"));
}

#[test]
fn invalid_ranges_panic() {
    let full: BTreeMap<u32, u32, 4, Global> = (0..20).map(|key| (key, key)).collect();
    for map in [full, BTreeMap::new_in(Global)] {
        for range in [
            (Bound::Included(5), Bound::Included(4)),
            (Bound::Excluded(5), Bound::Included(4)),
            (Bound::Excluded(5), Bound::Excluded(5)),
        ] {
            assert!(catch_unwind(AssertUnwindSafe(|| map.range(range).count())).is_err());
        }
        assert_eq!(map.range((Bound::Included(5), Bound::Excluded(5))).count(), 0);
    }
}

/// Orders keys at random, which must not lead to undefined behavior.
#[derive(Clone)]
struct Chaotic(Rc<RefCell<Random>>, #[allow(dead_code)] Box<u32>);

impl PartialEq for Chaotic {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for Chaotic {}

impl PartialOrd for Chaotic {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Chaotic {
    fn cmp(&self, _: &Self) -> Ordering {
        self.0.borrow_mut().below(20).cmp(&10)
    }
}

#[test]
fn incorrect_order_is_safe() {
    let random = Rc::new(RefCell::new(Random(5)));
    let key = |id| Chaotic(random.clone(), Box::new(id));
    let mut map = BTreeMap::<_, _, 3, Global>::new_in(Global);
    for id in 0..scaled(2000) {
        map.insert(key(id), Box::new(id));
        if id % 3 == 0 {
            map.remove(&key(id));
        }
        // It may panic, but can't return the same entry twice.
        let _ = catch_unwind(AssertUnwindSafe(|| {
            let mut range = map.range_mut(key(id)..key(id));
            let mut values = Vec::new();
            while let Some(front) = range.next() {
                values.push(front.value);
                values.extend(range.next_back().map(|back| back.value));
            }
            for value in values {
                **value += 1;
            }
        }));
        assert_eq!(map.iter().count(), map.len().into_usize());
    }
}

#[test]
fn compares_hashes_and_formats() {
    let map = |entries: &[(u32, u32)]| -> BTreeMap<u32, u32, 2, Global> { entries.iter().copied().collect() };
    let first = map(&[(1, 1), (2, 2), (3, 3)]);
    // The same entries, but in different nodes.
    let same = map(&[(3, 3), (2, 2), (1, 1)]);
    assert_eq!(first, same);
    let hasher = BuildMixHasher::with_seed(1);
    assert_eq!(hasher.hash_one(&first), hasher.hash_one(&same));
    assert_ne!(first, map(&[(1, 1), (2, 2)]));
    assert!(first > map(&[(1, 1), (2, 2)]));
    assert!(first < map(&[(1, 1), (2, 3)]));
    assert_eq!(first.cmp(&same), Ordering::Equal);
    assert_eq!(format!("{first:?}"), "{1: 1, 2: 2, 3: 3}");
    assert_eq!(map(&[]).len(), Length::ZERO);
}

#[cfg(feature = "std")]
#[test]
fn has_defaults_with_std() {
    is_stable_repr::<BTreeMap<u32, u32>>();
    let mut map = BTreeMap::new();
    map.insert("a", 1);
    let _: &BTreeMap<&str, i32, 11, Global> = &map;
    let custom: BTreeMap<_, _, 32> = map.into_iter().map(KVP::unpack).collect();
    assert_eq!(custom.get("a"), Some(&1));
}
