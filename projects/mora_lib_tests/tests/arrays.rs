use std::{
    alloc::{AllocError, Allocator, Global, Layout},
    cell::Cell,
    panic::{AssertUnwindSafe, catch_unwind},
    ptr::NonNull,
    rc::Rc,
};

use mora_lib::{
    arrays::{AllocationError, Array, DynamicArray, FixedArray, InlineArray, PushError},
    primitives::Length,
    stable_repr::StableRepr,
};

fn length(value: u32) -> Length {
    Length::new(value).unwrap()
}

/// Counts allocations, and fails once `budget` of them is used.
struct TestAllocator {
    budget: Cell<usize>,
    allocations: Cell<usize>,
    live: Cell<usize>,
}

impl TestAllocator {
    fn new(budget: usize) -> Self {
        Self {
            budget: Cell::new(budget),
            allocations: Cell::new(0),
            live: Cell::new(0),
        }
    }
}

// `grow` uses the default implementation: allocate, copy and deallocate.
unsafe impl Allocator for TestAllocator {
    fn allocate(&self, layout: Layout) -> Result<NonNull<[u8]>, AllocError> {
        assert_ne!(layout.size(), 0);
        self.budget.set(self.budget.get().checked_sub(1).ok_or(AllocError)?);
        self.allocations.set(self.allocations.get() + 1);
        self.live.set(self.live.get() + layout.size());
        Global.allocate(layout)
    }

    unsafe fn deallocate(&self, ptr: NonNull<u8>, layout: Layout) {
        self.live.set(self.live.get() - layout.size());
        unsafe { Global.deallocate(ptr, layout) };
    }
}

/// Runs `$check` for each kind of array, with room for at least 100 elements.
macro_rules! for_each_array {
    ($allocator: expr, $check: expr) => {
        $check(DynamicArray::new_in($allocator));
        $check(InlineArray::<_, 0, _>::new_in($allocator));
        $check(InlineArray::<_, 3, _>::new_in($allocator));
        $check(InlineArray::<_, 100, _>::new_in($allocator));
        $check(FixedArray::with_capacity_in(length(100), $allocator));
    };
}

#[test]
fn behaves_like_vec() {
    fn check(mut array: impl Array<Item = String>) {
        let mut model = Vec::new();
        for round in 1..=4 {
            for i in 0..25 * round {
                array.push(i.to_string());
                model.push(i.to_string());
                assert_eq!(array.as_slice(), model);
                assert_eq!(array.len().into_usize(), model.len());
                assert!(array.len() <= array.capacity());
            }
            array.as_mut_slice()[3].push('!');
            model[3].push('!');
            for _ in 0..15 {
                assert_eq!(array.pop(), model.pop().unwrap());
            }
            let capacity = array.capacity();
            array.truncate(length(200));
            assert_eq!(array.as_slice(), model);
            array.truncate(length(5));
            model.truncate(5);
            assert_eq!(array.as_slice(), model);
            array.clear();
            model.clear();
            assert!(array.is_empty());
            assert_eq!(array.try_pop(), None);
            assert_eq!(array.capacity(), capacity);
        }
    }

    let allocator = TestAllocator::new(usize::MAX);
    for_each_array!(&allocator, check);
    assert_eq!(allocator.live.get(), 0);
}

#[test]
fn pushes_arrays_and_slices() {
    fn check(mut array: impl Array<Item = String>) {
        let strings = |values: &[&str]| values.iter().map(ToString::to_string).collect::<Vec<_>>();
        array.try_push_array([]).unwrap();
        array.try_push_slice(&[]).unwrap();
        assert!(array.is_empty());

        array.push("a".to_owned());
        array.try_push_array(["b", "c", "d"].map(str::to_owned)).unwrap();
        let source = strings(&["e", "f"]);
        array.try_push_slice(&source).unwrap();
        assert_eq!(source, ["e", "f"]);
        array.push("g".to_owned());
        assert_eq!(array.as_slice(), ["a", "b", "c", "d", "e", "f", "g"]);

        // Fills up `FixedArray` exactly.
        array.try_push_slice(&vec!["x".to_owned(); 93]).unwrap();
        assert_eq!(array.len(), length(100));
        assert!(array.as_slice()[7..].iter().all(|item| item == "x"));
    }

    let allocator = TestAllocator::new(usize::MAX);
    for_each_array!(&allocator, check);
    assert_eq!(allocator.live.get(), 0);
}

#[test]
fn failed_bulk_push_leaves_array_intact() {
    fn check(mut array: impl Array<Item = Rc<u8>>) {
        array.push(Rc::new(0));
        // There is room for one more element, but not for two.
        assert_eq!(array.capacity(), length(2));
        let item = Rc::new(1);

        let values = [item.clone(), item.clone()];
        assert_eq!(array.try_push_slice(&values), Err(PushError { value: &values[..] }));
        assert_eq!(Rc::strong_count(&item), 3);
        let error = array.try_push_array(values).unwrap_err();
        assert_eq!(Rc::strong_count(&item), 3);
        assert_eq!(error.value, [item.clone(), item.clone()]);

        assert_eq!(array.as_slice(), [Rc::new(0)]);
        array.try_push_array([item]).unwrap();
        assert_eq!(array.as_slice(), [Rc::new(0), Rc::new(1)]);
    }

    check(DynamicArray::with_capacity_in(length(2), TestAllocator::new(1)));
    check(InlineArray::<_, 2, _>::new_in(TestAllocator::new(0)));
    check(InlineArray::<_, 0, _>::with_capacity_in(
        length(2),
        TestAllocator::new(1),
    ));
    check(FixedArray::with_capacity_in(length(2), Global));
}

#[test]
fn panic_in_item_clone_leaves_array_intact() {
    #[derive(Debug)]
    struct Item(Rc<()>, bool);

    impl Clone for Item {
        fn clone(&self) -> Self {
            assert!(!self.1, "expected panic");
            Self(self.0.clone(), false)
        }
    }

    fn check(mut array: impl Array<Item = Item>) {
        let counter = Rc::new(());
        let values = [false, false, true, false].map(|panics| Item(counter.clone(), panics));
        array.try_push_slice(&values[..2]).unwrap();
        assert!(catch_unwind(AssertUnwindSafe(|| array.try_push_slice(&values).is_ok())).is_err());
        assert_eq!(array.len(), length(2));
        assert_eq!(Rc::strong_count(&counter), 1 + 4 + 2);
        drop(array);
        assert_eq!(Rc::strong_count(&counter), 1 + 4);
    }

    let allocator = TestAllocator::new(usize::MAX);
    for_each_array!(&allocator, check);
    assert_eq!(allocator.live.get(), 0);
}

#[test]
fn bulk_push_of_zero_sized_items_respects_max_length() {
    fn check(mut array: impl Array<Item = ()>) {
        array.try_push_array([(); 60]).unwrap();
        array.try_push_slice(&[(); 40]).unwrap();
        assert_eq!(array.len(), length(100));
        assert!(array.try_push_array([(); Length::MAX.into_usize()]).is_err());
        assert!(array.try_push_slice(&[(); usize::MAX]).is_err());
        assert_eq!(array.len(), length(100));
    }

    let allocator = TestAllocator::new(0);
    for_each_array!(&allocator, check);
}

#[test]
fn array_is_dyn_compatible() {
    let mut array = DynamicArray::new_in(Global);
    let dynamic: &mut dyn Array<Item = u8> = &mut array;
    dynamic.try_push_slice(&[1, 2]).unwrap();
    assert_eq!(dynamic.as_slice(), [1, 2]);
}

#[test]
fn items_are_dropped_once() {
    fn check(mut array: impl Array<Item = Rc<()>>) {
        let item = Rc::new(());
        for _ in 0..50 {
            array.push(item.clone());
        }
        drop(array.pop());
        assert_eq!(Rc::strong_count(&item), 50);
        array.truncate(length(20));
        assert_eq!(Rc::strong_count(&item), 21);
        drop(array);
        assert_eq!(Rc::strong_count(&item), 1);
    }

    for_each_array!(Global, check);
}

#[test]
fn panic_in_item_drop_does_not_leak() {
    struct Item(Rc<Cell<usize>>, bool);

    impl Drop for Item {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
            assert!(!self.1, "expected panic");
        }
    }

    fn check(mut array: impl Array<Item = Item>) {
        let drops = Rc::new(Cell::new(0));
        for i in 0..10 {
            array.push(Item(drops.clone(), i == 1 || i == 7));
        }
        assert!(catch_unwind(AssertUnwindSafe(|| array.truncate(length(5)))).is_err());
        assert_eq!(array.len(), length(5));
        assert_eq!(drops.get(), 5);
        assert!(catch_unwind(AssertUnwindSafe(|| drop(array))).is_err());
        assert_eq!(drops.get(), 10);
    }

    let allocator = TestAllocator::new(usize::MAX);
    for_each_array!(&allocator, check);
    assert_eq!(allocator.live.get(), 0);
}

#[test]
fn zero_sized_items_do_not_allocate() {
    fn check(mut array: impl Array<Item = ()>) {
        for _ in 0..100 {
            array.push(());
        }
        assert_eq!(array.as_slice().len(), 100);
        array.pop();
        assert_eq!(array.len(), length(99));
    }

    let allocator = TestAllocator::new(0);
    for_each_array!(&allocator, check);
}

#[test]
fn over_aligned_items_are_aligned() {
    #[derive(Debug, PartialEq)]
    #[repr(align(64))]
    struct Aligned(u8);

    fn check(mut array: impl Array<Item = Aligned>) {
        for i in 0..100 {
            array.push(Aligned(i));
            assert!(array.as_slice().as_ptr().is_aligned());
        }
        assert_eq!(array.pop(), Aligned(99));
    }

    for_each_array!(Global, check);
}

#[test]
fn pop_panics_on_empty() {
    fn check(mut array: impl Array<Item = u8>) {
        assert!(catch_unwind(AssertUnwindSafe(|| array.pop())).is_err());
        assert!(array.is_empty());
    }

    for_each_array!(Global, check);
}

#[test]
fn dynamic_array_doubles_capacity() {
    let allocator = TestAllocator::new(usize::MAX);
    let mut array = DynamicArray::with_capacity_in(length(5), &allocator);
    let mut capacities = vec![array.capacity().into_u32()];
    for i in 0..41 {
        array.push(i);
        if *capacities.last().unwrap() != array.capacity().into_u32() {
            capacities.push(array.capacity().into_u32());
        }
    }
    assert_eq!(capacities, [5, 10, 20, 40, 80]);
    assert_eq!(allocator.allocations.get(), 5);
}

#[test]
fn reserve_prevents_reallocations() {
    let allocator = TestAllocator::new(2);
    let mut dynamic = DynamicArray::new_in(&allocator);
    let mut inline = InlineArray::<_, 4, _>::new_in(&allocator);
    inline.reserve(length(4));
    assert!(inline.is_inlined());
    dynamic.reserve(length(50));
    inline.reserve(length(50));
    for i in 0..50 {
        dynamic.push(i);
        inline.push(i);
    }
    assert_eq!(dynamic.as_slice(), inline.as_slice());
    assert_eq!(allocator.allocations.get(), 2);
}

#[test]
fn inline_array_allocates_only_above_n() {
    let allocator = TestAllocator::new(1);
    let mut array = InlineArray::<_, 4, _>::with_capacity_in(length(2), &allocator);
    for i in 0..4 {
        array.push(i.to_string());
    }
    assert!(array.is_inlined());
    assert_eq!(allocator.allocations.get(), 0);

    // Inlined elements move together with the struct.
    let mut array = std::hint::black_box(array);
    assert_eq!(array.as_slice(), ["0", "1", "2", "3"]);

    array.push("4".to_owned());
    assert!(!array.is_inlined());
    assert_eq!(array.capacity(), length(8));
    assert_eq!(array.as_slice(), ["0", "1", "2", "3", "4"]);
    array.clear();
    assert!(!array.is_inlined());
    drop(array);
    assert_eq!(allocator.live.get(), 0);

    let array = InlineArray::<u8, 4, _>::with_capacity_in(length(5), Global);
    assert!(!array.is_inlined());
    assert_eq!(array.capacity(), length(5));
}

#[test]
fn fixed_array_does_not_grow() {
    let allocator = TestAllocator::new(1);
    let mut array = FixedArray::with_capacity_in(length(2), &allocator);
    array.push("a".to_owned());
    array.push("b".to_owned());
    assert!(array.is_full());
    let error = array.try_push("c".to_owned()).unwrap_err();
    assert_eq!(error, PushError { value: "c".to_owned() });
    assert!(catch_unwind(AssertUnwindSafe(|| array.push("d".to_owned()))).is_err());
    assert_eq!(array.as_slice(), ["a", "b"]);
    assert_eq!(array.pop(), "b");
    array.push("e".to_owned());
    assert_eq!(array.as_slice(), ["a", "e"]);

    let mut empty = FixedArray::with_capacity_in(Length::ZERO, Global);
    assert!(empty.try_push(1).is_err());
}

#[test]
fn failed_allocation_leaves_array_intact() {
    fn check(mut array: impl Array<Item = String>) {
        while !array.is_full() || array.is_empty() {
            array.push("x".to_owned());
        }
        let len = array.len();
        assert_eq!(array.try_push("y".to_owned()).unwrap_err().value, "y");
        assert_eq!(array.len(), len);
        assert!(array.as_slice().iter().all(|item| item == "x"));
    }

    check(DynamicArray::new_in(TestAllocator::new(1)));
    check(InlineArray::<_, 2, _>::new_in(TestAllocator::new(0)));
    check(InlineArray::<_, 0, _>::new_in(TestAllocator::new(1)));
}

#[test]
fn allocation_errors_are_reported() {
    let failing = || TestAllocator::new(0);
    let out_of_memory = AllocationError::OutOfMemory;
    let one = length(1);
    assert_eq!(
        DynamicArray::<u8, _>::try_with_capacity_in(one, failing()).err(),
        Some(out_of_memory)
    );
    assert_eq!(
        FixedArray::<u8, _>::try_with_capacity_in(one, failing()).err(),
        Some(out_of_memory)
    );
    assert_eq!(
        InlineArray::<u8, 0, _>::try_with_capacity_in(one, failing()).err(),
        Some(out_of_memory)
    );

    // Zero-sized items, so that nothing is actually allocated.
    let mut dynamic = DynamicArray::with_capacity_in(Length::MAX, Global);
    dynamic.push(());
    assert_eq!(dynamic.try_reserve(Length::MAX), Err(AllocationError::CapacityOverflow));
    let mut inline = InlineArray::<_, 1, _>::new_in(Global);
    inline.push(());
    assert_eq!(inline.try_reserve(Length::MAX), Err(AllocationError::CapacityOverflow));
}

#[test]
fn arrays_convert_to_slices() {
    fn check<TArray: Array<Item = i32> + AsRef<[i32]> + AsMut<[i32]>>(mut array: TArray) {
        assert!(array.as_ref().is_empty());
        array.push(2);
        array.push(1);
        array.as_mut().sort_unstable();
        array.as_mut()[0] += 10;
        assert_eq!(array.as_ref(), [11, 2]);
        assert_eq!(array.as_slice(), [11, 2]);
    }

    for_each_array!(Global, check);
}

#[test]
fn debug_prints_items() {
    fn check<TArray: Array<Item = i32> + std::fmt::Debug>(mut array: TArray) {
        array.push(5);
        array.push(6);
        assert_eq!(format!("{array:?}"), "[5, 6]");
    }

    for_each_array!(Global, check);
}

#[test]
fn arrays_are_send_and_sync() {
    fn check<T: Send + Sync>(_: T) {}
    check(DynamicArray::<u8, _>::new_in(Global));
    check(InlineArray::<u8, 2, _>::new_in(Global));
    check(FixedArray::<u8, _>::with_capacity_in(length(1), Global));
}

#[test]
fn layout_is_stable() {
    /// A zero-sized allocator, that is `StableRepr`.
    #[mora_lib::macros::stable_repr]
    struct Allocator0;

    unsafe impl Allocator for Allocator0 {
        fn allocate(&self, layout: Layout) -> Result<NonNull<[u8]>, AllocError> {
            Global.allocate(layout)
        }

        unsafe fn deallocate(&self, ptr: NonNull<u8>, layout: Layout) {
            unsafe { Global.deallocate(ptr, layout) };
        }
    }

    const fn size<T: StableRepr>() -> usize {
        let () = T::CHECK;
        size_of::<T>()
    }

    let pointer = size_of::<usize>();
    assert_eq!(size::<DynamicArray<u32, Allocator0>>(), pointer + 8);
    assert_eq!(size::<FixedArray<u32, Allocator0>>(), pointer + 8);
    assert_eq!(size::<InlineArray<u8, 4, Allocator0>>(), pointer + 8);
    assert_eq!(size::<InlineArray<u32, 4, Allocator0>>(), 16 + 8);
}

#[cfg(feature = "std")]
#[test]
fn global_is_the_default_allocator() {
    fn check<T: Array<Item = u8> + StableRepr>(mut array: T) {
        let () = T::CHECK;
        array.push(1);
        assert_eq!(array.as_slice(), [1]);
    }

    check(DynamicArray::<u8>::new());
    check(DynamicArray::<u8>::default());
    check(DynamicArray::<u8>::with_capacity(length(1)));
    check(InlineArray::<u8, 2>::new());
    check(InlineArray::<u8, 2>::default());
    check(InlineArray::<u8, 2>::with_capacity(length(3)));
    check(FixedArray::<u8>::with_capacity(length(1)));
}
