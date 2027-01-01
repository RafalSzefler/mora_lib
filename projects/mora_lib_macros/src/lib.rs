//! Procedural macros for `mora_lib`.
//!
//! These are reexported from `mora_lib::macros`, and there is no need to depend on
//! this crate directly.

#![deny(warnings)]
#![cfg_attr(docsrs, feature(doc_cfg))]
#![cfg_attr(docsrs, allow(unused_attributes))]
#![warn(clippy::all, clippy::pedantic)]

mod stable_repr;

use proc_macro::TokenStream;

/// Adds `#[repr(C)]` (or another one, see below) to a struct or an enum, and implements `StableRepr` for it.
/// Fails to compile if any of the fields is not `StableRepr`. Every type
/// parameter gets an additional `StableRepr` bound on the generated impl.
///
/// Accepts two optional keyword arguments, in any order:
/// * `root` - the path to `mora_lib`, `::mora_lib` by default,
/// * `repr` - `C` (the default), `transparent` (structs only), or one of
///   `u8`, `i8`, `u32`, `i32`, `u64`, `i64` (enums only).
///
/// So `#[stable_repr]` is the same as `#[stable_repr(root=::mora_lib, repr=C)]`.
#[proc_macro_attribute]
pub fn stable_repr(attr: TokenStream, item: TokenStream) -> TokenStream {
    stable_repr::stable_repr_impl(attr.into(), item.into())
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}
