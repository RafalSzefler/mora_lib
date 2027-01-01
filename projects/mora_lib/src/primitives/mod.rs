//! Basic types with a stable layout, that other modules are built from.
//!
//! * [`StableOption`] and [`StableResult`] - counterparts of [`Option`] and
//!   [`Result`],
//! * [`KVP`] - a key-value pair, the counterpart of a two-element tuple,
//! * [`Length`] - the length of a collection,
//! * [`PowerOfTwo32`] and [`PowerOfTwo64`] - powers of two, or zero.

mod length;
pub use length::*;

mod stable_option;
pub use stable_option::*;

mod stable_result;
pub use stable_result::*;

mod kvp;
pub use kvp::*;

mod power_of_two;
pub use power_of_two::*;
