#![deny(warnings)]
#![warn(clippy::all, clippy::pedantic)]

use core::mem::{align_of, offset_of, size_of};
use std::rc::Rc;

use mora_lib::{hidden::is_stable_repr, primitives::KVP};

#[test]
fn pack_and_unpack_round_trip() {
    let pair = KVP::pack((String::from("key"), vec![1, 2, 3]));
    assert_eq!(pair.key, "key");
    assert_eq!(pair.value, [1, 2, 3]);
    assert_eq!(pair.unpack(), (String::from("key"), vec![1, 2, 3]));
}

#[test]
fn from_impls_round_trip() {
    let pair = KVP::from((1u8, String::from("value")));
    assert_eq!(pair.key, 1);
    assert_eq!(pair.value, "value");
    assert_eq!(<(u8, String)>::from(pair), (1, String::from("value")));
}

// `pack` and `unpack` move the fields out with `ptr::read`, so make sure that
// nothing is dropped twice or leaked.
#[test]
fn fields_are_dropped_exactly_once() {
    let key = Rc::new(());
    let value = Rc::new(());
    let counts = || (Rc::strong_count(&key), Rc::strong_count(&value));

    let pair = KVP::pack((Rc::clone(&key), Rc::clone(&value)));
    assert_eq!(counts(), (2, 2));

    let tuple = pair.unpack();
    assert_eq!(counts(), (2, 2));

    drop(tuple);
    assert_eq!(counts(), (1, 1));

    drop(KVP::pack((Rc::clone(&key), Rc::clone(&value))));
    assert_eq!(counts(), (1, 1));
}

// Moving the original after its fields are copied out would invalidate the
// copied `&mut` and `Box`. Only Miri can detect that.
#[test]
fn mutable_references_are_usable_after_pack_and_unpack() {
    let mut key = 1;
    let mut value = 2;

    let pair = KVP::pack((&mut key, &mut value));
    *pair.key += 10;
    *pair.value += 10;

    let (key_ref, value_ref) = pair.unpack();
    *key_ref += 100;
    *value_ref += 100;

    assert_eq!((key, value), (111, 112));
}

#[test]
fn boxes_are_usable_after_pack_and_unpack() {
    let mut pair = KVP::pack((Box::new(1), Box::new(2)));
    *pair.key += 10;
    *pair.value += 10;

    let (mut key, mut value) = pair.unpack();
    *key += 100;
    *value += 100;

    assert_eq!((*key, *value), (111, 112));
}

#[test]
fn equality_compares_both_fields() {
    let pair = KVP::pack((1, 2));
    assert_eq!(pair, pair.clone());
    assert_ne!(pair, KVP::pack((1, 3)));
    assert_ne!(pair, KVP::pack((3, 2)));
}

#[test]
fn pack_and_unpack_are_usable_in_const_context() {
    const PAIR: KVP<u8, u32> = KVP::pack((1, 2));
    const TUPLE: (u8, u32) = PAIR.unpack();
    assert_eq!(TUPLE, (1, 2));
}

#[test]
fn layout_is_stable() {
    type Pair = KVP<u8, KVP<u32, u8>>;

    is_stable_repr::<Pair>();
    assert_eq!(size_of::<Pair>(), 12);
    assert_eq!(align_of::<Pair>(), align_of::<u32>());
    assert_eq!(offset_of!(Pair, key), 0);
    assert_eq!(offset_of!(Pair, value), 4);

    // The key goes first, even if it is less aligned.
    assert_eq!(offset_of!(KVP<u8, u32>, key), 0);
    assert_eq!(offset_of!(KVP<u8, u32>, value), 4);
}
