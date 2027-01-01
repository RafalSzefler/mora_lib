//! Collections and primitives with a stable memory layout.
//!
//! The layout of most types from the standard library is unspecified, and so they
//! can't be safely shared between binaries that are compiled separately. Types
//! from this crate have one of the well-defined representations instead, e.g.
//! `#[repr(C)]`. This property is expressed by the
//! [`StableRepr`](stable_repr::StableRepr) trait, which can be implemented for
//! other types with the [`#[stable_repr]`](macros::stable_repr) attribute.
//!
//! # Modules
//!
//! * [`arrays`] - growable and fixed-capacity arrays,
//! * [`hash_map`] - hash maps,
//! * [`ordered_map`] - maps ordered by keys,
//! * [`hashers`] - hashers to be used with hash maps,
//! * [`primitives`] - basic building blocks, e.g. counterparts of [`Option`] and
//!   [`Result`],
//! * [`stable_repr`] - the [`StableRepr`](stable_repr::StableRepr) trait,
//! * [`macros`] - the attribute that implements it.
//!
//! # Features
//!
//! The crate is `no_std` by default. The `std` feature, disabled by default,
//! enables integration with the standard library, e.g. `Global` as the default
//! allocator of collections, and implementations of map traits for the standard
//! maps.

#![deny(warnings)]
#![cfg_attr(docsrs, feature(doc_cfg))]
#![cfg_attr(docsrs, allow(unused_attributes))]
#![warn(clippy::all, clippy::pedantic)]
#![allow(clippy::inline_always)]
#![cfg_attr(not(feature = "std"), no_std)]

mod invariants;

#[doc(hidden)]
pub mod hidden;

/// Procedural macros, reexported from `mora_lib_macros`.
pub mod macros {
    pub use mora_lib_macros::*;
}

pub mod arrays;
pub mod hash_map;
pub mod hashers;
pub mod ordered_map;
pub mod primitives;
pub mod stable_repr;
