//! The B-tree, and the map based on it.

// Const parameters are named the same way as type parameters.
#![allow(non_upper_case_globals)]

mod node;
mod raw_tree;

mod btree_map;
pub use btree_map::*;
