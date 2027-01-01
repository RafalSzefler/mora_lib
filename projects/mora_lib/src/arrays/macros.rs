//! Macros for definitions that are shared by all arrays.

/// Defines an array struct, whose last generic parameter is `TAllocator`. It
/// defaults to `Global` if the `std` feature is enabled.
///
/// The struct has to be defined twice, because `#[stable_repr]` doesn't
/// support `#[cfg]` on generic parameters.
macro_rules! define_array {
    (
        $( #[$meta: meta] )*
        pub struct $name: ident < TItem $( , const $n: ident : usize )? > {
            $( $field: ident : $ty: ty ),+ $(,)?
        }
    ) => {
        #[cfg(feature = "std")]
        $( #[$meta] )*
        pub struct $name<TItem, $( const $n: usize, )? TAllocator: core::alloc::Allocator = std::alloc::Global> {
            $( $field: $ty ),+
        }

        #[cfg(not(feature = "std"))]
        $( #[$meta] )*
        pub struct $name<TItem, $( const $n: usize, )? TAllocator: core::alloc::Allocator> {
            $( $field: $ty ),+
        }
    };
}

/// Implements std traits that depend only on [`Array`](super::Array).
macro_rules! impl_slice_traits {
    ( $name: ident < TItem $( , const $n: ident : usize )? > ) => {
        impl<TItem, $( const $n: usize, )? TAllocator: core::alloc::Allocator> AsRef<[TItem]>
            for $name<TItem, $( $n, )? TAllocator>
        {
            #[inline]
            fn as_ref(&self) -> &[TItem] {
                $crate::arrays::Array::as_slice(self)
            }
        }

        impl<TItem, $( const $n: usize, )? TAllocator: core::alloc::Allocator> AsMut<[TItem]>
            for $name<TItem, $( $n, )? TAllocator>
        {
            #[inline]
            fn as_mut(&mut self) -> &mut [TItem] {
                $crate::arrays::Array::as_mut_slice(self)
            }
        }

        impl<TItem: core::fmt::Debug, $( const $n: usize, )? TAllocator: core::alloc::Allocator> core::fmt::Debug
            for $name<TItem, $( $n, )? TAllocator>
        {
            fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                f.debug_list().entries($crate::arrays::Array::as_slice(self)).finish()
            }
        }
    };
}
