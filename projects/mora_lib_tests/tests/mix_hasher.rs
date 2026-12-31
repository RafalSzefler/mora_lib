#![deny(warnings)]
#![warn(clippy::all, clippy::pedantic)]

use std::{
    collections::HashSet,
    hash::{BuildHasher, Hash, Hasher},
};

use mora_lib::{
    hashers::{BuildMixHasher, MixHasher},
    hidden::is_stable_repr,
};

/// Covers all special cases for short inputs, and several blocks of long ones.
const MAX_LEN: u8 = 200;

fn hasher() -> MixHasher {
    BuildMixHasher::with_seed(0).build_hasher()
}

fn hash(write: impl FnOnce(&mut MixHasher)) -> u64 {
    let mut hasher = hasher();
    write(&mut hasher);
    hasher.finish()
}

fn hash_bytes(bytes: &[u8]) -> u64 {
    hash(|hasher| hasher.write(bytes))
}

fn bytes(len: u8) -> Vec<u8> {
    (0..len).collect()
}

/// Checks that hashes are different, and so are not affected by e.g. ignoring
/// a part of the input.
#[track_caller]
fn assert_distinct(hashes: impl IntoIterator<Item = u64>) {
    let mut seen = HashSet::new();
    for (idx, hash) in hashes.into_iter().enumerate() {
        assert!(seen.insert(hash), "{idx}");
    }
}

#[test]
fn layout_is_stable() {
    is_stable_repr::<BuildMixHasher>();
    is_stable_repr::<MixHasher>();
}

#[test]
fn each_bit_of_bytes_matters() {
    for len in 0..=MAX_LEN {
        let mut bytes = bytes(len);
        let mut hashes = vec![hash_bytes(&bytes)];
        for idx in 0..bytes.len() {
            for bit in 0..8 {
                bytes[idx] ^= 1 << bit;
                hashes.push(hash_bytes(&bytes));
                bytes[idx] ^= 1 << bit;
            }
        }
        assert_distinct(hashes);
    }
}

#[test]
fn length_matters() {
    for byte in [0, 1, u8::MAX] {
        assert_distinct((0..=MAX_LEN).map(|len| hash_bytes(&vec![byte; len.into()])));
    }
}

#[test]
fn order_of_blocks_matters() {
    // Including blocks which are hashed in different lanes.
    let bytes = bytes(MAX_LEN);
    let swapped = (0..bytes.len() / 8).flat_map(|second| {
        let bytes = &bytes;
        (0..second).map(move |first| {
            let mut bytes = bytes.clone();
            for idx in 0..8 {
                bytes.swap(8 * first + idx, 8 * second + idx);
            }
            hash_bytes(&bytes)
        })
    });
    assert_distinct(swapped.chain([hash_bytes(&bytes)]));
}

#[test]
fn alignment_does_not_matter() {
    for len in 0..=MAX_LEN {
        let bytes = bytes(len);
        for offset in 0..16 {
            // Surrounding bytes must not be hashed.
            let mut buffer = vec![0xFF; offset];
            buffer.extend(&bytes);
            buffer.extend([0xFF; 16]);
            let moved = &buffer[offset..][..bytes.len()];
            assert_eq!(hash_bytes(moved), hash_bytes(&bytes), "{len} {offset}");
        }
    }
}

#[test]
fn each_bit_of_integers_matters() {
    macro_rules! check {
        ($($write:ident: $int:ty,)*) => {$(
            let bits = (0..<$int>::BITS).map(|bit| hash(|hasher| hasher.$write(1 << bit)));
            assert_distinct(bits.chain([hash(|hasher| hasher.$write(0))]));
        )*};
    }
    check! {
        write_u8: u8,
        write_u16: u16,
        write_u32: u32,
        write_u64: u64,
        write_u128: u128,
        write_usize: usize,
        write_i8: i8,
        write_i16: i16,
        write_i32: i32,
        write_i64: i64,
        write_i128: i128,
        write_isize: isize,
    }
}

#[test]
fn order_of_writes_matters() {
    assert_distinct([
        hash(|_| {}),
        hash(|hasher| hasher.write_u64(1)),
        hash(|hasher| (1, 2).hash(hasher)),
        hash(|hasher| (2, 1).hash(hasher)),
        hash(|hasher| (1, 2, 0).hash(hasher)),
        hash(|hasher| ("ab", "c").hash(hasher)),
        hash(|hasher| ("a", "bc").hash(hasher)),
        hash(|hasher| ("", "abc").hash(hasher)),
    ]);
}

const BUCKETS: usize = 128;
const PER_BUCKET: usize = 64;

/// Divides hashes of consecutive integers into buckets by the lowest bits and by
/// the highest ones, since hash maps use both.
fn bucket_sizes(hash: impl Fn(u64) -> u64) -> [[usize; BUCKETS]; 2] {
    [0, 64 - BUCKETS.ilog2()].map(|shift| {
        let mut sizes = [0; BUCKETS];
        for idx in 0..BUCKETS * PER_BUCKET {
            let bucket = (hash(idx as u64) >> shift) % BUCKETS as u64;
            sizes[usize::try_from(bucket).unwrap()] += 1;
        }
        sizes
    })
}

#[test]
fn hashes_are_well_distributed() {
    #[track_caller]
    fn check(hash: impl Fn(u64) -> u64) {
        for sizes in bucket_sizes(hash) {
            // 6 standard deviations of random hashes.
            assert!(sizes.iter().all(|&size| PER_BUCKET.abs_diff(size) <= 48), "{sizes:?}");
        }
    }

    let builder = BuildMixHasher::with_seed(0);
    for shift in 0..=40 {
        check(|idx| builder.hash_one(idx << shift));
    }
    check(|idx| builder.hash_one(idx.to_string()));
    check(|idx| builder.hash_one(format!("{idx:0>100}")));
}

/// A single multiplication does not mix integers which differ only in the
/// highest bits that well: some buckets are even empty. Still, there must not be
/// many more collisions than for random hashes.
#[test]
fn highest_bits_of_integers_are_distributed_acceptably() {
    let builder = BuildMixHasher::with_seed(0);
    for shift in 41..=51 {
        for sizes in bucket_sizes(|idx| builder.hash_one(idx << shift)) {
            let collisions: usize = sizes.iter().map(|size| size * size).sum();
            let ideal = BUCKETS * PER_BUCKET * PER_BUCKET;
            assert!(collisions <= 3 * ideal, "{shift} {sizes:?}");
        }
    }
}

#[test]
fn finish_does_not_change_the_state() {
    let mut hasher = hasher();
    hasher.write(b"some");
    assert_eq!(hasher.finish(), hasher.finish());
    hasher.write(b" text");
    let expected = hash(|hasher| {
        hasher.write(b"some");
        hasher.write(b" text");
    });
    assert_eq!(hasher.finish(), expected);
}

#[test]
fn clones_are_independent() {
    let mut hasher = hasher();
    hasher.write_u8(1);
    let mut clone = hasher.clone();
    assert_eq!(clone.finish(), hasher.finish());
    clone.write_u8(2);
    assert_eq!(hasher.finish(), hash(|hasher| hasher.write_u8(1)));
    assert_ne!(clone.finish(), hasher.finish());
}

#[test]
fn seed_matters() {
    let seeds = || (0..64).map(|bit| 1 << bit).chain([0, u64::MAX]);
    for len in [0, 3, 7, 15, 64, 200] {
        let bytes = bytes(len);
        assert_distinct(seeds().map(|seed| BuildMixHasher::with_seed(seed).hash_one(&bytes)));
    }
    for seed in seeds() {
        let hash = || BuildMixHasher::with_seed(seed).hash_one("text");
        assert_eq!(hash(), hash());
    }
}

#[test]
fn default_seeds_differ() {
    let builder = BuildMixHasher::default();
    assert_eq!(builder.hash_one(1), builder.hash_one(1));
    assert_eq!(builder.hash_one(1), builder.clone().hash_one(1));

    let hash = || BuildMixHasher::default().hash_one(1);
    let other_thread = std::thread::spawn(hash).join().unwrap();
    assert_distinct((0..100).map(|_| hash()).chain([other_thread]));
}

#[cfg(feature = "std")]
#[test]
fn works_with_hash_maps() {
    use mora_lib::hash_map::{FlatHashMap, HashMap};

    let mut map = FlatHashMap::<_, _, BuildMixHasher>::default();
    for value in 0..1000 {
        map.insert(value.to_string(), value);
    }
    for value in 0..1000 {
        assert_eq!(map.get(value.to_string().as_str()), Some(&value));
    }
    assert_eq!(map.get("1000"), None);
}
