//! Hash maps, abstracted over the way they store their entries.
//!
//! The common functionality is defined by [`HashMap`], which has to be in scope
//! in order to use it. [`FlatHashMap`] is an implementation of it with a stable
//! layout.

mod errors;
pub use errors::*;

mod traits;
pub use traits::*;

mod group;
mod raw_table;

mod flat_hash_map;
pub use flat_hash_map::*;

#[cfg(feature = "std")]
mod std_hashmap;
