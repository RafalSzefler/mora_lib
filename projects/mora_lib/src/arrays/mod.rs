//! Growable and fixed-capacity arrays with a stable layout, generic over the
//! allocator.
//!
//! All of them implement [`Array`], which has to be in scope in order to use
//! the common functionality, e.g. pushing and popping.

#[macro_use]
mod macros;

mod raw;

mod errors;
pub use errors::*;

mod array;
pub use array::*;

mod dynamic_array;
pub use dynamic_array::*;

mod inline_array;
pub use inline_array::*;

mod fixed_array;
pub use fixed_array::*;
