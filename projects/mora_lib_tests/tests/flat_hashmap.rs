#![deny(warnings)]
#![warn(clippy::all, clippy::pedantic)]

use std::{
    alloc::{AllocError, Allocator, Global, Layout},
    cell::{Cell, RefCell},
    collections::{HashMap as StdHashMap, HashSet},
    hash::{BuildHasher, Hash, Hasher},
    mem::size_of,
    panic::{AssertUnwindSafe, catch_unwind},
    ptr::NonNull,
    rc::Rc,
};

use mora_lib::{
    arrays::AllocationError,
    hash_map::{FlatHashMap, HashMap},
    hashers::BuildMixHasher,
    hidden::is_stable_repr,
    primitives::{KVP, Length},
};

fn length(value: u32) -> Length {
    Length::new(value).unwrap()
}

fn new_map<TKey, TValue>() -> FlatHashMap<TKey, TValue, BuildMixHasher, Global> {
    FlatHashMap::with_hasher_in(BuildMixHasher::default(), Global)
}

/// Passes integers through, so that tests can choose the hashes.
#[derive(Clone, Default)]
struct Identity(u64);

impl Hasher for Identity {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, _: &[u8]) {
        unreachable!()
    }

    fn write_u64(&mut self, value: u64) {
        self.0 = value;
    }
}

impl BuildHasher for Identity {
    type Hasher = Self;

    fn build_hasher(&self) -> Self {
        self.clone()
    }
}

/// Fails on demand, and checks that everything is deallocated, with the right
/// layout.
#[derive(Clone, Default)]
struct TestAllocator {
    live: Rc<RefCell<StdHashMap<usize, Layout>>>,
    fails: Rc<Cell<bool>>,
}

unsafe impl Allocator for TestAllocator {
    fn allocate(&self, layout: Layout) -> Result<NonNull<[u8]>, AllocError> {
        if self.fails.get() {
            return Err(AllocError);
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

/// An item that counts its live instances, and panics on demand.
struct Tracked {
    id: u64,
    state: Rc<State>,
}

#[derive(Default)]
struct State {
    live: Cell<usize>,
    /// The number of calls to hash, clone and drop until one of them panics.
    fuse: Cell<Option<u32>>,
}

impl State {
    fn burn(&self) {
        if let Some(left) = self.fuse.get() {
            self.fuse.set(left.checked_sub(1));
            assert!(left != 0, "burnt");
        }
    }

    fn item(self: &Rc<Self>, id: u64) -> Tracked {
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
        self.id == other.id
    }
}

impl Eq for Tracked {}

impl Hash for Tracked {
    fn hash<H: Hasher>(&self, hasher: &mut H) {
        self.state.burn();
        hasher.write_u64(self.id);
    }
}

type TrackedMap = FlatHashMap<Tracked, Tracked, BuildMixHasher, TestAllocator>;

/// Every entry can be found, and nothing else is there.
fn assert_consistent<TValue, THasher: BuildHasher, TAllocator: Allocator>(
    map: &FlatHashMap<Tracked, TValue, THasher, TAllocator>,
) {
    let mut seen = HashSet::new();
    for entry in map {
        assert!(seen.insert(entry.key.id));
        assert!(std::ptr::eq(map.get_entry(entry.key).unwrap().key, entry.key));
    }
    assert_eq!(seen.len(), map.len().into_usize());
}

#[test]
fn layout_is_stable() {
    is_stable_repr::<FlatHashMap<u32, u64, BuildMixHasher, StableAllocator>>();
    let words = if size_of::<usize>() == 8 { 4 } else { 3 };
    assert!(size_of::<FlatHashMap<u32, u64, BuildMixHasher, Global>>() <= words * 8);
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

/// A sequence of pseudorandom numbers.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mixed = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        mixed ^ (mixed >> 29)
    }
}

/// Runs the same random operations on [`FlatHashMap`] and on the map from the
/// standard library.
fn compare_with_std<THasher: BuildHasher + Clone>(hasher: THasher, keys: u64, steps: u32) {
    let mut random = Random(keys);
    let mut map = FlatHashMap::with_hasher_in(hasher, TestAllocator::default());
    let mut expected = StdHashMap::new();
    // Spreads keys over both parts of the hash if `Identity` is used.
    let make_key = |random: &mut Random| (random.next() % keys).wrapping_mul(0x0204_0810_2040_8001);

    for step in 0..steps {
        let key = make_key(&mut random);
        // Alternates between growing and shrinking.
        let inserts = if (step / 512) % 2 == 0 { 6 } else { 3 };
        match random.next() % 10 {
            choice if choice < inserts => {
                assert_eq!(
                    map.insert(key, step.to_string()),
                    expected.insert(key, step.to_string())
                );
            }
            9 => assert_eq!(map.get(&key), expected.get(&key)),
            _ => assert_eq!(map.remove(&key), expected.remove(&key)),
        }
        assert_eq!(map.len().into_usize(), expected.len());

        if step % 256 == 0 {
            match random.next() % 8 {
                0 => map.shrink_to_fit(),
                1 => map.reserve(length(100)),
                2 => map = map.clone(),
                3 => {
                    map.retain(|key, _| key % 3 != 0);
                    expected.retain(|key, _| key % 3 != 0);
                }
                _ => {}
            }
            assert_eq!(map.iter().count(), expected.len());
            for (key, value) in &expected {
                assert_eq!(map.get(key), Some(value));
            }
        }
    }

    let mut entries: Vec<_> = map.into_iter().map(KVP::unpack).collect();
    let mut expected: Vec<_> = expected.into_iter().collect();
    entries.sort_unstable();
    expected.sort_unstable();
    assert_eq!(entries, expected);
}

#[test]
fn behaves_like_std() {
    let steps = if cfg!(miri) { 600 } else { 50_000 };
    for keys in [2, 5, 10, 20, 60, 300, 5000] {
        compare_with_std(BuildMixHasher::with_seed(keys), keys, steps);
        compare_with_std(Identity::default(), keys, steps);
    }
}

#[test]
fn all_keys_may_collide() {
    #[derive(Clone)]
    struct Constant(u64);

    impl BuildHasher for Constant {
        type Hasher = ConstantHasher;

        fn build_hasher(&self) -> ConstantHasher {
            ConstantHasher(self.0)
        }
    }

    struct ConstantHasher(u64);

    impl Hasher for ConstantHasher {
        fn finish(&self) -> u64 {
            self.0
        }

        fn write(&mut self, _: &[u8]) {}
    }

    let steps = if cfg!(miri) { 300 } else { 5000 };
    for hash in [0, 1, u64::MAX, 0x7F] {
        compare_with_std(Constant(hash), 100, steps);
    }
}

#[test]
fn capacity_is_exact() {
    for len in (0..130).chain([1791, 1792, 1793]) {
        let allocator = TestAllocator::default();
        let mut map =
            FlatHashMap::with_capacity_and_hasher_in(length(len), BuildMixHasher::default(), allocator.clone());
        assert!(map.capacity() >= length(len));
        assert_eq!(allocator.live.borrow().len(), usize::from(len > 0));

        // Fits as many entries as it says it does.
        allocator.fails.set(true);
        let capacity = map.capacity().into_u32();
        for key in 0..capacity {
            assert_eq!(map.try_insert(key, key), Ok(None));
        }
        for key in 0..capacity {
            assert_eq!(map.get(&key), Some(&key));
        }
        assert_eq!(map.get(&capacity), None);
        assert_eq!(map.capacity(), map.len());

        let error = map.try_insert(capacity, 7).unwrap_err();
        assert_eq!(
            error.value,
            KVP {
                key: capacity,
                value: 7
            }
        );
        assert_eq!(
            map.try_get_or_insert_with(capacity, || unreachable!())
                .unwrap_err()
                .value,
            capacity
        );
        assert_eq!(map.try_reserve(length(1)), Err(AllocationError::OutOfMemory));
        if capacity > 0 {
            assert_eq!(map.try_insert(0, 5), Ok(Some(0)));
        }
        assert_eq!(map.len().into_u32(), capacity);
    }
}

#[test]
fn too_big_capacities_are_rejected() {
    let mut map = new_map::<u64, [u64; 8]>();
    assert!(map.try_reserve(Length::MAX).is_err());
    assert!(map.is_empty());
    map.clear();
    map.shrink_to_fit();
    assert_eq!(map.remove(&1), None);
}

#[test]
fn tombstones_are_reused_without_allocating() {
    let allocator = TestAllocator::default();
    let mut map = FlatHashMap::with_capacity_and_hasher_in(length(100), BuildMixHasher::with_seed(1), allocator.clone());
    allocator.fails.set(true);

    // `capacity()` is 112. The second one is above the threshold for rehashing
    // in place, and so it is possible only because allocating fails.
    let count: u32 = if cfg!(miri) { 1000 } else { 10_000 };
    for live in [40, 110] {
        map.clear();
        for key in 0..count {
            assert_eq!(map.try_insert(key, key), Ok(None));
            if key >= live {
                assert_eq!(map.remove(&(key - live)), Some(key - live));
            }
        }
        for key in count - live..count {
            assert_eq!(map.get(&key), Some(&key));
        }
        assert_eq!(map.len(), length(live));
    }
}

#[test]
fn shrinks() {
    let allocator = TestAllocator::default();
    let mut map = FlatHashMap::with_hasher_in(BuildMixHasher::default(), allocator.clone());
    map.extend((0..1000).map(|key| (key, key)));
    map.retain(|key, _| *key < 14);
    map.shrink_to_fit();
    assert!(map.capacity() < length(16));
    assert_eq!(map.iter().map(|entry| *entry.value).sum::<i32>(), 91);
    map.clear();
    map.shrink_to_fit();
    assert_eq!(map.capacity(), Length::ZERO);
    assert!(allocator.live.borrow().is_empty());
}

#[test]
fn zero_sized_and_overaligned_entries_are_supported() {
    #[derive(Clone, Debug, PartialEq)]
    #[repr(align(64))]
    struct Overaligned(u8);

    let mut map = new_map::<(), ()>();
    assert_eq!(map.insert((), ()), None);
    assert_eq!(map.insert((), ()), Some(()));
    assert_eq!(map.iter().len(), 1);
    assert_eq!(map.clone().into_iter().count(), 1);
    assert_eq!(map.remove(&()), Some(()));

    let mut map = new_map::<u8, Overaligned>();
    for key in 0..100 {
        map.insert(key, Overaligned(key));
    }
    for entry in &map {
        assert_eq!(std::ptr::from_ref(entry.value).addr() % 64, 0);
        assert_eq!(entry.value.0, *entry.key);
    }
}

#[test]
fn std_traits_are_implemented() {
    fn assert_send_sync<T: Send + Sync>(_: &T) {}

    let mut map: FlatHashMap<u32, String, BuildMixHasher, Global> = (0..50).map(|key| (key, key.to_string())).collect();
    let copy = map.clone();
    assert_eq!(map, copy);
    for entry in &mut map {
        entry.value.push('!');
    }
    assert_ne!(map, copy);
    assert_eq!(map.get(&7).unwrap(), "7!");
    map.retain(|key, _| *key == 7);
    assert_eq!(format!("{map:?}"), r#"{7: "7!"}"#);

    let mut iter = copy.into_iter();
    assert_eq!(iter.len(), 50);
    iter.next();
    assert_eq!(iter.len(), 49);

    assert_send_sync(&map);
    assert_send_sync(&map.iter());
}

/// Runs `action` over and over, with a panic at every possible point.
fn check_panics(tombstones: bool, action: impl Fn(&mut TrackedMap, &Rc<State>)) {
    for fuse in 0.. {
        let state = Rc::new(State::default());
        let allocator = TestAllocator::default();
        let mut map = FlatHashMap::with_hasher_in(BuildMixHasher::with_seed(3), allocator.clone());
        for id in 0..28 {
            map.insert(state.item(id), state.item(id));
        }
        if tombstones {
            // Fills the table with tombstones: there are only 13 entries, but no
            // room for another one. It has to be rehashed in place then.
            for id in 0..15 {
                map.remove(&state.item(id));
            }
            let mut id = 28;
            while map.capacity() > map.len() {
                map.insert(state.item(id), state.item(id));
                map.remove(&state.item(id - 13));
                id += 1;
                assert!(id < 1000, "tombstones are never created");
            }
            assert_eq!(map.len(), length(13));
        }

        state.fuse.set(Some(fuse));
        let panicked = catch_unwind(AssertUnwindSafe(|| action(&mut map, &state))).is_err();
        state.fuse.set(None);

        assert_consistent(&map);
        map.insert(state.item(9999), state.item(9999));
        assert_consistent(&map);
        drop(map);
        assert!(allocator.live.borrow().is_empty());
        assert_eq!(state.live.get(), 0);
        if !panicked {
            break;
        }
    }
}

/// Defines a test of [`check_panics`] for each action, so that these can run in
/// parallel.
macro_rules! test_panics {
    ( $( $name: ident: $action: expr; )+ ) => {
        mod panics_leave_the_map_valid_when {
            use super::*;

            $(
                #[test]
                fn $name() {
                    check_panics(false, $action);
                    check_panics(true, $action);
                }
            )+
        }
    };
}

test_panics! {
    inserting: |map, state| {
        map.insert(state.item(5000), state.item(5000));
    };
    reserving_little: |map, _| map.reserve(length(1));
    reserving_much: |map, _| map.reserve(length(100));
    shrinking: |map, _| map.shrink_to_fit();
    clearing: |map, _| map.clear();
    cloning: |map, _| drop(map.clone());
    retaining: |map, _| map.retain(|key, _| key.id % 2 == 0);
    getting_or_inserting: |map, state| {
        map.get_or_insert_with(state.item(6000), || {
            state.burn();
            state.item(1)
        });
    };
}

fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut hasher = BuildMixHasher::with_seed(0).build_hasher();
    hasher.write(bytes);
    hasher.finish()
}

#[test]
fn hashes_depend_on_every_byte_and_on_length() {
    let bytes: Vec<u8> = vec![0; 300];
    let mut seen = HashSet::new();
    for len in 0..bytes.len() {
        assert!(seen.insert(hash_bytes(&bytes[..len])), "{len}");
        for idx in (0..len).step_by(if cfg!(miri) { 37 } else { 1 }) {
            let mut changed = bytes[..len].to_vec();
            changed[idx] = 1;
            assert!(seen.insert(hash_bytes(&changed)), "{len} {idx}");
        }
    }
}

#[test]
fn hashes_are_well_distributed() {
    // Both parts of hashes, for keys that differ only in a few bits.
    const COUNT: u64 = 1 << 14;
    for shift in [0, 3, 12, 32, 50] {
        let mut low = vec![0_u32; 1 << 10];
        let mut high = vec![0_u32; 1 << 7];
        for key in 0..COUNT {
            let hash = BuildMixHasher::with_seed(1).hash_one(key << shift);
            low[usize::try_from(hash % (1 << 10)).unwrap()] += 1;
            high[usize::try_from(hash >> 57).unwrap()] += 1;
        }
        // 16 and 128 on average.
        assert!(low.iter().all(|&count| count < 48), "{shift}: {:?}", low.iter().max());
        assert!(
            high.iter().all(|&count| (48..256).contains(&count)),
            "{shift}: {high:?}"
        );
    }
}

#[test]
fn seeds_differ() {
    let hashes: HashSet<_> = (0..100).map(|_| BuildMixHasher::default().hash_one(1)).collect();
    assert_eq!(hashes.len(), 100);
}
