#![deny(warnings)]
#![warn(clippy::all, clippy::pedantic)]

use core::mem::{align_of, size_of};

use mora_lib::{
    hidden::is_stable_repr,
    primitives::{Length, LengthError},
};

const MAX: u32 = u32::MAX - 4096;

const VALID: [u32; 5] = [0, 1, 12345, MAX - 1, MAX];
const INVALID: [u32; 3] = [MAX + 1, MAX + 2, u32::MAX];

#[test]
fn max_has_expected_value() {
    assert_eq!(Length::MAX.into_u32(), MAX);
}

#[test]
fn valid_values_round_trip() {
    for value in VALID {
        let length = Length::new(value).ok().unwrap();
        assert_eq!(length.into_u32(), value);
        assert_eq!(u32::from(length), value);
        assert_eq!(Length::try_from(value).ok(), Some(length));
    }
}

#[test]
fn values_above_max_are_rejected() {
    for value in INVALID {
        assert!(matches!(Length::new(value), Err(LengthError::OutOfRange)), "{value}");
        assert!(
            matches!(Length::try_from(value), Err(LengthError::OutOfRange)),
            "{value}"
        );
    }
}

#[test]
fn new_unchecked_agrees_with_new() {
    for value in VALID {
        // SAFETY: all these values are at most `Length::MAX`.
        let length = unsafe { Length::new_unchecked(value) };
        assert_eq!(Some(length), Length::new(value).ok());
    }
}

#[test]
fn lengths_are_ordered_by_value() {
    let lengths = VALID.map(|value| Length::new(value).ok().unwrap());
    assert!(lengths.is_sorted_by(|a, b| a < b));
    assert_eq!(lengths.into_iter().max(), Some(Length::MAX));
}

#[test]
fn new_is_usable_in_const_context() {
    const LENGTH: Option<u32> = match Length::new(7) {
        Ok(length) => Some(length.into_u32()),
        Err(LengthError::OutOfRange) => None,
    };
    assert_eq!(LENGTH, Some(7));
}

#[test]
fn layout_is_stable() {
    is_stable_repr::<Length>();
    assert_eq!(size_of::<Length>(), size_of::<u32>());
    assert_eq!(align_of::<Length>(), align_of::<u32>());

    is_stable_repr::<LengthError>();
    assert_eq!(size_of::<LengthError>(), 1);
    assert_eq!(LengthError::OutOfRange as u8, 0);
}
