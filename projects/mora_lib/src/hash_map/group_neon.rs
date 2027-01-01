//! Groups of 8 control bytes, based on NEON.
//!
//! NEON has no counterpart of `movemask`. Moving 8 bytes to a general purpose
//! register is the next best thing, and that is what Abseil does as well.
#![allow(clippy::cast_possible_wrap)]

use core::arch::aarch64::{
    uint8x8_t, vceq_u8, vcge_s8, vcgt_s8, vdup_n_s8, vdup_n_u8, vget_lane_u64, vld1_u8, vreinterpret_s8_u8,
    vreinterpret_u64_u8,
};

use super::{BitMask, EMPTY, SENTINEL};

/// The highest bit of each byte.
pub(super) type Bits = u64;

/// Binary logarithm of the number of bits per position.
pub(super) const SHIFT: u32 = 3;

/// The highest bit of each byte.
const HIGHEST_BITS: u64 = 0x8080_8080_8080_8080;

/// Consecutive control bytes, matched all at once.
#[derive(Clone, Copy)]
pub(in super::super) struct Group(uint8x8_t);

/// Turns bytes, that are either `0x00` or `0xFF`, into a mask.
#[inline(always)]
fn to_mask(bytes: uint8x8_t) -> BitMask {
    BitMask(unsafe { vget_lane_u64::<0>(vreinterpret_u64_u8(bytes)) } & HIGHEST_BITS)
}

// NEON is statically enabled, and so all intrinsics are available.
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
        Self(unsafe { vld1_u8(ctrl) })
    }

    /// Full slots with the given 7 bits of the hash.
    #[inline(always)]
    pub(in super::super) fn match_tag(self, tag: u8) -> BitMask {
        to_mask(unsafe { vceq_u8(self.0, vdup_n_u8(tag)) })
    }

    /// Slots that are [`EMPTY`].
    #[inline(always)]
    pub(in super::super) fn match_empty(self) -> BitMask {
        self.match_tag(EMPTY)
    }

    /// Slots that are either [`EMPTY`] or [`DELETED`](super::DELETED).
    #[inline(always)]
    pub(in super::super) fn match_empty_or_deleted(self) -> BitMask {
        // As signed integers, these are the only ones below the sentinel.
        to_mask(unsafe { vcgt_s8(vdup_n_s8(SENTINEL as i8), vreinterpret_s8_u8(self.0)) })
    }

    /// Slots that are full.
    #[inline(always)]
    pub(in super::super) fn match_full(self) -> BitMask {
        to_mask(unsafe { vcge_s8(vreinterpret_s8_u8(self.0), vdup_n_s8(0)) })
    }
}
