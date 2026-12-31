#![deny(warnings)]
#![warn(clippy::all, clippy::pedantic)]
// `std::hash::SipHasher` is the only SipHash-2-4 in the standard library.
#![allow(deprecated)]

use std::{
    collections::hash_map::DefaultHasher,
    hash::{BuildHasher, Hash, Hasher, SipHasher as StdSipHasher},
};

use mora_lib::{
    hashers::{BuildSipHasher, SipHasher},
    hidden::is_stable_repr,
};

const KEYS: (u64, u64) = (0x0706_0504_0302_0100, 0x0F0E_0D0C_0B0A_0908);

fn sip_1_3() -> SipHasher<1, 3> {
    BuildSipHasher::with_keys(0, 0).build_hasher()
}

fn sip_2_4() -> SipHasher<2, 4> {
    BuildSipHasher::with_keys(KEYS.0, KEYS.1).build_hasher()
}

/// Checks that hashers from the standard library give the same results.
#[track_caller]
fn assert_same_as_std(write: impl Fn(&mut dyn Hasher)) {
    fn hash(mut hasher: impl Hasher, write: &impl Fn(&mut dyn Hasher)) -> u64 {
        write(&mut hasher);
        hasher.finish()
    }
    assert_eq!(hash(sip_1_3(), &write), hash(DefaultHasher::new(), &write));
    let std = StdSipHasher::new_with_keys(KEYS.0, KEYS.1);
    assert_eq!(hash(sip_2_4(), &write), hash(std, &write));
}

fn bytes(len: u8) -> Vec<u8> {
    (0..len).collect()
}

#[test]
fn layout_is_stable() {
    is_stable_repr::<BuildSipHasher<1, 3>>();
    is_stable_repr::<SipHasher<2, 4>>();
}

#[test]
fn official_test_vectors() {
    // From the reference implementation, for inputs 00, 00 01, 00 01 02, ...
    for (len, expected) in [
        (0, 0x726F_DB47_DD0E_0E31),
        (1, 0x74F8_39C5_93DC_67FD),
        (8, 0x93F5_F579_9A93_2462),
        // The example from the paper.
        (15, 0xA129_CA61_49BE_45E5),
    ] {
        let mut hasher = sip_2_4();
        hasher.write(&bytes(len));
        assert_eq!(hasher.finish(), expected, "{len}");
    }
}

#[test]
fn bytes_are_hashed_like_in_std() {
    for len in 0..=u8::MAX {
        assert_same_as_std(|hasher| hasher.write(&bytes(len)));
    }
}

#[test]
fn division_into_writes_does_not_matter() {
    let bytes = bytes(40);
    let mut expected = sip_2_4();
    expected.write(&bytes);
    for first in 0..=bytes.len() {
        for second in first..=bytes.len() {
            let mut hasher = sip_2_4();
            hasher.write(&bytes[..first]);
            hasher.write(&bytes[first..second]);
            hasher.write(&bytes[second..]);
            assert_eq!(hasher.finish(), expected.finish(), "{first} {second}");
        }
    }
}

#[test]
fn integers_are_hashed_like_in_std() {
    // At each position within a block.
    for offset in 0..8 {
        assert_same_as_std(|hasher| {
            hasher.write(&bytes(offset));
            hasher.write_u8(0xF1);
            hasher.write_u16(0xF1F2);
            hasher.write_u32(0xF1F2_F3F4);
            hasher.write_u64(0xF1F2_F3F4_F5F6_F7F8);
            hasher.write_u128(0xF1F2_F3F4_F5F6_F7F8_F9FA_FBFC_FDFE_FF00);
            hasher.write_usize(usize::MAX - 1);
            hasher.write_i32(-2);
        });
        assert_same_as_std(|hasher| {
            hasher.write(&bytes(offset));
            hasher.write_u64(u64::MAX - 1);
        });
    }
}

#[test]
fn values_are_hashed_like_in_std() {
    let value = ("text", 'x', Some(vec![1_u32, 2, 3]), [(1_u8, -1_i64)], String::new());
    assert_same_as_std(|mut hasher| value.hash(&mut hasher));
}

#[test]
fn finish_does_not_change_the_state() {
    let mut hasher = sip_1_3();
    hasher.write(b"some");
    assert_eq!(hasher.finish(), hasher.finish());
    hasher.write(b" text");
    let mut expected = sip_1_3();
    expected.write(b"some text");
    assert_eq!(hasher.finish(), expected.finish());
}

#[test]
fn rounds_and_both_keys_matter() {
    let hashes = [
        BuildSipHasher::<1, 3>::with_keys(1, 2).hash_one(1),
        BuildSipHasher::<2, 3>::with_keys(1, 2).hash_one(1),
        BuildSipHasher::<1, 4>::with_keys(1, 2).hash_one(1),
        BuildSipHasher::<1, 3>::with_keys(3, 2).hash_one(1),
        BuildSipHasher::<1, 3>::with_keys(1, 3).hash_one(1),
    ];
    for (idx, hash) in hashes.iter().enumerate() {
        assert!(!hashes[..idx].contains(hash), "{idx}");
    }
}

#[test]
fn debug_does_not_reveal_keys() {
    let builder = BuildSipHasher::<1, 3>::with_keys(1234, 5678);
    assert_eq!(format!("{builder:?}"), "BuildSipHasher { .. }");
    assert_eq!(format!("{:?}", builder.build_hasher()), "SipHasher { .. }");
}

#[cfg(feature = "std")]
#[test]
fn default_keys_differ() {
    use std::collections::HashSet;

    use mora_lib::hash_map::{FlatHashMap, HashMap};

    let hash = || BuildSipHasher::<1, 3>::default().hash_one(1);
    let mut hashes: HashSet<_> = (0..100).map(|_| hash()).collect();
    hashes.insert(std::thread::spawn(hash).join().unwrap());
    assert_eq!(hashes.len(), 101);

    let mut map = FlatHashMap::<_, _, BuildSipHasher<1, 3>>::default();
    map.insert("key", 1);
    assert_eq!(map.get("key"), Some(&1));
}
