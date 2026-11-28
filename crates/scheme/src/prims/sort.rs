//! Sorting (libguile/sort.c and quicksort.i.c).
//!
//! The algorithms are Guile's own, so that a predicate is called on the
//! same pairs of elements in the same order, and unstable sorts leave
//! equal elements in the same order: lists are merge-sorted by relinking
//! their pairs, vectors are quicksorted (`sort!`) or merge-sorted
//! (`stable-sort!`) in place.

use crate::error::{self, R};
use crate::eval::apply;
use crate::prim;
use crate::value::{Value, Vector};

fn truthy(v: Value) -> bool {
    !v.is_false()
}

fn less_p(less: Value, a: Value, b: Value) -> R<bool> {
    Ok(truthy(apply(less, &[a, b])?))
}

/// `SCM_VALIDATE_LIST_COPYLEN`: the length of a proper list.
fn list_length(subr: &str, pos: usize, v: Value) -> R<usize> {
    match v.list_len() {
        Some(n) => Ok(n),
        None => error::wrong_type(subr, pos, v),
    }
}

/// `scm_array_get_handle` on something that is not an array.
pub(crate) fn not_an_array<T>(v: Value) -> R<T> {
    error::scm_error(
        crate::sym!("wrong-type-arg"),
        "",
        "Wrong type (expecting ~A): ~S",
        Value::list(&[Value::str("array"), v]),
        Value::list(&[v]),
    )
}

fn car(v: Value) -> Value {
    v.as_pair().expect("pair").car()
}

fn cdr(v: Value) -> Value {
    v.as_pair().expect("pair").cdr()
}

fn set_cdr(v: Value, x: Value) {
    v.as_pair().expect("pair").set_cdr(x);
}

/// `scm_merge_list_x`: merges two sorted lists of the given lengths by
/// relinking their pairs.
fn merge_list_x(mut alist: Value, mut blist: Value, mut alen: usize, mut blen: usize, less: Value) -> R {
    if alist.is_nil() {
        return Ok(blist);
    }
    if blist.is_nil() {
        return Ok(alist);
    }
    let build;
    if less_p(less, car(blist), car(alist))? {
        build = blist;
        blist = cdr(blist);
        blen -= 1;
    } else {
        build = alist;
        alist = cdr(alist);
        alen -= 1;
    }
    let mut last = build;
    while alen > 0 && blen > 0 {
        if less_p(less, car(blist), car(alist))? {
            set_cdr(last, blist);
            blist = cdr(blist);
            blen -= 1;
        } else {
            set_cdr(last, alist);
            alist = cdr(alist);
            alen -= 1;
        }
        last = cdr(last);
    }
    if alen > 0 && blen == 0 {
        set_cdr(last, alist);
    } else if alen == 0 && blen > 0 {
        set_cdr(last, blist);
    }
    Ok(build)
}

/// `scm_merge_list_step`: sorts the first `n` elements of `*seq` (Richard
/// O'Keefe's merge sort, as in slib), advancing `*seq` past them.
fn merge_list_step(seq: &mut Value, less: Value, n: usize) -> R {
    if n > 2 {
        let mid = n / 2;
        let a = merge_list_step(seq, less, mid)?;
        let b = merge_list_step(seq, less, n - mid)?;
        return merge_list_x(a, b, mid, n - mid, less);
    }
    if n == 2 {
        let p = *seq;
        let rest = cdr(p);
        let x = car(p);
        let y = car(rest);
        *seq = cdr(rest);
        set_cdr(rest, Value::NIL);
        if less_p(less, y, x)? {
            p.as_pair().expect("pair").set_car(y);
            rest.as_pair().expect("pair").set_car(x);
        }
        return Ok(p);
    }
    if n == 1 {
        let p = *seq;
        *seq = cdr(p);
        set_cdr(p, Value::NIL);
        return Ok(p);
    }
    Ok(Value::NIL)
}

/// Discontinue quicksort when a partition gets below this size.
const MAX_THRESH: isize = 4;

fn buggy_less<T>() -> R<T> {
    error::misc("", "buggy less predicate used when sorting", &[])
}

/// `quicksort` (glibc's qsort, adapted by Roland Orre): sorts the elements
/// `lbnd..=ubnd` of the vector in place.
fn quicksort(vec: &Vector, lbnd: isize, ubnd: isize, less: Value) -> R<()> {
    let get = |i: isize| vec.get(i as usize);
    let set = |i: isize, v: Value| vec.set(i as usize, v);
    let swap = |a: isize, b: isize| {
        let tmp = get(a);
        set(a, get(b));
        set(b, tmp);
    };

    if ubnd - lbnd + 1 > MAX_THRESH {
        let mut lo = lbnd;
        let mut hi = ubnd;
        // The explicit stack of partitions still to sort; the bottom
        // entry stands for the empty stack of the C code.
        let mut stack: Vec<(isize, isize)> = Vec::new();
        let mut running = true;
        while running {
            let mid = lo + (hi - lo) / 2;

            // Select the median of LO, MID and HI, and sort these three.
            if less_p(less, get(mid), get(lo))? {
                swap(mid, lo);
            }
            if less_p(less, get(hi), get(mid))? {
                swap(mid, hi);
                if less_p(less, get(mid), get(lo))? {
                    swap(mid, lo);
                }
            }

            let pivot = get(mid);
            let mut left = lo + 1;
            let mut right = hi - 1;

            // Collapse the walls.
            loop {
                while less_p(less, get(left), pivot)? {
                    left += 1;
                    if left > hi {
                        return buggy_less();
                    }
                }
                while less_p(less, pivot, get(right))? {
                    right -= 1;
                    if right < lo {
                        return buggy_less();
                    }
                }
                if left < right {
                    swap(left, right);
                    left += 1;
                    right -= 1;
                } else if left == right {
                    left += 1;
                    right -= 1;
                    break;
                }
                if left > right {
                    break;
                }
            }

            // Push the larger partition and continue with the smaller one;
            // partitions below the threshold are left to insertion sort.
            if right - lo <= MAX_THRESH {
                if hi - left <= MAX_THRESH {
                    match stack.pop() {
                        Some((l, h)) => (lo, hi) = (l, h),
                        None => running = false,
                    }
                } else {
                    lo = left;
                }
            } else if hi - left <= MAX_THRESH {
                hi = right;
            } else if right - lo > hi - left {
                stack.push((lo, right));
                lo = left;
            } else {
                stack.push((left, hi));
                hi = right;
            }
        }
    }

    // Insertion sort of the partially sorted vector.
    let end = ubnd;
    // Quirk: the threshold is compared with an absolute index, not with
    // the distance from `lbnd`.
    let thresh = end.min(MAX_THRESH);
    let mut tmp = lbnd;

    // Put the smallest element of the first partition first, as a
    // sentinel for the inner loop.
    let mut run = tmp + 1;
    while run <= thresh {
        if less_p(less, get(run), get(tmp))? {
            tmp = run;
        }
        run += 1;
    }
    if tmp != lbnd {
        swap(tmp, lbnd);
    }

    run = lbnd + 1;
    loop {
        run += 1;
        if run > end {
            break;
        }
        tmp = run - 1;
        while less_p(less, get(run), get(tmp))? {
            if tmp == lbnd {
                return buggy_less();
            }
            tmp -= 1;
        }
        tmp += 1;
        if tmp != run {
            let to_insert = get(run);
            let mut hi = run;
            let mut lo = run - 1;
            while lo >= tmp {
                set(hi, get(lo));
                hi = lo;
                lo -= 1;
            }
            set(hi, to_insert);
        }
    }
    Ok(())
}

/// `scm_merge_vector_x`.
fn merge_vector_x(vec: &Vector, temp: &mut [Value], less: Value, low: usize, mid: usize, high: usize) -> R<()> {
    let mut i1 = low;
    let mut i2 = mid + 1;
    let mut it = low;
    while i1 <= mid && i2 <= high {
        if less_p(less, vec.get(i2), vec.get(i1))? {
            temp[it] = vec.get(i2);
            i2 += 1;
        } else {
            temp[it] = vec.get(i1);
            i1 += 1;
        }
        it += 1;
    }
    while i1 <= mid {
        temp[it] = vec.get(i1);
        it += 1;
        i1 += 1;
    }
    while i2 <= high {
        temp[it] = vec.get(i2);
        it += 1;
        i2 += 1;
    }
    for (i, &v) in temp.iter().enumerate().take(high + 1).skip(low) {
        vec.set(i, v);
    }
    Ok(())
}

/// `scm_merge_vector_step`.
fn merge_vector_step(vec: &Vector, temp: &mut [Value], less: Value, low: usize, high: usize) -> R<()> {
    if high > low {
        let mid = (low + high) / 2;
        merge_vector_step(vec, temp, less, low, mid)?;
        merge_vector_step(vec, temp, less, mid + 1, high)?;
        merge_vector_x(vec, temp, less, low, mid, high)?;
    }
    Ok(())
}

/// `sort!`.
pub fn sort_x(items: Value, less: Value) -> R {
    if items.is_nil() {
        return Ok(items);
    }
    if items.is_pair() {
        let len = list_length("sort!", 1, items)?;
        let mut seq = items;
        return merge_list_step(&mut seq, less, len);
    }
    if let Some(vec) = items.get::<Vector>() {
        quicksort(vec, 0, vec.len() as isize - 1, less)?;
        return Ok(items);
    }
    error::wrong_type("sort!", 1, items)
}

/// `stable-sort!`.
pub fn stable_sort_x(items: Value, less: Value) -> R {
    if items.is_nil() {
        return Ok(items);
    }
    if items.is_pair() {
        let len = list_length("stable-sort!", 1, items)?;
        let mut seq = items;
        return merge_list_step(&mut seq, less, len);
    }
    if let Some(vec) = items.get::<Vector>() {
        if vec.is_empty() {
            return Ok(items);
        }
        let mut temp = vec![Value::UNDEFINED; vec.len()];
        merge_vector_step(vec, &mut temp, less, 0, vec.len() - 1)?;
        return Ok(items);
    }
    error::wrong_type("stable-sort!", 1, items)
}

fn list_copy(items: Value) -> Value {
    Value::list(&items.list_to_vec().unwrap_or_default())
}

pub(crate) fn init() {
    prim!("sort!", 2, 0, false, |a| sort_x(a[0], a[1]));
    prim!("sort", 2, 0, false, |a| {
        if a[0].is_nil() {
            return Ok(a[0]);
        }
        if a[0].is_pair() {
            let len = list_length("sort", 1, a[0])?;
            let mut seq = list_copy(a[0]);
            return merge_list_step(&mut seq, a[1], len);
        }
        if let Some(vec) = a[0].get::<Vector>() {
            return sort_x(Value::vector(vec.to_vec()), a[1]);
        }
        error::wrong_type("sort", 1, a[0])
    });
    prim!("stable-sort!", 2, 0, false, |a| stable_sort_x(a[0], a[1]));
    prim!("stable-sort", 2, 0, false, |a| {
        if a[0].is_nil() {
            return Ok(Value::NIL);
        }
        if a[0].is_pair() {
            let len = list_length("stable-sort", 1, a[0])?;
            let mut seq = list_copy(a[0]);
            return merge_list_step(&mut seq, a[1], len);
        }
        match a[0].get::<Vector>() {
            Some(vec) => stable_sort_x(Value::vector(vec.to_vec()), a[1]),
            None => not_an_array(a[0]),
        }
    });
    prim!("sort-list!", 2, 0, false, |a| {
        let len = list_length("sort-list!", 1, a[0])?;
        let mut seq = a[0];
        merge_list_step(&mut seq, a[1], len)
    });
    prim!("sort-list", 2, 0, false, |a| {
        let len = list_length("sort-list", 1, a[0])?;
        let mut seq = list_copy(a[0]);
        merge_list_step(&mut seq, a[1], len)
    });
    prim!("restricted-vector-sort!", 4, 0, false, |a| {
        const SUBR: &str = "restricted-vector-sort!";
        let spos = crate::prims::int_arg(SUBR, 3, a[2])? as isize;
        let epos = crate::prims::int_arg(SUBR, 4, a[3])? as isize - 1;
        let Some(vec) = a[0].get::<Vector>() else { return not_an_array(a[0]) };
        if spos < 0 {
            return error::scm_error(
                crate::sym!("out-of-range"),
                SUBR,
                "startpos ~s out of range of ~s",
                Value::list(&[a[2], a[0]]),
                Value::list(&[a[2]]),
            );
        }
        if epos > vec.len() as isize - 1 {
            return error::scm_error(
                crate::sym!("out-of-range"),
                SUBR,
                "endpos ~s out of range of ~s",
                Value::list(&[a[3], a[0]]),
                Value::list(&[a[3]]),
            );
        }
        quicksort(vec, spos, epos, a[1])?;
        Ok(Value::UNSPECIFIED)
    });
}
