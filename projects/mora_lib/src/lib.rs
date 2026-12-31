#![deny(warnings)]
#![cfg_attr(docsrs, feature(doc_cfg))]
#![cfg_attr(docsrs, allow(unused_attributes))]
#![warn(clippy::all, clippy::pedantic)]
#![allow(clippy::inline_always)]
#![cfg_attr(not(feature = "std"), no_std)]

mod invariants;

#[doc(hidden)]
pub mod hidden;

pub mod macros {
    pub use mora_lib_macros::*;
}

pub mod arrays;
pub mod hash_map;
pub mod hashers;
pub mod ordered_map;
pub mod primitives;
pub mod stable_repr;
