//! `SipHash` with configurable numbers of rounds.

use core::{
    fmt::{Debug, Formatter},
    hash::{BuildHasher, Hasher},
};

use mora_lib_macros::stable_repr;

/// The size of a block, in bytes.
const BLOCK: usize = 8;

/// Reads less than [`BLOCK`] bytes as a little-endian integer.
#[inline(always)]
fn read_partial(bytes: &[u8]) -> u64 {
    let len = bytes.len();
    debug_assert!(len < BLOCK);
    // Reads may overlap, but then the common bytes end up in the same place.
    if let (Some(first), Some(last)) = (bytes.first_chunk(), bytes.last_chunk()) {
        let (first, last) = (u32::from_le_bytes(*first), u32::from_le_bytes(*last));
        u64::from(first) | (u64::from(last) << (8 * (len - 4)))
    } else if len > 0 {
        let byte = |idx: usize| u64::from(bytes[idx]) << (8 * idx);
        byte(0) | byte(len / 2) | byte(len - 1)
    } else {
        0
    }
}

/// [SipHash](https://www.aumasson.jp/siphash/siphash.pdf)-`C`-`D` with 64-bit
/// output: `C` rounds for each 8 bytes of input, and `D` final ones. Created by
/// [`BuildSipHasher`].
///
/// Gives the same results as hashers in the standard library do, for the same
/// keys and numbers of rounds.
#[derive(Clone)]
#[stable_repr(root=crate)]
#[must_use]
pub struct SipHasher<const C: usize, const D: usize> {
    v0: u64,
    v1: u64,
    v2: u64,
    v3: u64,
    /// The last `length % 8` bytes, that don't make a whole block yet. Other
    /// bytes are zero.
    tail: u64,
    /// The number of all bytes so far.
    length: u64,
}

impl<const C: usize, const D: usize> SipHasher<C, D> {
    /// A single `SipRound`.
    #[inline(always)]
    const fn round(&mut self) {
        self.v0 = self.v0.wrapping_add(self.v1);
        self.v2 = self.v2.wrapping_add(self.v3);
        self.v1 = self.v1.rotate_left(13) ^ self.v0;
        self.v3 = self.v3.rotate_left(16) ^ self.v2;
        self.v0 = self.v0.rotate_left(32);

        self.v2 = self.v2.wrapping_add(self.v1);
        self.v0 = self.v0.wrapping_add(self.v3);
        self.v1 = self.v1.rotate_left(17) ^ self.v2;
        self.v3 = self.v3.rotate_left(21) ^ self.v0;
        self.v2 = self.v2.rotate_left(32);
    }

    /// Hashes a whole block.
    #[inline(always)]
    fn compress(&mut self, block: u64) {
        self.v3 ^= block;
        for _ in 0..C {
            self.round();
        }
        self.v0 ^= block;
    }

    /// The number of bytes in `tail`.
    #[inline(always)]
    #[allow(clippy::cast_possible_truncation)]
    const fn tail_len(&self) -> usize {
        self.length as usize % BLOCK
    }

    /// Hashes `size` lowest bytes of `value`, starting from the lowest one. The
    /// others have to be zero, and `size` has to be between 1 and [`BLOCK`].
    #[inline(always)]
    fn write_short(&mut self, value: u64, size: usize) {
        let tail_len = self.tail_len();
        self.length = self.length.wrapping_add(size as u64);
        self.tail |= value << (8 * tail_len);

        let missing = BLOCK - tail_len;
        if size >= missing {
            self.compress(self.tail);
            // There is nothing left if the whole block was missing.
            self.tail = if missing < BLOCK { value >> (8 * missing) } else { 0 };
        }
    }
}

/// Doesn't show the state, since it could reveal the keys.
impl<const C: usize, const D: usize> Debug for SipHasher<C, D> {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("SipHasher").finish_non_exhaustive()
    }
}

impl<const C: usize, const D: usize> Hasher for SipHasher<C, D> {
    #[inline]
    fn finish(&self) -> u64 {
        let mut state = self.clone();
        // Only the lowest byte of the length is used.
        state.compress((self.length << 56) | self.tail);
        state.v2 ^= 0xFF;
        for _ in 0..D {
            state.round();
        }
        state.v0 ^ state.v1 ^ state.v2 ^ state.v3
    }

    #[inline]
    fn write(&mut self, mut bytes: &[u8]) {
        let tail_len = self.tail_len();
        if tail_len > 0 {
            let (start, rest) = bytes.split_at(bytes.len().min(BLOCK - tail_len));
            if !start.is_empty() {
                self.write_short(read_partial(start), start.len());
            }
            bytes = rest;
        }
        if bytes.is_empty() {
            return;
        }

        // The tail is empty now.
        self.length = self.length.wrapping_add(bytes.len() as u64);
        let (blocks, rest) = bytes.as_chunks();
        for block in blocks {
            self.compress(u64::from_le_bytes(*block));
        }
        self.tail = read_partial(rest);
    }

    // Integers are hashed as their bytes in memory, just like by default.

    #[inline]
    fn write_u8(&mut self, value: u8) {
        self.write_short(u64::from(value), size_of_val(&value));
    }

    #[inline]
    fn write_u16(&mut self, value: u16) {
        self.write_short(u64::from(value.to_le()), size_of_val(&value));
    }

    #[inline]
    fn write_u32(&mut self, value: u32) {
        self.write_short(u64::from(value.to_le()), size_of_val(&value));
    }

    #[inline]
    fn write_u64(&mut self, value: u64) {
        self.write_short(value.to_le(), size_of_val(&value));
    }

    #[inline]
    fn write_usize(&mut self, value: usize) {
        self.write_short(value.to_le() as u64, size_of_val(&value));
    }
}

/// Creates [`SipHasher`]s: the counterpart of
/// [`RandomState`](https://doc.rust-lang.org/std/hash/struct.RandomState.html)
/// with a stable layout.
///
/// Unlike [`BuildMixHasher`](super::BuildMixHasher), it is suitable for keys
/// that can't be trusted, as long as the keys of the hasher itself are random
/// and secret. It is slower though.
///
/// # Number of rounds
///
/// More rounds are slower, but give a larger security margin:
///
/// * `BuildSipHasher<1, 3>` is what the standard library currently uses for hash
///   maps.
/// * `BuildSipHasher<2, 4>` is what the authors of `SipHash` recommend.
///
/// Don't use fewer rounds than that if keys can't be trusted. Neither number can
/// be zero: that is a compilation error.
///
/// # Examples
///
/// ```
/// use std::hash::BuildHasher;
/// use mora_lib::hashers::BuildSipHasher;
///
/// // Use random keys instead, e.g. with `BuildSipHasher::default()`, which
/// // requires the `std` feature.
/// let builder = BuildSipHasher::<1, 3>::with_keys(1, 2);
/// assert_eq!(builder.hash_one("text"), builder.hash_one("text"));
/// assert_ne!(builder.hash_one("text"), builder.hash_one("other"));
/// ```
///
/// ```compile_fail
/// use mora_lib::hashers::BuildSipHasher;
///
/// let builder = BuildSipHasher::<0, 3>::with_keys(1, 2);
/// ```
#[derive(Clone)]
#[stable_repr(root=crate)]
#[must_use]
pub struct BuildSipHasher<const C: usize, const D: usize> {
    key0: u64,
    key1: u64,
}

impl<const C: usize, const D: usize> BuildSipHasher<C, D> {
    /// Creates an instance with the given 128-bit key, split into two halves.
    /// The first one consists of the first 8 bytes, in little-endian order.
    #[inline]
    pub const fn with_keys(key0: u64, key1: u64) -> Self {
        const { assert!(C > 0 && D > 0, "the numbers of rounds have to be positive") };
        Self { key0, key1 }
    }
}

/// Every instance, except for clones, has different keys. These are derived from
/// random ones provided by the standard library.
///
/// There is no such implementation without the `std` feature, because then there
/// is no source of keys that are hard to guess.
#[cfg(feature = "std")]
impl<const C: usize, const D: usize> Default for BuildSipHasher<C, D> {
    #[inline]
    fn default() -> Self {
        use std::{cell::Cell, hash::RandomState};

        thread_local! {
            static NEXT: Cell<(u64, u64)> = {
                let random = RandomState::new();
                Cell::new((random.hash_one(0), random.hash_one(1)))
            };
        }

        let (key0, key1) = NEXT.get();
        NEXT.set((key0.wrapping_add(1), key1));
        Self::with_keys(key0, key1)
    }
}

/// Doesn't show the keys, since these have to be secret.
impl<const C: usize, const D: usize> Debug for BuildSipHasher<C, D> {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("BuildSipHasher").finish_non_exhaustive()
    }
}

impl<const C: usize, const D: usize> BuildHasher for BuildSipHasher<C, D> {
    type Hasher = SipHasher<C, D>;

    #[inline]
    fn build_hasher(&self) -> SipHasher<C, D> {
        // These are defined by the algorithm.
        SipHasher {
            v0: self.key0 ^ 0x736F_6D65_7073_6575,
            v1: self.key1 ^ 0x646F_7261_6E64_6F6D,
            v2: self.key0 ^ 0x6C79_6765_6E65_7261,
            v3: self.key1 ^ 0x7465_6462_7974_6573,
            tail: 0,
            length: 0,
        }
    }
}
