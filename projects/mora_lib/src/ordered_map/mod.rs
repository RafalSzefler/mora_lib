//! Ordered maps, abstracted over the way they store their entries.
//!
//! The common functionality is defined by [`OrderedMap`], which has to be in
//! scope in order to use it. [`BTreeMap`] is an implementation of it with a
//! stable layout.

mod errors;
pub use errors::*;

mod traits;
pub use traits::*;

mod btree;
pub use btree::*;

#[cfg(feature = "std")]
mod std_btree_map;
