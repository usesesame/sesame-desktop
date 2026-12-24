use std::alloc::{GlobalAlloc, Layout, System};
use std::mem::MaybeUninit;

pub struct WipingAllocator<A = System>(pub A);

unsafe fn wipe(ptr: *mut u8, len: usize) {
    let bytes = unsafe { std::slice::from_raw_parts_mut(ptr.cast::<MaybeUninit<u8>>(), len) };
    let (head, words, tail) = unsafe { bytes.align_to_mut::<MaybeUninit<u64>>() };
    for byte in head.iter_mut().chain(tail) {
        unsafe { std::ptr::write_volatile(byte, MaybeUninit::new(0)) };
    }
    for word in words {
        unsafe { std::ptr::write_volatile(word, MaybeUninit::new(0)) };
    }
}

unsafe impl<A: GlobalAlloc> GlobalAlloc for WipingAllocator<A> {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        unsafe { self.0.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        unsafe { self.0.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe {
            wipe(ptr, layout.size());
            self.0.dealloc(ptr, layout);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[derive(Default)]
    struct Freed(RefCell<Vec<Vec<u8>>>);

    unsafe impl GlobalAlloc for Freed {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            unsafe { System.alloc_zeroed(layout) }
        }

        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            unsafe {
                let bytes = std::slice::from_raw_parts(ptr, layout.size());
                self.0.borrow_mut().push(bytes.to_vec());
                System.dealloc(ptr, layout);
            }
        }
    }

    #[test]
    fn memory_is_wiped_before_it_is_given_back() {
        for align in [1, 2, 8, 64] {
            for size in [1, 7, 8, 9, 63, 4096, 100_003] {
                let allocator = WipingAllocator(Freed::default());
                let layout = Layout::from_size_align(size, align).unwrap();
                unsafe {
                    let ptr = allocator.alloc(layout);
                    ptr.write_bytes(0xA5, size);
                    allocator.dealloc(ptr, layout);
                }
                assert_eq!(*allocator.0 .0.borrow(), [vec![0; size]]);
            }
        }
    }

    #[test]
    fn growing_and_shrinking_keep_the_value_and_wipe_the_old_place() {
        let allocator = WipingAllocator(Freed::default());
        let layout = Layout::from_size_align(24, 8).unwrap();
        unsafe {
            let first = allocator.alloc(layout);
            first.write_bytes(0xA5, 24);
            let grown = allocator.realloc(first, layout, 200);
            assert_eq!(std::slice::from_raw_parts(grown, 24), [0xA5; 24]);
            let layout = Layout::from_size_align(200, 8).unwrap();
            let shrunk = allocator.realloc(grown, layout, 5);
            assert_eq!(std::slice::from_raw_parts(shrunk, 5), [0xA5; 5]);
            allocator.dealloc(shrunk, Layout::from_size_align(5, 8).unwrap());
        }
        assert_eq!(
            *allocator.0 .0.borrow(),
            [vec![0; 24], vec![0; 200], vec![0; 5]]
        );
    }
}
