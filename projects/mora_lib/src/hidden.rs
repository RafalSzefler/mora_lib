use crate::stable_repr::StableRepr;

/// Provides a compile time check to see if the type is [`StableRepr`].
#[inline(always)]
pub const fn is_stable_repr<T: StableRepr>() {
    const { T::CHECK };
}
