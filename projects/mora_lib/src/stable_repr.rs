//! The [`StableRepr`] trait, that marks types with a stable layout.
//!
//! It is implemented here for primitives, atomics, pointers, references, arrays
//! and a few wrappers from [`core`]. For other types use the
//! [`#[stable_repr]`](crate::macros::stable_repr) attribute, which verifies that
//! all fields are [`StableRepr`] too.
//!
//! # Examples
//!
//! ```
//! use mora_lib::{macros::stable_repr, stable_repr::StableRepr};
//!
//! #[stable_repr]
//! struct Point {
//!     x: u32,
//!     y: u32,
//! }
//!
//! fn requires_stable_repr<T: StableRepr>(_: &T) {}
//!
//! requires_stable_repr(&Point { x: 1, y: 2 });
//! ```
//!
//! Types with an unspecified layout are rejected:
//!
//! ```compile_fail
//! use mora_lib::macros::stable_repr;
//!
//! #[stable_repr]
//! struct Pair {
//!     inner: (u32, u32),
//! }
//! ```

use core::{
    cell::UnsafeCell,
    marker::PhantomData,
    mem::{ManuallyDrop, MaybeUninit},
    ptr::NonNull,
    sync::atomic::{
        AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicIsize, AtomicPtr, AtomicU8, AtomicU16, AtomicU32, AtomicUsize,
    },
};

/// Ensures that the type implementing it is `#[repr(C)]`, `#[repr(transparent)]`
/// or, for enums, has an integer representation, e.g. `#[repr(u8)]`.
/// This cannot be guaranteed in general, and therefore we
/// rely on macros to achieve that. This is a marker trait.
///
/// # Safety
///
/// This is an inherently unsafe trait. Any type implementing it
/// has to have one of the representations above set recursively.
pub unsafe trait StableRepr {
    /// Fails to compile when evaluated, if the type turns out not to have a stable
    /// layout. For compound types it checks their fields as well.
    const CHECK: ();
}

cfg_select! {
    feature="std" => {
        use std::alloc::Global;

        unsafe impl StableRepr for Global {
            const CHECK: () = {
                assert!(size_of::<Global>() == 0, "Global allocator expected to have size 0.");
            };
        }
    }
    _ => {}
}

/// Implements [`StableRepr`] for types without generic parameters.
macro_rules! impl_primitive {
    ( $( $t: ty ),+ $(,)? ) => {
        $(
            unsafe impl StableRepr for $t {
                const CHECK: () = ();
            }
        )+
    };
}

/// Implements [`StableRepr`] for pointers to `T`. These don't evaluate the check
/// of `T`, since that would be a cycle for types that contain pointers to
/// themselves.
macro_rules! impl_generic {
    ( $( $t: ty ),+ $(,)? ) => {
        $(
            unsafe impl<T: StableRepr> StableRepr for $t {
                const CHECK: () = ();
            }
        )+
    };
}

/// Implements [`StableRepr`] for types that store `T` directly, and so have to
/// check it too.
macro_rules! impl_generic_with_check {
    ( $( $t: ty ),+ $(,)? ) => {
        $(
            unsafe impl<T: StableRepr> StableRepr for $t {
                const CHECK: () = T::CHECK;
            }
        )+
    };
}

impl_primitive!(
    i8,
    u8,
    i16,
    u16,
    i32,
    u32,
    i64,
    u64,
    i128,
    u128,
    f32,
    f64,
    (),
    bool,
    isize,
    usize,
    AtomicBool,
    AtomicI8,
    AtomicI16,
    AtomicI32,
    AtomicU8,
    AtomicU16,
    AtomicU32,
    AtomicIsize,
    AtomicUsize,
    !
);

cfg_select! {
    target_has_atomic = "64" => {
        use core::sync::atomic::{AtomicI64, AtomicU64};
        impl_primitive!(AtomicI64, AtomicU64);
    },
    _ => {}
}

impl_generic!(AtomicPtr<T>, *const T, *mut T, &T, &mut T, NonNull<T>,);

impl_generic_with_check!(ManuallyDrop<T>, MaybeUninit<T>, UnsafeCell<T>);

unsafe impl<T: StableRepr, const N: usize> StableRepr for [T; N] {
    const CHECK: () = T::CHECK;
}

unsafe impl<T> StableRepr for PhantomData<T> {
    // PhantomData is a special case, that works with any T.
    const CHECK: () = const {
        assert!(size_of::<PhantomData<T>>() == 0);
    };
}
