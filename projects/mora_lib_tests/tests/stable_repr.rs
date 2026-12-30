#![deny(warnings)]
#![warn(clippy::all, clippy::pedantic)]
#![allow(dead_code)]

use core::{
    marker::PhantomData,
    mem::{align_of, offset_of, size_of},
};

use mora_lib::{hidden::is_stable_repr, macros::stable_repr, stable_repr::StableRepr};

/// Not `StableRepr` on purpose.
struct Unstable;

// Layout. The types below are chosen so that the default Rust representation
// would be smaller than the C one.

#[stable_repr]
struct Padded {
    a: u8,
    b: u32,
    c: u8,
}

#[stable_repr]
struct PaddedTuple(u8, u32, u8);

#[stable_repr]
struct Unit;

#[stable_repr]
enum Fieldless {
    A,
    B = 7,
    C,
}

#[stable_repr]
enum WithData {
    Empty,
    Tuple(u8, u32, u8),
    Named { x: u16 },
}

#[stable_repr]
#[repr(align(32))]
struct Aligned {
    a: u8,
}

#[test]
fn struct_has_c_layout() {
    is_stable_repr::<Padded>();
    assert_eq!(size_of::<Padded>(), 12);
    assert_eq!(align_of::<Padded>(), align_of::<u32>());
    assert_eq!(offset_of!(Padded, a), 0);
    assert_eq!(offset_of!(Padded, b), 4);
    assert_eq!(offset_of!(Padded, c), 8);
}

#[test]
fn tuple_struct_has_c_layout() {
    is_stable_repr::<PaddedTuple>();
    assert_eq!(size_of::<PaddedTuple>(), 12);
    assert_eq!(offset_of!(PaddedTuple, 0), 0);
    assert_eq!(offset_of!(PaddedTuple, 1), 4);
    assert_eq!(offset_of!(PaddedTuple, 2), 8);
}

#[test]
fn unit_struct_is_supported() {
    is_stable_repr::<Unit>();
    assert_eq!(size_of::<Unit>(), 0);
}

#[test]
fn fieldless_enum_has_c_layout() {
    is_stable_repr::<Fieldless>();
    assert_eq!(size_of::<Fieldless>(), size_of::<core::ffi::c_int>());
    assert_eq!(Fieldless::A as i32, 0);
    assert_eq!(Fieldless::B as i32, 7);
    assert_eq!(Fieldless::C as i32, 8);
}

#[test]
fn enum_with_data_has_c_layout() {
    is_stable_repr::<WithData>();
    // The tag, followed by the union of `#[repr(C)]` payloads.
    assert_eq!(size_of::<WithData>(), size_of::<core::ffi::c_int>() + 12);
}

#[test]
fn additional_repr_is_preserved() {
    is_stable_repr::<Aligned>();
    assert_eq!(align_of::<Aligned>(), 32);
    assert_eq!(size_of::<Aligned>(), 32);
}

#[stable_repr(repr=transparent)]
struct Transparent {
    value: Aligned,
    marker: PhantomData<Unstable>,
}

#[test]
fn transparent_struct_has_layout_of_its_field() {
    is_stable_repr::<Transparent>();
    assert_eq!(size_of::<Transparent>(), size_of::<Aligned>());
    assert_eq!(align_of::<Transparent>(), align_of::<Aligned>());
}

#[stable_repr(repr=u8)]
enum ReprU8 {
    A,
    B = 255,
}

#[stable_repr(repr=i64)]
enum ReprI64 {
    A = i64::MIN,
    B = 0,
}

#[stable_repr(repr=u8)]
enum ReprU8WithData {
    Empty,
    Tuple(u8, u32, u8),
}

#[test]
fn enum_with_int_repr_has_layout_of_the_int() {
    is_stable_repr::<ReprU8>();
    is_stable_repr::<ReprI64>();
    assert_eq!(size_of::<ReprU8>(), 1);
    assert_eq!(ReprU8::B as u8, 255);
    assert_eq!(size_of::<ReprI64>(), 8);
    assert_eq!(ReprI64::A as i64, i64::MIN);
}

#[test]
fn enum_with_int_repr_and_data_is_a_union_of_c_structs() {
    is_stable_repr::<ReprU8WithData>();
    // The tag is the first field of each variant: `(tag, u8, u32, u8)`.
    assert_eq!(size_of::<ReprU8WithData>(), 12);
    assert_eq!(align_of::<ReprU8WithData>(), align_of::<u32>());
}

// Fields.

#[stable_repr]
struct Nested {
    padded: Padded,
    items: [WithData; 3],
    ptr: *const Fieldless,
}

#[stable_repr]
struct Recursive {
    next: *const Recursive,
}

#[test]
fn nested_types_are_supported() {
    is_stable_repr::<Nested>();
    is_stable_repr::<Recursive>();
}

// Generics.

#[stable_repr]
struct Generic<'a, T, const N: usize>
where
    T: Copy,
{
    reference: &'a T,
    items: [T; N],
}

#[stable_repr]
struct GenericDefault<T = u8> {
    value: T,
}

#[stable_repr]
enum GenericEnum<T, E: Copy> {
    Ok(T),
    Err(E),
}

#[stable_repr]
struct Marked {
    value: u32,
    marker: PhantomData<Unstable>,
}

#[test]
fn generics_are_supported() {
    is_stable_repr::<Generic<'static, u32, 4>>();
    is_stable_repr::<GenericDefault>();
    is_stable_repr::<GenericDefault<Padded>>();
    is_stable_repr::<GenericEnum<Padded, u8>>();
}

#[test]
fn phantom_data_accepts_any_type() {
    is_stable_repr::<Marked>();
    assert_eq!(size_of::<Marked>(), size_of::<u32>());
}

// Disabled fields and variants must not be checked.

#[stable_repr]
struct CfgField {
    a: u32,
    #[cfg(any())]
    b: Unstable,
    #[cfg(test)]
    c: u32,
}

#[stable_repr]
enum CfgVariant {
    A(u32),
    #[cfg(any())]
    B(Unstable),
    C {
        #[cfg(any())]
        x: Unstable,
        y: u32,
    },
}

#[test]
fn disabled_fields_and_variants_are_ignored() {
    is_stable_repr::<CfgField>();
    is_stable_repr::<CfgVariant>();
    assert_eq!(size_of::<CfgField>(), 8);
}

// Custom path. `other` has its own trait, so this compiles only if
// the generated code really goes through the given path.

mod other {
    pub mod stable_repr {
        /// # Safety
        ///
        /// Used only for tests.
        pub unsafe trait StableRepr {
            const CHECK: ();
        }

        unsafe impl StableRepr for super::super::Unstable {
            const CHECK: () = ();
        }
    }

    pub mod hidden {
        pub const fn is_stable_repr<T: super::stable_repr::StableRepr>() {}
    }
}

#[stable_repr(root=crate::other)]
struct CustomPath {
    value: Unstable,
}

#[stable_repr(root=::mora_lib, repr=C)]
struct ExplicitPath {
    value: u32,
}

#[test]
fn custom_path_is_used() {
    other::hidden::is_stable_repr::<CustomPath>();
    is_stable_repr::<ExplicitPath>();
}

#[test]
fn check_is_usable_in_const_context() {
    const {
        let () = <Nested as StableRepr>::CHECK;
        let () = <GenericEnum<Padded, u8> as StableRepr>::CHECK;
    }
}
