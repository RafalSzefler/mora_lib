//! Control bytes, and groups of them that are matched in parallel.
//!
//! Every slot has a control byte. It is either one of the special values below,
//! which have the highest bit set, or, for full slots, 7 bits of the hash.
//!
//! The number of bytes in a group affects both the layout of tables and the
//! order in which they are probed. And so it depends only on the target, and not
//! on e.g. optional CPU features detected at runtime.

/// The slot is empty, and has been so since the last rehash, or at least no
/// probe sequence needs to go past it.
pub(super) const EMPTY: u8 = 0b1000_0000;

/// The slot is empty, but probe sequences may go past it: a tombstone.
pub(super) const DELETED: u8 = 0b1111_1110;

/// Follows the control byte of the last slot. Is neither empty nor full.
pub(super) const SENTINEL: u8 = 0b1111_1111;

/// A set of positions in a [`Group`], iterated from the lowest one.
#[derive(Clone)]
pub(super) struct BitMask(imp::Bits);

impl BitMask {
    /// Returns `true` if the set is not empty.
    #[inline(always)]
    pub(super) const fn has_any(&self) -> bool {
        self.0 != 0
    }

    /// The lowest position, or [`Group::WIDTH`] if the set is empty.
    #[inline(always)]
    pub(super) const fn lowest(&self) -> usize {
        (self.0.trailing_zeros() >> imp::SHIFT) as usize
    }

    /// The number of positions above the highest one from the set, or
    /// [`Group::WIDTH`] if the set is empty.
    #[inline(always)]
    pub(super) const fn leading_zeros(&self) -> usize {
        (self.0.leading_zeros() >> imp::SHIFT) as usize
    }
}

impl Iterator for BitMask {
    type Item = usize;

    #[inline(always)]
    fn next(&mut self) -> Option<usize> {
        if !self.has_any() {
            return None;
        }
        let lowest = self.lowest();
        self.0 &= self.0 - 1;
        Some(lowest)
    }
}

pub(super) use imp::Group;

cfg_select! {
    all(any(target_arch = "x86", target_arch = "x86_64"), target_feature = "sse2") => {
        #[path = "group_sse2.rs"]
        mod imp;
    }
    all(target_arch = "aarch64", target_feature = "neon", target_endian = "little") => {
        #[path = "group_neon.rs"]
        mod imp;
    }
    _ => {
        #[path = "group_generic.rs"]
        mod imp;
    }
}
