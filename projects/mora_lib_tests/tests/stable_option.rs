#![deny(warnings)]
#![warn(clippy::all, clippy::pedantic)]

use mora_lib::primitives::StableOption;

// Moving the original after its value is copied out would invalidate the copied
// `&mut`. Only Miri can detect that.
#[test]
fn mutable_references_are_usable_after_moving_out() {
    let mut value = 0;

    *StableOption::from_option(Some(&mut value)).into_option().unwrap() += 1;
    *StableOption::Some(&mut value).unwrap() += 1;
    *StableOption::Some(&mut value).expect("is some") += 1;
    *unsafe { StableOption::Some(&mut value).unwrap_unchecked() } += 1;

    assert_eq!(value, 4);
}

#[test]
fn none_round_trips() {
    assert_eq!(StableOption::<u8>::from_option(None).into_option(), None);
}

#[test]
fn conversions_are_usable_in_const_context() {
    const OPTION: Option<u8> = StableOption::from_option(Some(1)).into_option();
    const VALUE: u8 = StableOption::Some(2).unwrap();
    assert_eq!((OPTION, VALUE), (Some(1), 2));
}

#[test]
#[should_panic(expected = "on a `None` value")]
fn unwrap_panics_on_none() {
    let _ = StableOption::<u8>::None.unwrap();
}
