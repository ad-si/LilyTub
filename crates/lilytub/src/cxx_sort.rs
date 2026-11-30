//! The sorting and heap algorithms of LLVM's libc++, as in the headers of
//! the libc++ 21 the reference LilyPond binary is built with
//! (`__algorithm/sort.h`, `stable_sort.h`, `partial_sort.h`, `sift_down.h`,
//! `make_heap.h`, `push_heap.h`, `pop_heap.h`, `sort_heap.h` of the macOS
//! 26.5 SDK). libc++ is part of the LLVM Project, under the Apache License
//! v2.0 with LLVM Exceptions (`LICENSE-LLVM.txt` in this crate).
//!
//! `std::sort` is not stable: the order in which it leaves elements that
//! compare equal depends on the algorithm, and upstream's output depends on
//! that order (e.g. the order of the stencils of grobs on the same layer in
//! `System::get_paper_system`).  The functions here make exactly the moves
//! and the comparisons libc++ makes, in the same order, so that both the
//! permutation and the side effects of the comparisons (property reads
//! that run callbacks) are the same.  `std::stable_sort` has a unique
//! result, but its comparisons are reproduced as well.
//!
//! Comparisons can fail (they may run Scheme code); the first error aborts
//! the sort and leaves the slice in some permutation of its elements, as an
//! exception thrown by the comparator does in C++.  Values that C++ moves
//! are cloned here, so `T` is meant to be cheap to clone.
//!
//! With a comparison that is not a strict weak ordering, libc++ may read
//! out of bounds; these functions then panic on a bad index.
//!
//! The tests compare with records of the real libc++, made by
//! `tests/cxx/sort.cc`.

use std::convert::Infallible;

/// `std::sort (first, last, less)`.
pub fn sort_by<T: Clone, E>(v: &mut [T], mut less: impl FnMut(&T, &T) -> Result<bool, E>) -> Result<(), E> {
    sort_dispatch::<T, E, _, false>(v, &mut less)
}

/// `std::sort (first, last, less)` with a comparison that cannot fail.
pub fn sort_by_less<T: Clone>(v: &mut [T], mut less: impl FnMut(&T, &T) -> bool) {
    let result: Result<(), Infallible> = sort_by(v, |a, b| Ok(less(a, b)));
    match result {
        Ok(()) => {}
        Err(never) => match never {},
    }
}

/// `std::sort (first, last)` on elements of a class type with `operator<`.
pub fn sort<T: Clone + PartialOrd>(v: &mut [T]) {
    sort_by_less(v, |a, b| a < b);
}

/// `std::sort (first, last)` (or with `std::less`) on a vector of an
/// arithmetic type.  libc++ uses the branch-free sorting networks and the
/// block partition of its compiled-in instantiations for these: the result
/// differs from [`sort`] for values that compare equal and are still
/// distinct (`0.0` and `-0.0`), and with NaN.
pub fn sort_arithmetic<T: Copy + PartialOrd>(v: &mut [T]) {
    let result: Result<(), Infallible> = sort_dispatch::<T, Infallible, _, true>(v, &mut |a: &T, b: &T| Ok(a < b));
    match result {
        Ok(()) => {}
        Err(never) => match never {},
    }
}

/// `std::stable_sort (first, last, less)`.  `trivially_copy_assignable`
/// tells whether the C++ element type is (pointers, plain structs) or not
/// (a type with a `std::string`, a `Moment`, ...): libc++ sorts up to 128
/// elements of the former by insertion, all others by merging.
pub fn stable_sort_by<T: Clone, E>(
    v: &mut [T],
    trivially_copy_assignable: bool,
    mut less: impl FnMut(&T, &T) -> Result<bool, E>,
) -> Result<(), E> {
    let len = v.len();
    let switch = if trivially_copy_assignable { STABLE_SORT_SWITCH } else { 0 };
    // `__allocate_unique_temporary_buffer` gets the full length unless
    // memory runs out, so the in-place merge of libc++ is never used.
    let mut buff = if len > switch { v.to_vec() } else { Vec::new() };
    let buff_size = buff.len();
    stable_sort_impl(v, 0, len, &mut less, len, &mut buff, 0, buff_size, switch)
}

/// `std::stable_sort` with a comparison that cannot fail.
pub fn stable_sort_by_less<T: Clone>(v: &mut [T], trivially_copy_assignable: bool, mut less: impl FnMut(&T, &T) -> bool) {
    let result: Result<(), Infallible> = stable_sort_by(v, trivially_copy_assignable, |a, b| Ok(less(a, b)));
    match result {
        Ok(()) => {}
        Err(never) => match never {},
    }
}

/// `std::push_heap (v.begin (), v.end (), less)`: the last element joins
/// the heap made of the others.
pub fn push_heap<T: Clone, E>(v: &mut [T], mut less: impl FnMut(&T, &T) -> Result<bool, E>) -> Result<(), E> {
    let len = v.len();
    sift_up(v, len, &mut less, len)
}

/// `std::pop_heap (v.begin (), v.end (), less)`: moves the greatest
/// element to the end and makes a heap of the others.
pub fn pop_heap<T: Clone, E>(v: &mut [T], mut less: impl FnMut(&T, &T) -> Result<bool, E>) -> Result<(), E> {
    let len = v.len();
    pop_heap_impl(v, len, &mut less, len)
}

/// `std::make_heap (v.begin (), v.end (), less)`.
pub fn make_heap<T: Clone, E>(v: &mut [T], mut less: impl FnMut(&T, &T) -> Result<bool, E>) -> Result<(), E> {
    make_heap_impl(v, &mut less)
}

/// `std::sort_heap (v.begin (), v.end (), less)`.
pub fn sort_heap<T: Clone, E>(v: &mut [T], mut less: impl FnMut(&T, &T) -> Result<bool, E>) -> Result<(), E> {
    sort_heap_impl(v, &mut less)
}

// ---- std::sort ----------------------------------------------------------------------

/// Below this length, `__introsort` sorts by insertion.
const INSERTION_LIMIT: usize = 24;
/// Above this length, the pivot is Tukey's ninther.
const NINTHER_THRESHOLD: usize = 128;
/// `__detail::__block_size` of the bitset partition.
const BLOCK_SIZE: usize = 64;
/// `__stable_sort_switch<T>::value` for trivially copy-assignable `T`.
const STABLE_SORT_SWITCH: usize = 128;

/// `__sort_dispatch`; `BRANCHLESS` stands for `__use_branchless_sort`,
/// which also selects the bitset partition.
fn sort_dispatch<T: Clone, E, F: FnMut(&T, &T) -> Result<bool, E>, const BRANCHLESS: bool>(v: &mut [T], less: &mut F) -> Result<(), E> {
    if v.is_empty() {
        return Ok(());
    }
    // 2 * __bit_log2 (len)
    let depth_limit = 2 * (usize::BITS - 1 - v.len().leading_zeros()) as usize;
    let len = v.len();
    introsort::<T, E, F, BRANCHLESS>(v, 0, len, less, depth_limit, true)
}

/// `__cond_swap`: ensures `less (v[x], v[y])` by swapping unless it holds
/// (equal elements are swapped).
fn cond_swap<T: Clone, E, F: FnMut(&T, &T) -> Result<bool, E>>(v: &mut [T], x: usize, y: usize, less: &mut F) -> Result<bool, E> {
    let r = less(&v[x], &v[y])?;
    if !r {
        v.swap(x, y);
    }
    Ok(!r)
}

/// `__partially_sorted_swap`: sorts `v[x], v[y], v[z]` assuming
/// `v[y], v[z]` are sorted.  Written as upstream's selects, which matters
/// only if that assumption is wrong.
fn partially_sorted_swap<T: Clone, E, F: FnMut(&T, &T) -> Result<bool, E>>(
    v: &mut [T],
    x: usize,
    y: usize,
    z: usize,
    less: &mut F,
) -> Result<bool, E> {
    let r1 = less(&v[z], &v[x])?;
    let tmp = if r1 { v[z].clone() } else { v[x].clone() };
    v[z] = if r1 { v[x].clone() } else { v[z].clone() };
    let r2 = less(&tmp, &v[y])?;
    v[x] = if r2 { v[x].clone() } else { v[y].clone() };
    v[y] = if r2 { v[y].clone() } else { tmp };
    Ok(!r1 || !r2)
}

/// `__sort3`.
fn sort3<T: Clone, E, F: FnMut(&T, &T) -> Result<bool, E>, const BRANCHLESS: bool>(
    v: &mut [T],
    x: usize,
    y: usize,
    z: usize,
    less: &mut F,
) -> Result<bool, E> {
    if BRANCHLESS {
        let swapped1 = cond_swap(v, y, z, less)?;
        let swapped2 = partially_sorted_swap(v, x, y, z, less)?;
        return Ok(swapped1 || swapped2);
    }
    if !less(&v[y], &v[x])? {
        if !less(&v[z], &v[y])? {
            return Ok(false);
        }
        v.swap(y, z);
        if less(&v[y], &v[x])? {
            v.swap(x, y);
        }
        return Ok(true);
    }
    if less(&v[z], &v[y])? {
        v.swap(x, z);
        return Ok(true);
    }
    v.swap(x, y);
    if less(&v[z], &v[y])? {
        v.swap(y, z);
    }
    Ok(true)
}

/// `__sort4`.
fn sort4<T: Clone, E, F: FnMut(&T, &T) -> Result<bool, E>, const BRANCHLESS: bool>(
    v: &mut [T],
    x1: usize,
    x2: usize,
    x3: usize,
    x4: usize,
    less: &mut F,
) -> Result<(), E> {
    if BRANCHLESS {
        cond_swap(v, x1, x3, less)?;
        cond_swap(v, x2, x4, less)?;
        cond_swap(v, x1, x2, less)?;
        cond_swap(v, x3, x4, less)?;
        cond_swap(v, x2, x3, less)?;
        return Ok(());
    }
    sort3::<T, E, F, false>(v, x1, x2, x3, less)?;
    if less(&v[x4], &v[x3])? {
        v.swap(x3, x4);
        if less(&v[x3], &v[x2])? {
            v.swap(x2, x3);
            if less(&v[x2], &v[x1])? {
                v.swap(x1, x2);
            }
        }
    }
    Ok(())
}

/// `__sort5`.
fn sort5<T: Clone, E, F: FnMut(&T, &T) -> Result<bool, E>, const BRANCHLESS: bool>(
    v: &mut [T],
    x: [usize; 5],
    less: &mut F,
) -> Result<(), E> {
    let [x1, x2, x3, x4, x5] = x;
    if BRANCHLESS {
        cond_swap(v, x1, x2, less)?;
        cond_swap(v, x4, x5, less)?;
        partially_sorted_swap(v, x3, x4, x5, less)?;
        cond_swap(v, x2, x5, less)?;
        partially_sorted_swap(v, x1, x3, x4, less)?;
        partially_sorted_swap(v, x2, x3, x4, less)?;
        return Ok(());
    }
    sort4::<T, E, F, false>(v, x1, x2, x3, x4, less)?;
    if less(&v[x5], &v[x4])? {
        v.swap(x4, x5);
        if less(&v[x4], &v[x3])? {
            v.swap(x3, x4);
            if less(&v[x3], &v[x2])? {
                v.swap(x2, x3);
                if less(&v[x2], &v[x1])? {
                    v.swap(x1, x2);
                }
            }
        }
    }
    Ok(())
}

/// `__insertion_sort` of `v[first..last]`.
fn insertion_sort<T: Clone, E, F: FnMut(&T, &T) -> Result<bool, E>>(v: &mut [T], first: usize, last: usize, less: &mut F) -> Result<(), E> {
    if first == last {
        return Ok(());
    }
    for i in first + 1..last {
        if less(&v[i], &v[i - 1])? {
            let t = v[i].clone();
            let mut k = i - 1;
            let mut j = i;
            loop {
                v[j] = v[k].clone();
                j = k;
                if j == first {
                    break;
                }
                k -= 1;
                if !less(&t, &v[k])? {
                    break;
                }
            }
            v[j] = t;
        }
    }
    Ok(())
}

/// `__insertion_sort_unguarded` of `v[first..last]`: the element before
/// `first` is not greater than any in the range and stops the inner loop.
fn insertion_sort_unguarded<T: Clone, E, F: FnMut(&T, &T) -> Result<bool, E>>(
    v: &mut [T],
    first: usize,
    last: usize,
    less: &mut F,
) -> Result<(), E> {
    if first == last {
        return Ok(());
    }
    for i in first + 1..last {
        if less(&v[i], &v[i - 1])? {
            let t = v[i].clone();
            let mut k = i - 1;
            let mut j = i;
            loop {
                v[j] = v[k].clone();
                j = k;
                k = k.checked_sub(1).expect("std::sort: the comparison is not a strict weak ordering");
                if !less(&t, &v[k])? {
                    break;
                }
            }
            v[j] = t;
        }
    }
    Ok(())
}

/// `__insertion_sort_incomplete`: sorts `v[first..last]` by insertion
/// but gives up after moving 8 elements.  Returns whether the range is
/// sorted.
fn insertion_sort_incomplete<T: Clone, E, F: FnMut(&T, &T) -> Result<bool, E>, const BRANCHLESS: bool>(
    v: &mut [T],
    first: usize,
    last: usize,
    less: &mut F,
) -> Result<bool, E> {
    match last - first {
        0 | 1 => return Ok(true),
        2 => {
            if less(&v[last - 1], &v[first])? {
                v.swap(first, last - 1);
            }
            return Ok(true);
        }
        3 => {
            sort3::<T, E, F, BRANCHLESS>(v, first, first + 1, last - 1, less)?;
            return Ok(true);
        }
        4 => {
            sort4::<T, E, F, BRANCHLESS>(v, first, first + 1, first + 2, last - 1, less)?;
            return Ok(true);
        }
        5 => {
            sort5::<T, E, F, BRANCHLESS>(v, [first, first + 1, first + 2, first + 3, last - 1], less)?;
            return Ok(true);
        }
        _ => {}
    }
    let mut j = first + 2;
    sort3::<T, E, F, BRANCHLESS>(v, first, first + 1, j, less)?;
    const LIMIT: u32 = 8;
    let mut count = 0;
    let mut i = j + 1;
    while i != last {
        if less(&v[i], &v[j])? {
            let t = v[i].clone();
            let mut k = j;
            j = i;
            loop {
                v[j] = v[k].clone();
                j = k;
                if j == first {
                    break;
                }
                k -= 1;
                if !less(&t, &v[k])? {
                    break;
                }
            }
            v[j] = t;
            count += 1;
            if count == LIMIT {
                return Ok(i + 1 == last);
            }
        }
        j = i;
        i += 1;
    }
    Ok(true)
}

// The bitset partition works with signed positions, as libc++ does: at
// its end `lm1` can be two before `first`, and the length of the rest -1.

/// `__swap_bitmap_pos`: swaps the elements marked in the bitsets, the left
/// ones counted from `first` up, the right ones from `lm1` down.
fn swap_bitmap_pos<T>(v: &mut [T], first: isize, lm1: isize, left_bitset: &mut u64, right_bitset: &mut u64) {
    while *left_bitset != 0 && *right_bitset != 0 {
        let tz_left = left_bitset.trailing_zeros() as isize;
        *left_bitset &= *left_bitset - 1;
        let tz_right = right_bitset.trailing_zeros() as isize;
        *right_bitset &= *right_bitset - 1;
        v.swap(at(first + tz_left), at(lm1 - tz_right));
    }
}

/// A signed position as an index.
fn at(i: isize) -> usize {
    usize::try_from(i).expect("std::sort: the comparison is not a strict weak ordering")
}

/// `__bitset_partition_partial_blocks`.
fn bitset_partition_partial_blocks<T: Clone, E, F: FnMut(&T, &T) -> Result<bool, E>>(
    v: &mut [T],
    first: &mut isize,
    lm1: &mut isize,
    less: &mut F,
    pivot: &T,
    left_bitset: &mut u64,
    right_bitset: &mut u64,
) -> Result<(), E> {
    const BLOCK: isize = BLOCK_SIZE as isize;
    let remaining_len = *lm1 - *first + 1;
    let (l_size, r_size);
    if *left_bitset == 0 && *right_bitset == 0 {
        l_size = remaining_len / 2;
        r_size = remaining_len - l_size;
    } else if *left_bitset == 0 {
        l_size = remaining_len - BLOCK;
        r_size = BLOCK;
    } else {
        l_size = BLOCK;
        r_size = remaining_len - BLOCK;
    }
    if *left_bitset == 0 {
        for j in 0..l_size.max(0) {
            let comp_result = !less(&v[at(*first + j)], pivot)?;
            *left_bitset |= (comp_result as u64) << j;
        }
    }
    if *right_bitset == 0 {
        for j in 0..r_size.max(0) {
            let comp_result = less(&v[at(*lm1 - j)], pivot)?;
            *right_bitset |= (comp_result as u64) << j;
        }
    }
    swap_bitmap_pos(v, *first, *lm1, left_bitset, right_bitset);
    if *left_bitset == 0 {
        *first += l_size;
    }
    if *right_bitset == 0 {
        *lm1 -= r_size;
    }
    Ok(())
}

/// `__swap_bitmap_pos_within`.
fn swap_bitmap_pos_within<T>(v: &mut [T], first: &mut isize, lm1: &mut isize, left_bitset: &mut u64, right_bitset: &mut u64) {
    if *left_bitset != 0 {
        while *left_bitset != 0 {
            let tz_left = (BLOCK_SIZE - 1 - left_bitset.leading_zeros() as usize) as isize;
            *left_bitset &= (1u64 << tz_left) - 1;
            let it = *first + tz_left;
            if it != *lm1 {
                v.swap(at(it), at(*lm1));
            }
            *lm1 -= 1;
        }
        *first = *lm1 + 1;
    } else if *right_bitset != 0 {
        while *right_bitset != 0 {
            let tz_right = (BLOCK_SIZE - 1 - right_bitset.leading_zeros() as usize) as isize;
            *right_bitset &= (1u64 << tz_right) - 1;
            let it = *lm1 - tz_right;
            if it != *first {
                v.swap(at(it), at(*first));
            }
            *first += 1;
        }
    }
}

/// `__bitset_partition` of `v[first..last]` around `v[first]`; equal
/// elements go left.  Returns the position of the pivot and whether the
/// range was partitioned already.
fn bitset_partition<T: Clone, E, F: FnMut(&T, &T) -> Result<bool, E>>(
    v: &mut [T],
    first: usize,
    last: usize,
    less: &mut F,
) -> Result<(usize, bool), E> {
    const BLOCK: isize = BLOCK_SIZE as isize;
    let begin = first as isize;
    let (mut first, mut last) = (first as isize, last as isize);
    let pivot = v[at(first)].clone();
    if less(&pivot, &v[at(last - 1)])? {
        loop {
            first += 1;
            if less(&pivot, &v[at(first)])? {
                break;
            }
        }
    } else {
        loop {
            first += 1;
            if !(first < last && !less(&pivot, &v[at(first)])?) {
                break;
            }
        }
    }
    if first < last {
        loop {
            last -= 1;
            if !less(&pivot, &v[at(last)])? {
                break;
            }
        }
    }
    let already_partitioned = first >= last;
    if !already_partitioned {
        v.swap(at(first), at(last));
        first += 1;
    }

    // From here on `lm1` (last minus one) is inclusive.
    let mut lm1 = last - 1;
    let mut left_bitset = 0u64;
    let mut right_bitset = 0u64;

    while lm1 - first >= 2 * BLOCK - 1 {
        if left_bitset == 0 {
            for j in 0..BLOCK {
                let comp_result = !less(&v[at(first + j)], &pivot)?;
                left_bitset |= (comp_result as u64) << j;
            }
        }
        if right_bitset == 0 {
            for j in 0..BLOCK {
                let comp_result = less(&v[at(lm1 - j)], &pivot)?;
                right_bitset |= (comp_result as u64) << j;
            }
        }
        swap_bitmap_pos(v, first, lm1, &mut left_bitset, &mut right_bitset);
        if left_bitset == 0 {
            first += BLOCK;
        }
        if right_bitset == 0 {
            lm1 -= BLOCK;
        }
    }
    bitset_partition_partial_blocks(v, &mut first, &mut lm1, less, &pivot, &mut left_bitset, &mut right_bitset)?;
    swap_bitmap_pos_within(v, &mut first, &mut lm1, &mut left_bitset, &mut right_bitset);

    let pivot_pos = first - 1;
    if begin != pivot_pos {
        v[at(begin)] = v[at(pivot_pos)].clone();
    }
    v[at(pivot_pos)] = pivot;
    Ok((at(pivot_pos), already_partitioned))
}

/// `__partition_with_equals_on_right` of `v[first..last]` around
/// `v[first]`.  Returns the position of the pivot and whether the range
/// was partitioned already.
fn partition_with_equals_on_right<T: Clone, E, F: FnMut(&T, &T) -> Result<bool, E>>(
    v: &mut [T],
    mut first: usize,
    mut last: usize,
    less: &mut F,
) -> Result<(usize, bool), E> {
    let begin = first;
    let pivot = v[first].clone();
    // Guarded by the median of three that put the pivot in place.
    loop {
        first += 1;
        if !less(&v[first], &pivot)? {
            break;
        }
    }
    if begin == first - 1 {
        loop {
            if first >= last {
                break;
            }
            last -= 1;
            if less(&v[last], &pivot)? {
                break;
            }
        }
    } else {
        loop {
            last -= 1;
            if less(&v[last], &pivot)? {
                break;
            }
        }
    }
    let already_partitioned = first >= last;
    while first < last {
        v.swap(first, last);
        loop {
            first += 1;
            if !less(&v[first], &pivot)? {
                break;
            }
        }
        loop {
            last -= 1;
            if less(&v[last], &pivot)? {
                break;
            }
        }
    }
    let pivot_pos = first - 1;
    if begin != pivot_pos {
        v[begin] = v[pivot_pos].clone();
    }
    v[pivot_pos] = pivot;
    Ok((pivot_pos, already_partitioned))
}

/// `__partition_with_equals_on_left` of `v[first..last]` around
/// `v[first]`.  Returns the position after the pivot.
fn partition_with_equals_on_left<T: Clone, E, F: FnMut(&T, &T) -> Result<bool, E>>(
    v: &mut [T],
    mut first: usize,
    mut last: usize,
    less: &mut F,
) -> Result<usize, E> {
    let begin = first;
    let pivot = v[first].clone();
    if less(&pivot, &v[last - 1])? {
        loop {
            first += 1;
            if less(&pivot, &v[first])? {
                break;
            }
        }
    } else {
        loop {
            first += 1;
            if !(first < last && !less(&pivot, &v[first])?) {
                break;
            }
        }
    }
    if first < last {
        loop {
            last -= 1;
            if !less(&pivot, &v[last])? {
                break;
            }
        }
    }
    while first < last {
        v.swap(first, last);
        loop {
            first += 1;
            if less(&pivot, &v[first])? {
                break;
            }
        }
        loop {
            last -= 1;
            if !less(&pivot, &v[last])? {
                break;
            }
        }
    }
    let pivot_pos = first - 1;
    if begin != pivot_pos {
        v[begin] = v[pivot_pos].clone();
    }
    v[pivot_pos] = pivot;
    Ok(first)
}

/// `__introsort` of `v[first..last]`.
fn introsort<T: Clone, E, F: FnMut(&T, &T) -> Result<bool, E>, const BRANCHLESS: bool>(
    v: &mut [T],
    mut first: usize,
    mut last: usize,
    less: &mut F,
    mut depth: usize,
    mut leftmost: bool,
) -> Result<(), E> {
    loop {
        let len = last - first;
        match len {
            0 | 1 => return Ok(()),
            2 => {
                if less(&v[last - 1], &v[first])? {
                    v.swap(first, last - 1);
                }
                return Ok(());
            }
            3 => {
                sort3::<T, E, F, BRANCHLESS>(v, first, first + 1, last - 1, less)?;
                return Ok(());
            }
            4 => return sort4::<T, E, F, BRANCHLESS>(v, first, first + 1, first + 2, last - 1, less),
            5 => return sort5::<T, E, F, BRANCHLESS>(v, [first, first + 1, first + 2, first + 3, last - 1], less),
            _ => {}
        }
        if len < INSERTION_LIMIT {
            return if leftmost { insertion_sort(v, first, last, less) } else { insertion_sort_unguarded(v, first, last, less) };
        }
        if depth == 0 {
            // Heap sort, as introsort prescribes.
            return partial_sort_all(&mut v[first..last], less);
        }
        depth -= 1;
        let half_len = len / 2;
        if len > NINTHER_THRESHOLD {
            sort3::<T, E, F, BRANCHLESS>(v, first, first + half_len, last - 1, less)?;
            sort3::<T, E, F, BRANCHLESS>(v, first + 1, first + (half_len - 1), last - 2, less)?;
            sort3::<T, E, F, BRANCHLESS>(v, first + 2, first + (half_len + 1), last - 3, less)?;
            sort3::<T, E, F, BRANCHLESS>(v, first + (half_len - 1), first + half_len, first + (half_len + 1), less)?;
            v.swap(first, first + half_len);
        } else {
            sort3::<T, E, F, BRANCHLESS>(v, first + half_len, first, last - 1, less)?;
        }
        // If the pivot equals the greatest element left of the range, all
        // elements up to the pivot equal it and need no sorting.
        if !leftmost && !less(&v[first - 1], &v[first])? {
            first = partition_with_equals_on_left(v, first, last, less)?;
            continue;
        }
        let (i, already_partitioned) =
            if BRANCHLESS { bitset_partition(v, first, last, less)? } else { partition_with_equals_on_right(v, first, last, less)? };
        if already_partitioned {
            let fs = insertion_sort_incomplete::<T, E, F, BRANCHLESS>(v, first, i, less)?;
            if insertion_sort_incomplete::<T, E, F, BRANCHLESS>(v, i + 1, last, less)? {
                if fs {
                    return Ok(());
                }
                last = i;
                continue;
            } else if fs {
                first = i + 1;
                continue;
            }
        }
        introsort::<T, E, F, BRANCHLESS>(v, first, i, less, depth, leftmost)?;
        leftmost = false;
        first = i + 1;
    }
}

// ---- heaps ----------------------------------------------------------------------------

/// `__partial_sort (first, last, last)`: heap sort.
fn partial_sort_all<T: Clone, E, F: FnMut(&T, &T) -> Result<bool, E>>(v: &mut [T], less: &mut F) -> Result<(), E> {
    if v.is_empty() {
        return Ok(());
    }
    make_heap_impl(v, less)?;
    sort_heap_impl(v, less)
}

/// `__sift_down` of the element at `start` in the heap `v[..len]`.
fn sift_down<T: Clone, E, F: FnMut(&T, &T) -> Result<bool, E>>(v: &mut [T], less: &mut F, len: usize, mut start: usize) -> Result<(), E> {
    let mut child = start;
    if len < 2 || (len - 2) / 2 < child {
        return Ok(());
    }
    child = 2 * child + 1;
    if child + 1 < len && less(&v[child], &v[child + 1])? {
        child += 1;
    }
    if less(&v[child], &v[start])? {
        return Ok(());
    }
    let top = v[start].clone();
    loop {
        v[start] = v[child].clone();
        start = child;
        if (len - 2) / 2 < child {
            break;
        }
        child = 2 * child + 1;
        if child + 1 < len && less(&v[child], &v[child + 1])? {
            child += 1;
        }
        if less(&v[child], &top)? {
            break;
        }
    }
    v[start] = top;
    Ok(())
}

/// `__floyd_sift_down`: moves the hole at the root of `v[..len]` down to a
/// leaf along the greater children and returns its position.
fn floyd_sift_down<T: Clone, E, F: FnMut(&T, &T) -> Result<bool, E>>(v: &mut [T], less: &mut F, len: usize) -> Result<usize, E> {
    let mut hole = 0;
    let mut child_i = 0;
    let mut child = 0;
    loop {
        child_i += child + 1;
        child = 2 * child + 1;
        if child + 1 < len && less(&v[child_i], &v[child_i + 1])? {
            child_i += 1;
            child += 1;
        }
        v[hole] = v[child_i].clone();
        hole = child_i;
        if child > (len - 2) / 2 {
            return Ok(hole);
        }
    }
}

/// `__sift_up (first, last, comp, len)`: moves the element before `last`
/// up to its place.
fn sift_up<T: Clone, E, F: FnMut(&T, &T) -> Result<bool, E>>(v: &mut [T], mut last: usize, less: &mut F, mut len: usize) -> Result<(), E> {
    if len > 1 {
        len = (len - 2) / 2;
        let mut ptr = len;
        last -= 1;
        if less(&v[ptr], &v[last])? {
            let t = v[last].clone();
            loop {
                v[last] = v[ptr].clone();
                last = ptr;
                if len == 0 {
                    break;
                }
                len = (len - 1) / 2;
                ptr = len;
                if !less(&v[ptr], &t)? {
                    break;
                }
            }
            v[last] = t;
        }
    }
    Ok(())
}

/// `__pop_heap (first, last, comp, len)`.
fn pop_heap_impl<T: Clone, E, F: FnMut(&T, &T) -> Result<bool, E>>(
    v: &mut [T],
    mut last: usize,
    less: &mut F,
    len: usize,
) -> Result<(), E> {
    if len > 1 {
        let top = v[0].clone();
        let mut hole = floyd_sift_down(v, less, len)?;
        last -= 1;
        if hole == last {
            v[hole] = top;
        } else {
            v[hole] = v[last].clone();
            hole += 1;
            v[last] = top;
            sift_up(v, hole, less, hole)?;
        }
    }
    Ok(())
}

/// `__make_heap`.
fn make_heap_impl<T: Clone, E, F: FnMut(&T, &T) -> Result<bool, E>>(v: &mut [T], less: &mut F) -> Result<(), E> {
    let n = v.len();
    if n > 1 {
        for start in (0..=(n - 2) / 2).rev() {
            sift_down(v, less, n, start)?;
        }
    }
    Ok(())
}

/// `__sort_heap`.
fn sort_heap_impl<T: Clone, E, F: FnMut(&T, &T) -> Result<bool, E>>(v: &mut [T], less: &mut F) -> Result<(), E> {
    let mut n = v.len();
    while n > 1 {
        pop_heap_impl(v, n, less, n)?;
        n -= 1;
    }
    Ok(())
}

// ---- std::stable_sort -----------------------------------------------------------------

/// `__insertion_sort_move`: sorts `v[first..last]` into
/// `buff[out..out + last - first]`.
fn insertion_sort_move<T: Clone, E, F: FnMut(&T, &T) -> Result<bool, E>>(
    v: &[T],
    first: usize,
    last: usize,
    buff: &mut [T],
    out: usize,
    less: &mut F,
) -> Result<(), E> {
    if first == last {
        return Ok(());
    }
    buff[out] = v[first].clone();
    // `last2` is the end of the sorted part of the buffer.
    for (last2, x) in (out + 1..).zip(&v[first + 1..last]) {
        let mut j2 = last2;
        let mut i2 = j2 - 1;
        if less(x, &buff[i2])? {
            buff[j2] = buff[i2].clone();
            j2 -= 1;
            while i2 != out {
                i2 -= 1;
                if !less(x, &buff[i2])? {
                    break;
                }
                buff[j2] = buff[i2].clone();
                j2 -= 1;
            }
        }
        buff[j2] = x.clone();
    }
    Ok(())
}

/// `__merge_move_construct` of the sorted `v[first1..last1]` and
/// `v[first2..last2]` into `buff[out..]`.
fn merge_move_construct<T: Clone, E, F: FnMut(&T, &T) -> Result<bool, E>>(
    v: &[T],
    (mut first1, last1): (usize, usize),
    (mut first2, last2): (usize, usize),
    buff: &mut [T],
    mut out: usize,
    less: &mut F,
) -> Result<(), E> {
    loop {
        if first1 == last1 {
            while first2 != last2 {
                buff[out] = v[first2].clone();
                first2 += 1;
                out += 1;
            }
            return Ok(());
        }
        if first2 == last2 {
            while first1 != last1 {
                buff[out] = v[first1].clone();
                first1 += 1;
                out += 1;
            }
            return Ok(());
        }
        if less(&v[first2], &v[first1])? {
            buff[out] = v[first2].clone();
            first2 += 1;
        } else {
            buff[out] = v[first1].clone();
            first1 += 1;
        }
        out += 1;
    }
}

/// `__merge_move_assign` of the sorted `buff[first1..last1]` and
/// `buff[first2..last2]` into `v[out..]`.
fn merge_move_assign<T: Clone, E, F: FnMut(&T, &T) -> Result<bool, E>>(
    buff: &[T],
    (mut first1, last1): (usize, usize),
    (mut first2, last2): (usize, usize),
    v: &mut [T],
    mut out: usize,
    less: &mut F,
) -> Result<(), E> {
    while first1 != last1 {
        if first2 == last2 {
            while first1 != last1 {
                v[out] = buff[first1].clone();
                first1 += 1;
                out += 1;
            }
            return Ok(());
        }
        if less(&buff[first2], &buff[first1])? {
            v[out] = buff[first2].clone();
            first2 += 1;
        } else {
            v[out] = buff[first1].clone();
            first1 += 1;
        }
        out += 1;
    }
    while first2 != last2 {
        v[out] = buff[first2].clone();
        first2 += 1;
        out += 1;
    }
    Ok(())
}

/// `__stable_sort_move`: sorts `v[first1..last1]` (of length `len`) into
/// `buff[out..out + len]`.
#[allow(clippy::too_many_arguments)]
fn stable_sort_move<T: Clone, E, F: FnMut(&T, &T) -> Result<bool, E>>(
    v: &mut [T],
    first1: usize,
    last1: usize,
    less: &mut F,
    len: usize,
    buff: &mut [T],
    out: usize,
    switch: usize,
) -> Result<(), E> {
    match len {
        0 => return Ok(()),
        1 => {
            buff[out] = v[first1].clone();
            return Ok(());
        }
        2 => {
            if less(&v[last1 - 1], &v[first1])? {
                buff[out] = v[last1 - 1].clone();
                buff[out + 1] = v[first1].clone();
            } else {
                buff[out] = v[first1].clone();
                buff[out + 1] = v[last1 - 1].clone();
            }
            return Ok(());
        }
        _ => {}
    }
    if len <= 8 {
        return insertion_sort_move(v, first1, last1, buff, out, less);
    }
    let l2 = len / 2;
    let m = first1 + l2;
    stable_sort_impl(v, first1, m, less, l2, buff, out, l2, switch)?;
    stable_sort_impl(v, m, last1, less, len - l2, buff, out + l2, len - l2, switch)?;
    merge_move_construct(v, (first1, m), (m, last1), buff, out, less)
}

/// `__stable_sort` of `v[first..last]` (of length `len`) with the scratch
/// space `buff[buff_start..buff_start + buff_size]`.
#[allow(clippy::too_many_arguments)]
fn stable_sort_impl<T: Clone, E, F: FnMut(&T, &T) -> Result<bool, E>>(
    v: &mut [T],
    first: usize,
    last: usize,
    less: &mut F,
    len: usize,
    buff: &mut [T],
    buff_start: usize,
    buff_size: usize,
    switch: usize,
) -> Result<(), E> {
    match len {
        0 | 1 => return Ok(()),
        2 => {
            if less(&v[last - 1], &v[first])? {
                v.swap(first, last - 1);
            }
            return Ok(());
        }
        _ => {}
    }
    if len <= switch {
        return insertion_sort(v, first, last, less);
    }
    // libc++ radix-sorts integers compared with `std::less` here, which
    // gives the same (unique) result without calling a comparison.
    let l2 = len / 2;
    let m = first + l2;
    // The buffer always holds the whole range (see `stable_sort_by`), so
    // libc++'s `__inplace_merge` branch is not needed.
    assert!(len <= buff_size, "std::stable_sort: buffer too small");
    stable_sort_move(v, first, m, less, l2, buff, buff_start, switch)?;
    stable_sort_move(v, m, last, less, len - l2, buff, buff_start + l2, switch)?;
    merge_move_assign(buff, (buff_start, buff_start + l2), (buff_start + l2, buff_start + len), v, first, less)
}

#[cfg(test)]
mod tests {
    //! Replays the scenarios of `tests/cxx/sort.cc`; see `tests/cxx/run.sh`.

    use super::*;
    use std::cell::RefCell;

    /// The element type of the scenarios: a sort key and an identity.
    #[derive(Clone, Copy, Debug)]
    struct Entry {
        key: i32,
        id: i32,
    }

    /// splitmix64, as in sort.cc.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ (z >> 31)
        }

        fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }
    }

    /// FNV-1a over 32-bit words.
    struct Digest(u64);

    impl Digest {
        fn new() -> Digest {
            Digest(0xcbf2_9ce4_8422_2325)
        }

        fn add(&mut self, x: u64) {
            for i in 0..8 {
                self.0 ^= (x >> (8 * i)) & 0xff;
                self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
    }

    /// The keys of scenario `n`: `size` keys drawn from `0..range` in one
    /// of several patterns.
    fn keys(rng: &mut Rng, size: usize, range: i32, pattern: u32) -> Vec<i32> {
        let mut k: Vec<i32> = (0..size).map(|_| rng.below(range as u64) as i32).collect();
        match pattern {
            0 => {}
            1 => k.sort(),
            2 => {
                k.sort();
                k.reverse();
            }
            3 => {
                // Sorted with a few elements out of place.
                k.sort();
                for _ in 0..3 {
                    if size > 0 {
                        let i = rng.below(size as u64) as usize;
                        k[i] = rng.below(range as u64) as i32;
                    }
                }
            }
            _ => {
                // Organ pipe.
                k.sort();
                let (mut a, mut b): (Vec<i32>, Vec<i32>) = (Vec::new(), Vec::new());
                for (i, x) in k.iter().enumerate() {
                    if i % 2 == 0 { a.push(*x) } else { b.push(*x) }
                }
                b.reverse();
                a.extend(b);
                k = a;
            }
        }
        k
    }

    /// Runs `algorithm` on the entries and digests the comparisons and the
    /// result.
    fn run(entries: &mut [Entry], algorithm: &str) -> (u64, u64) {
        let calls = RefCell::new((Digest::new(), 0u64));
        let less = |a: &Entry, b: &Entry| -> Result<bool, ()> {
            let mut c = calls.borrow_mut();
            c.0.add(((a.id as u32 as u64) << 32) | b.id as u32 as u64);
            c.1 += 1;
            Ok(a.key < b.key)
        };
        match algorithm {
            "sort" => sort_by(entries, less).unwrap(),
            "stable" => stable_sort_by(entries, true, less).unwrap(),
            "stable0" => stable_sort_by(entries, false, less).unwrap(),
            "heap" => {
                // push all, pop all, then make_heap + sort_heap.
                let n = entries.len();
                for i in 1..=n {
                    push_heap(&mut entries[..i], less).unwrap();
                }
                for i in (1..=n).rev() {
                    pop_heap(&mut entries[..i], less).unwrap();
                }
                make_heap(entries, less).unwrap();
                sort_heap(entries, less).unwrap();
            }
            _ => unreachable!(),
        }
        let (mut d, count) = calls.into_inner();
        for e in entries.iter() {
            d.add(e.id as u32 as u64);
        }
        (d.0, count)
    }

    /// McIlroy's adversary for quicksort ("A killer adversary for
    /// quicksort", 1999): decides the comparisons as late as possible,
    /// which drives introsort into its heap-sort fallback.
    fn antiqsort(n: usize) -> (u64, u64) {
        struct State {
            val: Vec<i32>,
            gas: i32,
            nsolid: i32,
            candidate: i32,
            digest: Digest,
            count: u64,
        }
        let state = RefCell::new(State { val: vec![n as i32; n], gas: n as i32, nsolid: 0, candidate: 0, digest: Digest::new(), count: 0 });
        let mut ptr: Vec<i32> = (0..n as i32).collect();
        let less = |a: &i32, b: &i32| -> Result<bool, ()> {
            let mut s = state.borrow_mut();
            let (x, y) = (*a as usize, *b as usize);
            s.digest.add(((x as u64) << 32) | y as u64);
            s.count += 1;
            if s.val[x] == s.gas && s.val[y] == s.gas {
                if x as i32 == s.candidate {
                    s.val[x] = s.nsolid;
                } else {
                    s.val[y] = s.nsolid;
                }
                s.nsolid += 1;
            }
            if s.val[x] == s.gas {
                s.candidate = x as i32;
            } else if s.val[y] == s.gas {
                s.candidate = y as i32;
            }
            Ok(s.val[x] < s.val[y])
        };
        sort_by(&mut ptr, less).unwrap();
        let mut s = state.into_inner();
        for p in &ptr {
            s.digest.add(*p as u32 as u64);
        }
        (s.digest.0, s.count)
    }

    /// The scenarios of sort.cc, one line each.
    fn scenarios() -> Vec<String> {
        let mut out = Vec::new();
        let mut rng = Rng(42);
        let mut sizes: Vec<usize> = (0..=300).collect();
        sizes.extend([383, 500, 511, 512, 513, 640, 1000, 1023, 1024, 1025, 1500, 2048, 3000, 5000]);
        for &size in &sizes {
            for range in [1, 2, 3, 7, (size as i32 / 4).max(1), (size as i32 * 4).max(1)] {
                for pattern in 0..5 {
                    let k = keys(&mut rng, size, range, pattern);
                    let entries: Vec<Entry> = k.iter().enumerate().map(|(i, &key)| Entry { key, id: i as i32 }).collect();
                    for algorithm in ["sort", "stable", "stable0", "heap"] {
                        if algorithm == "heap" && pattern != 0 {
                            continue;
                        }
                        let mut e = entries.clone();
                        let (d, count) = run(&mut e, algorithm);
                        out.push(format!("{algorithm} {size} {range} {pattern} {d:016x} {count}"));
                    }
                }
            }
        }
        for n in [24, 100, 128, 129, 200, 500, 1000, 2000, 5000] {
            let (d, count) = antiqsort(n);
            out.push(format!("antiqsort {n} {d:016x} {count}"));
        }
        // Doubles with signed zeros, sorted as arithmetic values.
        let mut rng = Rng(7);
        for size in (0..=300).chain([500, 1000, 1025, 3000]) {
            for pattern in 0..3 {
                let mut v: Vec<f64> = (0..size)
                    .map(|_| match rng.below(4) {
                        0 => 0.0,
                        1 => -0.0,
                        _ => (rng.below(5) as f64) - 2.0,
                    })
                    .collect();
                if pattern == 1 {
                    // Sorted by value, zeros in input order.
                    sort_arithmetic(&mut v);
                } else if pattern == 2 {
                    v.reverse();
                }
                sort_arithmetic(&mut v);
                let mut d = Digest::new();
                for x in &v {
                    d.add(x.to_bits());
                }
                out.push(format!("double {size} {pattern} {:016x}", d.0));
            }
        }
        out
    }

    #[test]
    fn matches_libcxx() {
        let expected = include_str!("../tests/cxx/sort.expected");
        let actual = scenarios();
        let expected: Vec<&str> = expected.lines().collect();
        assert_eq!(actual.len(), expected.len(), "number of scenarios");
        for (a, e) in actual.iter().zip(&expected) {
            assert_eq!(a, e);
        }
    }

    #[test]
    fn sorts() {
        let mut v = vec![5, 3, 9, 1, 1, 0, 7];
        sort(&mut v);
        assert_eq!(v, [0, 1, 1, 3, 5, 7, 9]);
        let mut v: Vec<i32> = (0..1000).map(|i| (i * 7919) % 1009).collect();
        let mut w = v.clone();
        w.sort();
        sort(&mut v);
        assert_eq!(v, w);
    }

    #[test]
    fn stops_at_the_first_error() {
        let mut v: Vec<i32> = (0..100).rev().collect();
        let mut calls = 0;
        let r = sort_by(&mut v, |a, b| {
            calls += 1;
            if calls == 50 { Err("boom") } else { Ok(a < b) }
        });
        assert_eq!(r, Err("boom"));
        assert_eq!(calls, 50);
        let mut w = v.clone();
        w.sort();
        assert_eq!(w, (0..100).collect::<Vec<_>>());
    }
}
