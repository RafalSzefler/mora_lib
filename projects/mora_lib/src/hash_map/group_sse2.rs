//! Groups of 16 control bytes, based on SSE2.
#![allow(clippy::cast_possible_wrap, clippy::cast_possible_truncation, clippy::cast_sign_loss)]

#[cfg(target_arch = "x86")]
use core::arch::x86 as arch;
#[cfg(target_arch = "x86_64")]
use core::arch::x86_64 as arch;

use arch::{__m128i, _mm_cmpeq_epi8, _mm_cmpgt_epi8, _mm_loadu_si128, _mm_movemask_epi8, _mm_set1_epi8};

use super::{BitMask, EMPTY, SENTINEL};

/// One bit per position.
pub(super) type Bits = u16;

/// Binary logarithm of the number of bits per position.
pub(super) const SHIFT: u32 = 0;

/// Consecutive control bytes, matched all at once.
#[derive(Clone, Copy)]
pub(in super::super) struct Group(__m128i);

// SSE2 is statically enabled, and so all intrinsics are available.
impl Group {
    /// The number of control bytes in a group.
    pub(in super::super) const WIDTH: usize = 16;

    /// Loads a group that starts at `ctrl`, which doesn't have to be aligned.
    ///
    /// # Safety
    ///
    /// `ctrl` must be valid for reads of [`Group::WIDTH`] bytes.
    #[inline(always)]
    pub(in super::super) unsafe fn load(ctrl: *const u8) -> Self {
        Self(unsafe { _mm_loadu_si128(ctrl.cast()) })
    }

    /// Full slots with the given 7 bits of the hash.
    #[inline(always)]
    pub(in super::super) fn match_tag(self, tag: u8) -> BitMask {
        BitMask(unsafe { _mm_movemask_epi8(_mm_cmpeq_epi8(self.0, _mm_set1_epi8(tag as i8))) } as Bits)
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
        BitMask(unsafe { _mm_movemask_epi8(_mm_cmpgt_epi8(_mm_set1_epi8(SENTINEL as i8), self.0)) } as Bits)
    }

    /// Slots that are full.
    #[inline(always)]
    pub(in super::super) fn match_full(self) -> BitMask {
        BitMask(!(unsafe { _mm_movemask_epi8(self.0) } as Bits))
    }
}
