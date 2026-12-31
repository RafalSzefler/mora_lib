//! Compares [`FlatHashMap`] with [`std::collections::HashMap`].
//!
//! The latter is measured both with its default hasher and with
//! [`BuildSipHasher<1, 3>`](BuildSipHasher), the default one of the former. The
//! second one compares only the tables.
//!
//! Run everything with `cargo bench -p mora_lib_bench --bench hashmap`, or only
//! some of it by passing a filter, e.g. `-- get_hit`.
#![deny(warnings)]
#![warn(clippy::all, clippy::pedantic)]

use std::{
    collections::HashMap as StdHashMap,
    hash::{BuildHasher, Hash},
    hint::black_box,
};

use criterion::{
    BatchSize, BenchmarkGroup, BenchmarkId, Criterion, Throughput, criterion_group, criterion_main,
    measurement::WallTime,
};
use mora_lib::{
    hash_map::{FlatHashMap, HashMap},
    hashers::{BuildMixHasher, BuildSipHasher},
    primitives::Length,
};

/// Numbers of entries. These fit in, respectively, the L1 cache, the L2 cache,
/// and at most in the last level one. Tables are neither full nor almost empty.
const SIZES: [usize; 3] = [800, 25_000, 800_000];

type Std<K, V> = StdHashMap<K, V>;
type StdSip<K, V> = StdHashMap<K, V, BuildSipHasher<1, 3>>;
type Flat<K, V> = FlatHashMap<K, V>;

/// The part of the common interface that is not covered by [`HashMap`].
trait Subject: HashMap + Clone {
    const NAME: &'static str;

    fn with_capacity(capacity: usize) -> Self;
}

impl<K: Hash + Eq + Clone, V: Clone> Subject for Std<K, V> {
    const NAME: &'static str = "std";

    fn with_capacity(capacity: usize) -> Self {
        Self::with_capacity(capacity)
    }
}

impl<K: Hash + Eq + Clone, V: Clone> Subject for StdSip<K, V> {
    const NAME: &'static str = "std+BuildSipHasher";

    fn with_capacity(capacity: usize) -> Self {
        Self::with_capacity_and_hasher(capacity, BuildSipHasher::default())
    }
}

impl<K: Hash + Eq + Clone, V: Clone> Subject for Flat<K, V> {
    const NAME: &'static str = "FlatHashMap";

    fn with_capacity(capacity: usize) -> Self {
        Self::with_capacity(Length::try_from(capacity).unwrap())
    }
}

type Group<'a> = BenchmarkGroup<'a, WallTime>;

/// Runs `$bench` in a group called `$name`, for each size and each map.
macro_rules! compare {
    ( $c: expr, $name: literal, $bench: ident, $key: ty ) => {
        let mut group = $c.benchmark_group($name);
        for size in SIZES {
            group.throughput(Throughput::Elements(size as u64));
            $bench::<Std<$key, u64>>(&mut group, size);
            $bench::<StdSip<$key, u64>>(&mut group, size);
            $bench::<Flat<$key, u64>>(&mut group, size);
        }
        group.finish();
    };
}

fn id<M: Subject>(size: usize) -> BenchmarkId {
    BenchmarkId::new(M::NAME, size)
}

/// Unique, and in a random order. Different `stream`s have no common keys.
fn keys(stream: u64, size: usize) -> Vec<u64> {
    let hasher = BuildMixHasher::with_seed(12345);
    let mut keys: Vec<u64> = (0..size as u64).map(|key| key * 2 + stream).collect();
    keys.sort_by_cached_key(|key| hasher.hash_one(key));
    keys
}

fn filled<M: Subject<Value = u64>>(keys: &[M::Key]) -> M
where
    M::Key: Clone,
{
    let mut map = M::with_capacity(keys.len());
    for key in keys {
        map.insert(key.clone(), 1);
    }
    map
}

/// Inserts entries one by one, and drops the map. Includes all reallocations.
fn insert_growing<M: Subject<Key = u64, Value = u64>>(group: &mut Group<'_>, size: usize) {
    let keys = keys(0, size);
    group.bench_function(id::<M>(size), |b| {
        b.iter(|| {
            let mut map = M::with_capacity(0);
            for &key in &keys {
                map.insert(key, key);
            }
            black_box(&mut map);
        });
    });
}

/// Inserts entries one by one to a map with enough room. Doesn't allocate.
fn insert_reserved<M: Subject<Key = u64, Value = u64>>(group: &mut Group<'_>, size: usize) {
    let keys = keys(0, size);
    let mut map = M::with_capacity(size);
    group.bench_function(id::<M>(size), |b| {
        b.iter(|| {
            map.clear();
            for &key in &keys {
                map.insert(key, key);
            }
            black_box(&mut map);
        });
    });
}

fn get<M: Subject<Value = u64>>(group: &mut Group<'_>, stored: &[M::Key], searched: &[M::Key])
where
    M::Key: Clone,
{
    let map = filled::<M>(stored);
    group.bench_function(id::<M>(stored.len()), |b| {
        b.iter(|| {
            let map = black_box(&map);
            searched.iter().filter_map(|key| map.get(key)).sum::<u64>()
        });
    });
}

fn get_hit<M: Subject<Key = u64, Value = u64>>(group: &mut Group<'_>, size: usize) {
    let mut searched = keys(0, size);
    // Not the insertion order, but still a random one.
    searched.rotate_left(size / 3);
    searched.reverse();
    get::<M>(group, &keys(0, size), &searched);
}

fn get_miss<M: Subject<Key = u64, Value = u64>>(group: &mut Group<'_>, size: usize) {
    get::<M>(group, &keys(0, size), &keys(1, size));
}

fn get_hit_string<M: Subject<Key = String, Value = u64>>(group: &mut Group<'_>, size: usize) {
    let keys: Vec<String> = keys(0, size).iter().map(|key| format!("some key {key}")).collect();
    get::<M>(group, &keys, &keys);
}

/// Replaces all entries with new ones, one by one, so that the number of these
/// is constant. Includes getting rid of tombstones.
fn churn<M: Subject<Key = u64, Value = u64>>(group: &mut Group<'_>, size: usize) {
    let (mut old, mut new) = (keys(0, size), keys(1, size));
    let mut map = filled::<M>(&old);
    group.bench_function(id::<M>(size), |b| {
        b.iter(|| {
            for (old, new) in old.iter().zip(&new) {
                black_box(map.remove(old));
                map.insert(*new, *new);
            }
            std::mem::swap(&mut old, &mut new);
        });
    });
}

fn iterate<M: Subject<Key = u64, Value = u64>>(group: &mut Group<'_>, size: usize) {
    let map = filled::<M>(&keys(0, size));
    group.bench_function(id::<M>(size), |b| {
        b.iter(|| {
            let mut sum = 0_u64;
            for entry in black_box(&map).iter() {
                sum = sum.wrapping_add(*entry.key ^ *entry.value);
            }
            sum
        });
    });
}

fn clone<M: Subject<Key = u64, Value = u64>>(group: &mut Group<'_>, size: usize) {
    let map = filled::<M>(&keys(0, size));
    group.bench_function(id::<M>(size), |b| {
        b.iter_batched(|| (), |()| map.clone(), BatchSize::LargeInput);
    });
}

fn hashmap(c: &mut Criterion) {
    compare!(c, "insert_growing", insert_growing, u64);
    compare!(c, "insert_reserved", insert_reserved, u64);
    compare!(c, "get_hit", get_hit, u64);
    compare!(c, "get_miss", get_miss, u64);
    compare!(c, "get_hit_string", get_hit_string, String);
    compare!(c, "churn", churn, u64);
    compare!(c, "iterate", iterate, u64);
    compare!(c, "clone", clone, u64);
}

criterion_group!(benches, hashmap);
criterion_main!(benches);
