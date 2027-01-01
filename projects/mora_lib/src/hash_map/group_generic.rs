//! Groups of 8 control bytes, that don't depend on any CPU features.

use super::BitMask;

/// The highest bit of each byte.
pub(super) type Bits = u64;

/// Binary logarithm of the number of bits per position.
pub(super) const SHIFT: u32 = 3;

/// The lowest bit of each byte.
const LOWEST_BITS: u64 = 0x0101_0101_0101_0101;
/// The highest bit of each byte.
const HIGHEST_BITS: u64 = 0x8080_8080_8080_8080;

/// Consecutive control bytes, matched all at once.
#[derive(Clone, Copy)]
pub(in super::super) struct Group(u64);

impl Group {
    /// The number of control bytes in a group.
    pub(in super::super) const WIDTH: usize = 8;

    /// Loads a group that starts at `ctrl`, which doesn't have to be aligned.
    ///
    /// # Safety
    ///
    /// `ctrl` must be valid for reads of [`Group::WIDTH`] bytes.
    #[inline(always)]
    pub(in super::super) unsafe fn load(ctrl: *const u8) -> Self {
        // The first control byte has to end up in the lowest bits.
        Self(u64::from_le_bytes(unsafe { ctrl.cast::<[u8; 8]>().read() }))
    }

    /// Full slots with the given 7 bits of the hash. May contain other full
    /// slots too, but only above a correct one. That is fine, because keys have
    /// to be compared anyway.
    #[inline(always)]
    pub(in super::super) fn match_tag(self, tag: u8) -> BitMask {
        let zero_if_equal = self.0 ^ (LOWEST_BITS * u64::from(tag));
        BitMask(zero_if_equal.wrapping_sub(LOWEST_BITS) & !zero_if_equal & HIGHEST_BITS)
    }

    /// Slots that are [`EMPTY`](super::EMPTY).
    #[inline(always)]
    pub(in super::super) fn match_empty(self) -> BitMask {
        // The only special value with the second lowest bit unset.
        BitMask(self.0 & !(self.0 << 6) & HIGHEST_BITS)
    }

    /// Slots that are either [`EMPTY`](super::EMPTY) or [`DELETED`](super::DELETED).
    #[inline(always)]
    pub(in super::super) fn match_empty_or_deleted(self) -> BitMask {
        // The only special values with the lowest bit unset.
        BitMask(self.0 & !(self.0 << 7) & HIGHEST_BITS)
    }

    /// Slots that are full.
    #[inline(always)]
    pub(in super::super) fn match_full(self) -> BitMask {
        BitMask(!self.0 & HIGHEST_BITS)
    }
}
