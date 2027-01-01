//! A fast hasher based on folded multiplication.

use core::hash::{BuildHasher, Hasher};

use mora_lib_macros::stable_repr;

/// An odd constant without any structure: digits of the fractional part of pi.
const MULTIPLIER: u64 = 0x243F_6A88_85A3_08D3;
/// More constants like [`MULTIPLIER`]: the next digits of pi.
const SECRETS: [u64; 4] = [
    0x1319_8A2E_0370_7345,
    0xA409_3822_299F_31D1,
    0x082E_FA98_EC4E_6C89,
    0x4528_21E6_38D0_1377,
];

/// Inputs longer than that are hashed in [`SECRETS`]`.len()` independent lanes.
const LONG: usize = 64;

/// Multiplies and folds the 128-bit result, so that all bits of it depend on all
/// bits of the arguments.
#[inline(always)]
#[allow(clippy::cast_possible_truncation)]
const fn mix(a: u64, b: u64) -> u64 {
    let product = (a as u128) * (b as u128);
    (product as u64) ^ ((product >> 64) as u64)
}

/// Reads 8 bytes at the given offset as a little-endian integer.
///
/// # Safety
///
/// `offset + 8` must not be greater than `bytes.len()`.
#[inline(always)]
unsafe fn read_u64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(unsafe { bytes.as_ptr().add(offset).cast::<[u8; 8]>().read() })
}

/// Reads 4 bytes at the given offset as a little-endian integer.
///
/// # Safety
///
/// `offset + 4` must not be greater than `bytes.len()`.
#[inline(always)]
unsafe fn read_u32(bytes: &[u8], offset: usize) -> u64 {
    u64::from(u32::from_le_bytes(unsafe {
        bytes.as_ptr().add(offset).cast::<[u8; 4]>().read()
    }))
}

/// A fast hasher based on folded multiplication, just like `absl::Hash`. Created
/// by [`BuildMixHasher`].
///
/// It is not cryptographically secure.
#[derive(Debug, Clone)]
#[stable_repr(root=crate, repr=transparent)]
#[must_use]
pub struct MixHasher {
    state: u64,
}

impl MixHasher {
    /// Hashes more than [`LONG`] bytes.
    #[inline(never)]
    fn write_long(&mut self, bytes: &[u8]) {
        let mut lanes = SECRETS.map(|secret| self.state ^ secret);
        // The last block is shorter or equal, and handled by the caller.
        let mut rest = bytes;
        while rest.len() > LONG {
            for (idx, lane) in lanes.iter_mut().enumerate() {
                let (low, high) = unsafe { (read_u64(rest, 16 * idx), read_u64(rest, 16 * idx + 8)) };
                *lane = mix(low ^ *lane, high ^ SECRETS[idx]);
            }
            rest = &rest[LONG..];
        }
        self.state = mix(lanes[0] ^ lanes[1].rotate_left(23), MULTIPLIER)
            .wrapping_add(mix(lanes[2] ^ lanes[3].rotate_left(23), SECRETS[0]));
        self.write_medium(rest, unsafe { bytes.last_chunk().unwrap_unchecked() });
    }

    /// Hashes `bytes`, except that the last 16 of these are passed separately,
    /// since they may start before `bytes` do.
    #[inline(always)]
    fn write_medium(&mut self, mut bytes: &[u8], last: &[u8; 16]) {
        while bytes.len() > 16 {
            let (low, high) = unsafe { (read_u64(bytes, 0), read_u64(bytes, 8)) };
            self.write_pair(low, high);
            bytes = &bytes[16..];
        }
        let (low, high) = unsafe { (read_u64(last, 0), read_u64(last, 8)) };
        self.write_pair(low, high);
    }

    /// Hashes 16 bytes, given as two integers.
    #[inline(always)]
    const fn write_pair(&mut self, low: u64, high: u64) {
        self.state = mix(low ^ self.state, high ^ SECRETS[1]);
    }
}

impl Hasher for MixHasher {
    #[inline(always)]
    fn finish(&self) -> u64 {
        self.state
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let len = bytes.len();
        // Reads below overlap, and so the length has to be hashed too.
        self.state = self.state.wrapping_add((len as u64).wrapping_mul(SECRETS[2]));
        if len > LONG {
            self.write_long(bytes);
        } else if let Some(last) = bytes.last_chunk() {
            self.write_medium(bytes, last);
        } else if len >= 8 {
            let (low, high) = unsafe { (read_u64(bytes, 0), read_u64(bytes, len - 8)) };
            self.write_pair(low, high);
        } else if len >= 4 {
            let (low, high) = unsafe { (read_u32(bytes, 0), read_u32(bytes, len - 4)) };
            self.write_u64(low | (high << 32));
        } else if len > 0 {
            let [first, middle, last] = [bytes[0], bytes[len / 2], bytes[len - 1]].map(u64::from);
            self.write_u64(first | (middle << 8) | (last << 16));
        }
    }

    #[inline(always)]
    fn write_u8(&mut self, value: u8) {
        self.write_u64(u64::from(value));
    }

    #[inline(always)]
    fn write_u16(&mut self, value: u16) {
        self.write_u64(u64::from(value));
    }

    #[inline(always)]
    fn write_u32(&mut self, value: u32) {
        self.write_u64(u64::from(value));
    }

    #[inline(always)]
    fn write_u64(&mut self, value: u64) {
        self.state = mix(self.state ^ value, MULTIPLIER);
    }

    #[inline(always)]
    #[allow(clippy::cast_possible_truncation)]
    fn write_u128(&mut self, value: u128) {
        self.write_pair(value as u64, (value >> 64) as u64);
    }

    #[inline(always)]
    fn write_usize(&mut self, value: usize) {
        self.write_u64(value as u64);
    }
}

/// Creates [`MixHasher`]s: the counterpart of
/// [`RandomState`](https://doc.rust-lang.org/std/hash/struct.RandomState.html)
/// with a stable layout.
///
/// All hashers created by it start with the same seed. By default every
/// instance, except for clones, has a different one. It makes collisions hard to
/// come by accidentally, but not impossible to find for a determined attacker.
/// Use a different hasher if keys can't be trusted.
///
/// Without the `std` feature the default seeds are based only on addresses, and
/// so these may be the same each time the program is run.
#[derive(Debug, Clone)]
#[stable_repr(root=crate, repr=transparent)]
#[must_use]
pub struct BuildMixHasher {
    seed: u64,
}

impl BuildMixHasher {
    /// Creates an instance with a fixed seed.
    #[inline]
    pub const fn with_seed(seed: u64) -> Self {
        // Weak seeds, e.g. zero, are fine for users, but not for hashing.
        Self {
            seed: mix(seed ^ SECRETS[3], MULTIPLIER),
        }
    }
}

impl Default for BuildMixHasher {
    #[inline]
    fn default() -> Self {
        Self::with_seed(next_seed())
    }
}

impl BuildHasher for BuildMixHasher {
    type Hasher = MixHasher;

    #[inline(always)]
    fn build_hasher(&self) -> MixHasher {
        MixHasher { state: self.seed }
    }
}

/// Returns a seed that differs between calls. The first one in each thread is
/// random.
#[cfg(feature = "std")]
#[inline]
fn next_seed() -> u64 {
    use std::{cell::Cell, hash::RandomState};

    thread_local! {
        static NEXT: Cell<u64> = Cell::new(RandomState::new().build_hasher().finish());
    }

    // Falls back to a fixed seed while the thread is being destroyed.
    NEXT.try_with(|next| next.replace(next.get().wrapping_add(1)))
        .unwrap_or_default()
}

/// Returns a seed that differs between calls. It is random only if the system
/// randomizes addresses.
#[cfg(not(feature = "std"))]
#[inline]
fn next_seed() -> u64 {
    use core::sync::atomic::{AtomicUsize, Ordering};

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    // The address is random if the system supports that.
    let address = (&raw const NEXT).addr() as u64;
    let count = NEXT.fetch_add(1, Ordering::Relaxed) as u64;
    address.rotate_left(32) ^ count
}
