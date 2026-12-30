#![deny(warnings)]
#![warn(clippy::all, clippy::pedantic)]

use mora_lib::{
    hidden::is_stable_repr,
    primitives::{NoNextPowerOfTwo, NotAPowerOfTwoError, PowerOfTwo32, PowerOfTwo64},
};

macro_rules! power_of_two_tests {
    ($module:ident, $type:ident, $int:ident, $next_for:ident) => {
        mod $module {
            use super::*;

            fn powers() -> impl Iterator<Item = $int> {
                (0..$int::BITS).map(|shift| 1 << shift)
            }

            fn create(value: $int) -> $type {
                $type::new(value)
                    .ok()
                    .unwrap_or_else(|| panic!("{value} should be accepted"))
            }

            #[test]
            fn constants_have_expected_values() {
                assert_eq!($int::from($type::ZERO), 0);
                assert_eq!($int::from($type::ONE), 1);
                assert_eq!($type::default(), $type::ZERO);
            }

            #[test]
            fn zero_and_all_powers_are_accepted() {
                for value in powers().chain([0]) {
                    assert_eq!($int::from(create(value)), value);
                    assert!($type::try_from(value).is_ok_and(|power| power == create(value)));
                    assert_eq!(unsafe { $type::new_unchecked(value) }, create(value));
                }
            }

            #[test]
            fn other_values_are_rejected() {
                // The neighbours of every power, starting from 4, are not powers.
                let neighbours = powers().skip(2).flat_map(|power| [power - 1, power + 1]);
                for value in neighbours.chain([6, 10, 12, $int::MAX - 1, $int::MAX]) {
                    assert!(
                        matches!($type::new(value), Err(NotAPowerOfTwoError)),
                        "{value} should be rejected"
                    );
                    assert!(matches!($type::try_from(value), Err(NotAPowerOfTwoError)));
                }
            }

            #[test]
            fn next_goes_through_all_powers() {
                let mut current = $type::ZERO;
                for expected in powers() {
                    assert_eq!(unsafe { current.next_unchecked() }, create(expected));
                    current = current
                        .next()
                        .ok()
                        .unwrap_or_else(|| panic!("{expected} should be reachable"));
                    assert_eq!($int::from(current), expected);
                }

                assert_eq!($int::from(current), 1 << ($int::BITS - 1));
                assert!(matches!(current.next(), Err(NoNextPowerOfTwo)));
            }

            #[test]
            fn next_unchecked_returns_zero_on_overflow() {
                let largest = create(1 << ($int::BITS - 1));
                assert_eq!(unsafe { largest.next_unchecked() }, $type::ZERO);
            }

            #[test]
            fn next_for_zero_is_zero() {
                assert!($type::$next_for(0).is_ok_and(|power| power == $type::ZERO));
            }

            #[test]
            fn next_for_power_is_the_same_power() {
                for value in powers() {
                    assert!(
                        $type::$next_for(value).is_ok_and(|power| power == create(value)),
                        "{value} should be returned unchanged"
                    );
                }
            }

            #[test]
            fn next_for_other_values_rounds_up() {
                // Both ends of every gap between consecutive powers, starting from 2..4.
                for upper in powers().skip(2) {
                    for value in [upper / 2 + 1, upper - 1] {
                        assert!(
                            $type::$next_for(value).is_ok_and(|power| power == create(upper)),
                            "{value} should be rounded up to {upper}"
                        );
                    }
                }
            }

            #[test]
            fn next_for_fails_above_the_largest_power() {
                let largest: $int = 1 << ($int::BITS - 1);
                for value in [largest + 1, $int::MAX - 1, $int::MAX] {
                    assert!(
                        matches!($type::$next_for(value), Err(NoNextPowerOfTwo)),
                        "{value} should have no next power"
                    );
                }
            }

            #[test]
            fn ordering_follows_the_value() {
                assert!($type::ZERO < $type::ONE);
                assert!(powers().map(create).is_sorted_by(|left, right| left < right));
            }

            #[test]
            fn is_usable_in_const_context() {
                const EIGHT: $type = match $type::new(8) {
                    Ok(value) => value,
                    Err(_) => panic!("8 is a power of two"),
                };
                const SIXTEEN: $type = match EIGHT.next() {
                    Ok(value) => value,
                    Err(_) => panic!("16 fits"),
                };
                const THIRTY_TWO: $type = unsafe { SIXTEEN.next_unchecked() };
                const SIXTY_FOUR: $type = match $type::$next_for(33) {
                    Ok(value) => value,
                    Err(_) => panic!("64 fits"),
                };

                assert_eq!($int::from(EIGHT), 8);
                assert_eq!($int::from(SIXTEEN), 16);
                assert_eq!($int::from(THIRTY_TWO), 32);
                assert_eq!($int::from(SIXTY_FOUR), 64);
            }

            #[test]
            fn layout_is_the_same_as_of_the_integer() {
                is_stable_repr::<$type>();
                assert_eq!(size_of::<$type>(), size_of::<$int>());
                assert_eq!(align_of::<$type>(), align_of::<$int>());
            }
        }
    };
}

power_of_two_tests!(power_of_two_32, PowerOfTwo32, u32, next_for_u32);
power_of_two_tests!(power_of_two_64, PowerOfTwo64, u64, next_for_u64);

#[test]
fn values_above_u32_are_handled_by_64_bit_version() {
    let value = 1u64 << 32;
    assert!(PowerOfTwo64::new(value).is_ok_and(|power| u64::from(power) == value));
    // The low half alone is a power of two, but the whole value is not.
    assert!(PowerOfTwo64::new(value | 1).is_err());
}

#[test]
fn errors_are_stable_repr() {
    is_stable_repr::<NotAPowerOfTwoError>();
    is_stable_repr::<NoNextPowerOfTwo>();
}
