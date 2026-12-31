//! Ordered maps, abstracted over the way they store their entries.
//!
//! The common functionality is defined by [`OrderedMap`], which has to be in
//! scope in order to use it.

mod errors;
pub use errors::*;

mod traits;
pub use traits::*;
