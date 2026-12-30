//! Compares arrays from `mora_lib` with [`Vec`].
//!
//! Run everything with `cargo bench -p mora_lib_bench`, or only some of it by
//! passing a filter, e.g. `cargo bench -p mora_lib_bench -- push_growing`.
//! The HTML report is written to `target/criterion/report/index.html`.
#![deny(warnings)]
#![warn(clippy::all, clippy::pedantic)]
#![allow(clippy::inline_always)]

use std::hint::black_box;

use criterion::{
    BatchSize, BenchmarkGroup, BenchmarkId, Criterion, Throughput, criterion_group, criterion_main,
    measurement::WallTime,
};
use mora_lib::{
    arrays::{Array, DynamicArray, FixedArray, InlineArray},
    primitives::Length,
};

/// Numbers of elements. The smallest one fits in [`Inline`] without
/// allocating, the other ones don't. All are multiples of [`CHUNK`].
const SIZES: [usize; 3] = [8, 512, 16384];

/// The number of elements pushed at once by `push_array`.
const CHUNK: usize = 8;

type Inline<T> = InlineArray<T, 16>;

/// The common interface of [`Vec`] and arrays from `mora_lib`.
trait Subject<T> {
    const NAME: &'static str;

    fn with_capacity(capacity: usize) -> Self;
    fn push(&mut self, value: T);
    fn push_array<const N: usize>(&mut self, values: [T; N]);
    fn push_slice(&mut self, values: &[T])
    where
        T: Clone;
    fn pop(&mut self) -> Option<T>;
    fn clear(&mut self);
    fn as_slice(&self) -> &[T];
}

/// A [`Subject`] that doesn't need to know its capacity upfront.
trait Growable<T>: Subject<T> {
    fn new() -> Self;
}

impl<T> Subject<T> for Vec<T> {
    const NAME: &'static str = "Vec";

    #[inline(always)]
    fn with_capacity(capacity: usize) -> Self {
        Vec::with_capacity(capacity)
    }

    #[inline(always)]
    fn push(&mut self, value: T) {
        self.push(value);
    }

    #[inline(always)]
    fn push_array<const N: usize>(&mut self, values: [T; N]) {
        self.extend(values);
    }

    #[inline(always)]
    fn push_slice(&mut self, values: &[T])
    where
        T: Clone,
    {
        self.extend_from_slice(values);
    }

    #[inline(always)]
    fn pop(&mut self) -> Option<T> {
        self.pop()
    }

    #[inline(always)]
    fn clear(&mut self) {
        self.clear();
    }

    #[inline(always)]
    fn as_slice(&self) -> &[T] {
        self.as_slice()
    }
}

impl<T> Growable<T> for Vec<T> {
    #[inline(always)]
    fn new() -> Self {
        Vec::new()
    }
}

macro_rules! impl_subject {
    ( $ty: ident, $name: literal ) => {
        impl<T> Subject<T> for $ty<T> {
            const NAME: &'static str = $name;

            #[inline(always)]
            fn with_capacity(capacity: usize) -> Self {
                $ty::with_capacity(Length::try_from(capacity).unwrap())
            }

            #[inline(always)]
            fn push(&mut self, value: T) {
                Array::push(self, value);
            }

            #[inline(always)]
            fn push_array<const N: usize>(&mut self, values: [T; N]) {
                assert!(self.try_push_array(values).is_ok());
            }

            #[inline(always)]
            fn push_slice(&mut self, values: &[T])
            where
                T: Clone,
            {
                assert!(self.try_push_slice(values).is_ok());
            }

            #[inline(always)]
            fn pop(&mut self) -> Option<T> {
                self.try_pop()
            }

            #[inline(always)]
            fn clear(&mut self) {
                Array::clear(self);
            }

            #[inline(always)]
            fn as_slice(&self) -> &[T] {
                Array::as_slice(self)
            }
        }
    };
}

macro_rules! impl_growable {
    ( $ty: ident ) => {
        impl<T> Growable<T> for $ty<T> {
            #[inline(always)]
            fn new() -> Self {
                $ty::new()
            }
        }
    };
}

impl_subject!(DynamicArray, "DynamicArray");
impl_subject!(Inline, "InlineArray<16>");
impl_subject!(FixedArray, "FixedArray");
impl_growable!(DynamicArray);
impl_growable!(Inline);

type Group<'a> = BenchmarkGroup<'a, WallTime>;

/// Runs `$bench` in a group called `$name`, for each size and each of given
/// types.
macro_rules! compare {
    ( $c: expr, $name: literal, $bench: ident, [ $( $ty: ty ),+ $(,)? ] ) => {
        let mut group = $c.benchmark_group($name);
        for size in SIZES {
            group.throughput(Throughput::Elements(size as u64));
            $( $bench::<$ty>(&mut group, size); )+
        }
        group.finish();
    };
}

fn id<T, S: Subject<T>>(size: usize) -> BenchmarkId {
    BenchmarkId::new(S::NAME, size)
}

fn filled<S: Subject<u64>>(size: usize) -> S {
    let mut array = S::with_capacity(size);
    for value in 0..size as u64 {
        array.push(value);
    }
    array
}

/// Creates an array, pushes elements one by one, and drops it. Includes all
/// reallocations.
fn push_growing<S: Growable<u64>>(group: &mut Group<'_>, size: usize) {
    group.bench_function(id::<_, S>(size), |b| {
        b.iter(|| {
            let mut array = S::new();
            for value in 0..size as u64 {
                array.push(value);
            }
            black_box(&mut array);
        });
    });
}

/// Pushes elements one by one to an array with enough room. Doesn't allocate.
fn push_reserved<S: Subject<u64>>(group: &mut Group<'_>, size: usize) {
    let mut array = S::with_capacity(size);
    group.bench_function(id::<_, S>(size), |b| {
        b.iter(|| {
            let array = black_box(&mut array);
            array.clear();
            for value in 0..size as u64 {
                array.push(value);
            }
            black_box(array);
        });
    });
}

/// Pushes elements in chunks to an array with enough room. Doesn't allocate.
fn push_array<S: Subject<u64>>(group: &mut Group<'_>, size: usize) {
    let mut array = S::with_capacity(size);
    group.bench_function(id::<_, S>(size), |b| {
        b.iter(|| {
            let array = black_box(&mut array);
            array.clear();
            for value in 0..(size / CHUNK) as u64 {
                array.push_array([value; CHUNK]);
            }
            black_box(array);
        });
    });
}

/// Pushes all elements at once to an array with enough room. The array itself
/// doesn't allocate.
fn push_slice<T: Clone, S: Subject<T>>(group: &mut Group<'_>, values: &[T]) {
    let mut array = S::with_capacity(values.len());
    group.bench_function(id::<_, S>(values.len()), |b| {
        b.iter(|| {
            let array = black_box(&mut array);
            array.clear();
            array.push_slice(black_box(values));
            black_box(array);
        });
    });
}

fn push_slice_u64<S: Subject<u64>>(group: &mut Group<'_>, size: usize) {
    let values: Vec<u64> = (0..size as u64).collect();
    push_slice::<_, S>(group, &values);
}

/// Unlike with `u64`, this can't be a `memcpy`. Includes dropping elements
/// from the previous iteration.
fn push_slice_string<S: Subject<String>>(group: &mut Group<'_>, size: usize) {
    let values: Vec<String> = (0..size).map(|value| format!("value {value}")).collect();
    push_slice::<_, S>(group, &values);
}

/// Pops all elements one by one.
fn pop<S: Subject<u64>>(group: &mut Group<'_>, size: usize) {
    group.bench_function(id::<_, S>(size), |b| {
        b.iter_batched_ref(
            || filled::<S>(size),
            |array| {
                while let Some(value) = array.pop() {
                    black_box(value);
                }
            },
            BatchSize::SmallInput,
        );
    });
}

/// Reads elements one by one, getting the slice anew each time.
fn index<S: Subject<u64>>(group: &mut Group<'_>, size: usize) {
    let mut array = filled::<S>(size);
    group.bench_function(id::<_, S>(size), |b| {
        b.iter(|| {
            let mut sum = 0_u64;
            for index in 0..size {
                // Forces the array to be read again.
                let array = black_box(&mut array);
                sum = sum.wrapping_add(array.as_slice()[index]);
            }
            sum
        });
    });
}

fn arrays(c: &mut Criterion) {
    compare!(c, "push_growing", push_growing, [Vec<u64>, DynamicArray<u64>, Inline<u64>]);
    compare!(c, "push_reserved", push_reserved, [Vec<u64>, DynamicArray<u64>, Inline<u64>, FixedArray<u64>]);
    compare!(c, "push_array", push_array, [Vec<u64>, DynamicArray<u64>, Inline<u64>, FixedArray<u64>]);
    compare!(c, "push_slice_u64", push_slice_u64, [Vec<u64>, DynamicArray<u64>, Inline<u64>, FixedArray<u64>]);
    compare!(
        c,
        "push_slice_string",
        push_slice_string,
        [Vec<String>, DynamicArray<String>, Inline<String>, FixedArray<String>]
    );
    compare!(c, "pop", pop, [Vec<u64>, DynamicArray<u64>, Inline<u64>, FixedArray<u64>]);
    compare!(c, "index", index, [Vec<u64>, DynamicArray<u64>, Inline<u64>, FixedArray<u64>]);
}

criterion_group!(benches, arrays);
criterion_main!(benches);
