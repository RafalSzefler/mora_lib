//! Compares [`BTreeMap`] with [`std::collections::BTreeMap`].
//!
//! The former is measured with a few sizes of nodes. The first one, 11, is the
//! same as in the standard library, and so it compares only implementations.
//!
//! Run everything with `cargo bench -p mora_lib_bench --bench btree_map`, or only
//! some of it by passing a filter, e.g. `-- get_hit`.
#![deny(warnings)]
#![warn(clippy::all, clippy::pedantic)]

use std::{collections::BTreeMap as StdBTreeMap, hash::BuildHasher, hint::black_box};

use criterion::{
    BatchSize, BenchmarkGroup, BenchmarkId, Criterion, Throughput, criterion_group, criterion_main,
    measurement::WallTime,
};
use mora_lib::{
    hashers::BuildMixHasher,
    ordered_map::{BTreeMap, OrderedMap},
};

/// Numbers of entries. These fit in, respectively, the L1 cache, the L2 cache,
/// and at most in the last level one.
const SIZES: [usize; 3] = [800, 25_000, 800_000];

/// The number of entries visited in each range.
const RANGE_LEN: usize = 20;

/// The part of the common interface that is not covered by [`OrderedMap`].
trait Subject: OrderedMap + Clone + Default {
    fn name() -> String;
}

impl<K: Ord + Clone, V: Clone> Subject for StdBTreeMap<K, V> {
    fn name() -> String {
        "std".to_owned()
    }
}

impl<K: Ord + Clone, V: Clone, const N: usize> Subject for BTreeMap<K, V, N> {
    fn name() -> String {
        format!("BTreeMap<{N}>")
    }
}

type Group<'a> = BenchmarkGroup<'a, WallTime>;

/// Runs `$bench` in a group called `$name`, for each size and each map.
macro_rules! compare {
    ( $c: expr, $name: literal, $bench: ident, $key: ty ) => {
        let mut group = $c.benchmark_group($name);
        for size in SIZES {
            group.throughput(Throughput::Elements(size as u64));
            $bench::<StdBTreeMap<$key, u64>>(&mut group, size);
            $bench::<BTreeMap<$key, u64, 11>>(&mut group, size);
            $bench::<BTreeMap<$key, u64, 32>>(&mut group, size);
            $bench::<BTreeMap<$key, u64, 128>>(&mut group, size);
        }
        group.finish();
    };
}

fn id<M: Subject>(size: usize) -> BenchmarkId {
    BenchmarkId::new(M::name(), size)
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
    let mut map = M::default();
    for key in keys {
        map.insert(key.clone(), 1);
    }
    map
}

/// Inserts entries one by one, and drops the map.
fn insert<M: Subject<Key = u64, Value = u64>>(group: &mut Group<'_>, keys: &[u64]) {
    group.bench_function(id::<M>(keys.len()), |b| {
        b.iter(|| {
            let mut map = M::default();
            for &key in keys {
                map.insert(key, key);
            }
            black_box(&mut map);
        });
    });
}

fn insert_random<M: Subject<Key = u64, Value = u64>>(group: &mut Group<'_>, size: usize) {
    insert::<M>(group, &keys(0, size));
}

fn insert_ascending<M: Subject<Key = u64, Value = u64>>(group: &mut Group<'_>, size: usize) {
    insert::<M>(group, &(0..size as u64).collect::<Vec<_>>());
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

/// The same keys as `keys(0, size)`, but in a different random order, which is
/// not related to the one that nodes were allocated in.
fn shuffled_keys(size: usize) -> Vec<u64> {
    let mut keys = keys(0, size);
    keys.rotate_left(size / 3);
    keys.reverse();
    keys
}

fn get_hit<M: Subject<Key = u64, Value = u64>>(group: &mut Group<'_>, size: usize) {
    get::<M>(group, &keys(0, size), &shuffled_keys(size));
}

fn get_miss<M: Subject<Key = u64, Value = u64>>(group: &mut Group<'_>, size: usize) {
    get::<M>(group, &keys(0, size), &keys(1, size));
}

fn get_hit_string<M: Subject<Key = String, Value = u64>>(group: &mut Group<'_>, size: usize) {
    let format = |keys: Vec<u64>| -> Vec<String> { keys.iter().map(|key| format!("some key {key}")).collect() };
    get::<M>(group, &format(keys(0, size)), &format(shuffled_keys(size)));
}

/// Replaces all entries with new ones, one by one, so that the number of these
/// is constant.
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

/// Visits [`RANGE_LEN`] entries starting from each key. The throughput is the
/// number of ranges, not of entries.
fn range<M: Subject<Key = u64, Value = u64>>(group: &mut Group<'_>, size: usize) {
    let map = filled::<M>(&keys(0, size));
    let starts = shuffled_keys(size);
    group.bench_function(id::<M>(size), |b| {
        b.iter(|| {
            let map = black_box(&map);
            let mut sum = 0_u64;
            for start in &starts {
                for entry in map.range(start..).take(RANGE_LEN) {
                    sum = sum.wrapping_add(*entry.key ^ *entry.value);
                }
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

fn btree_map(c: &mut Criterion) {
    compare!(c, "btree/insert_random", insert_random, u64);
    compare!(c, "btree/insert_ascending", insert_ascending, u64);
    compare!(c, "btree/get_hit", get_hit, u64);
    compare!(c, "btree/get_miss", get_miss, u64);
    compare!(c, "btree/get_hit_string", get_hit_string, String);
    compare!(c, "btree/churn", churn, u64);
    compare!(c, "btree/iterate", iterate, u64);
    compare!(c, "btree/range", range, u64);
    compare!(c, "btree/clone", clone, u64);
}

criterion_group!(benches, btree_map);
criterion_main!(benches);
