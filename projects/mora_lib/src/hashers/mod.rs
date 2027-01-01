//! Hashers with a stable layout.
//!
//! [`MixHasher`] is fast, but not cryptographically secure. [`SipHasher`] gives
//! the same results as hashers in the standard library do. They are created by
//! [`BuildMixHasher`] and [`BuildSipHasher`] respectively, and these are what
//! hash maps should be given.

mod mix_hasher;
pub use mix_hasher::*;

mod sip_hasher;
pub use sip_hasher::*;
