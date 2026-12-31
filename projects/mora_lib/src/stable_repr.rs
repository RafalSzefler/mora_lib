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

macro_rules! impl_primitive {
    ( $( $t: ty ),+ $(,)? ) => {
        $(
            unsafe impl StableRepr for $t {
                const CHECK: () = ();
            }
        )+
    };
}

macro_rules! impl_generic {
    ( $( $t: ty ),+ $(,)? ) => {
        $(
            unsafe impl<T: StableRepr> StableRepr for $t {
                const CHECK: () = ();
            }
        )+
    };
}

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
