#![deny(warnings)]
#![warn(clippy::all, clippy::pedantic)]

use std::{
    cell::Cell,
    panic::{AssertUnwindSafe, catch_unwind},
};

use mora_lib::{macros::stable_repr, primitives::StableResult};

thread_local! {
    static DROPS: Cell<u32> = const { Cell::new(0) };
}

/// Counts its drops in [`DROPS`].
#[derive(Debug)]
#[stable_repr]
struct Tracked {
    id: u8,
}

impl Drop for Tracked {
    fn drop(&mut self) {
        DROPS.set(DROPS.get() + 1);
    }
}

fn drops_during(action: impl FnOnce()) -> u32 {
    let before = DROPS.get();
    action();
    DROPS.get() - before
}

// Moving the original after its value is copied out would invalidate the copied
// `&mut`. Only Miri can detect that.
#[test]
fn mutable_references_are_usable_after_moving_out() {
    type Mut<'a> = StableResult<&'a mut u32, &'a mut u32>;

    let mut value = 0;
    *Mut::from_result(Ok(&mut value)).into_result().unwrap() += 1;
    *Mut::Ok(&mut value).unwrap() += 1;
    *Mut::Ok(&mut value).expect("is ok") += 1;
    *unsafe { Mut::Ok(&mut value).unwrap_unchecked() } += 1;
    assert_eq!(value, 4);

    let mut error = 0;
    *Mut::from_result(Err(&mut error)).into_result().unwrap_err() += 1;
    *Mut::Err(&mut error).unwrap_err() += 1;
    *Mut::Err(&mut error).expect_err("is err") += 1;
    *unsafe { Mut::Err(&mut error).unwrap_err_unchecked() } += 1;
    assert_eq!(error, 4);
}

#[test]
fn values_are_dropped_exactly_once() {
    type Both = StableResult<Tracked, Tracked>;

    let tracked = || Tracked { id: 7 };
    assert_eq!(drops_during(|| assert_eq!(Both::Ok(tracked()).unwrap().id, 7)), 1);
    assert_eq!(drops_during(|| assert_eq!(Both::Err(tracked()).unwrap_err().id, 7)), 1);
    assert_eq!(drops_during(|| drop(Both::from_result(Ok(tracked())).into_result())), 1);
    assert_eq!(
        drops_during(|| drop(Both::from_result(Err(tracked())).into_result())),
        1
    );
}

#[test]
fn the_other_variant_is_dropped_on_panic() {
    fn drops_on_panic(action: impl FnOnce() -> Tracked) -> u32 {
        drops_during(|| assert!(catch_unwind(AssertUnwindSafe(action)).is_err()))
    }
    type Both = StableResult<Tracked, Tracked>;

    let tracked = || Tracked { id: 7 };
    assert_eq!(drops_on_panic(|| Both::Err(tracked()).unwrap()), 1);
    assert_eq!(drops_on_panic(|| Both::Err(tracked()).expect("is ok")), 1);
    assert_eq!(drops_on_panic(|| Both::Ok(tracked()).unwrap_err()), 1);
    assert_eq!(drops_on_panic(|| Both::Ok(tracked()).expect_err("is err")), 1);
}

#[test]
fn conversions_are_usable_in_const_context() {
    const RESULT: Result<u8, u16> = StableResult::from_result(Ok(1)).into_result();
    const ERROR: u16 = StableResult::<u8, u16>::Err(2).unwrap_err();
    assert_eq!((RESULT, ERROR), (Ok(1), 2));
}
