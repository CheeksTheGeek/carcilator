// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of libstdc++ 14 `std::stable_sort` (bits/stl_algo.h) for random-access ranges.
//!
//! Verilator sorts with comparators that are NOT strict weak orderings
//! (`V3GraphEdge::sortCmp` returns 0 against zero-weight edges, which is not
//! transitive), so the result depends on the exact algorithm; reproducing it
//! is the only way to match the reference.  The temporary buffer is always large
//! enough (`(n+1)/2`), so the `_adaptive` path is the one taken
//! (stl_algo.h:4934 `__stable_sort`).

/// `__insertion_sort` (stl_algo.h:1770).
fn insertion_sort<T: Copy>(s: &mut [T], comp: &mut impl FnMut(&T, &T) -> bool) {
    if s.is_empty() {
        return;
    }
    for i in 1..s.len() {
        if comp(&s[i], &s[0]) {
            let val = s[i];
            s.copy_within(0..i, 1);
            s[0] = val;
        } else {
            // __unguarded_linear_insert
            let val = s[i];
            let mut last = i;
            while comp(&val, &s[last - 1]) {
                s[last] = s[last - 1];
                last -= 1;
            }
            s[last] = val;
        }
    }
}

/// `__chunk_insertion_sort` (stl_algo.h:2658).
fn chunk_insertion_sort<T: Copy>(s: &mut [T], chunk: usize, comp: &mut impl FnMut(&T, &T) -> bool) {
    let mut first = 0;
    while s.len() - first >= chunk {
        insertion_sort(&mut s[first..first + chunk], comp);
        first += chunk;
    }
    insertion_sort(&mut s[first..], comp);
}

/// `__move_merge` (stl_algo.h:2607); `out.len() == a.len() + b.len()`.
fn move_merge<T: Copy>(a: &[T], b: &[T], out: &mut [T], comp: &mut impl FnMut(&T, &T) -> bool) {
    let (mut i, mut j, mut r) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        if comp(&b[j], &a[i]) {
            out[r] = b[j];
            j += 1;
        } else {
            out[r] = a[i];
            i += 1;
        }
        r += 1;
    }
    while i < a.len() {
        out[r] = a[i];
        i += 1;
        r += 1;
    }
    while j < b.len() {
        out[r] = b[j];
        j += 1;
        r += 1;
    }
}

/// `__merge_sort_loop` (stl_algo.h:2633).
fn merge_sort_loop<T: Copy>(
    src: &[T],
    dst: &mut [T],
    step: usize,
    comp: &mut impl FnMut(&T, &T) -> bool,
) {
    let two = 2 * step;
    let mut first = 0;
    while src.len() - first >= two {
        move_merge(
            &src[first..first + step],
            &src[first + step..first + two],
            &mut dst[first..first + two],
            comp,
        );
        first += two;
    }
    let step = (src.len() - first).min(step);
    move_merge(
        &src[first..first + step],
        &src[first + step..],
        &mut dst[first..],
        comp,
    );
}

/// `__merge_sort_with_buffer` (stl_algo.h:2674); `buf.len() >= s.len()`.
fn merge_sort_with_buffer<T: Copy>(
    s: &mut [T],
    buf: &mut [T],
    comp: &mut impl FnMut(&T, &T) -> bool,
) {
    let len = s.len();
    let mut step = 7usize; // _S_chunk_size
    chunk_insertion_sort(s, step, comp);
    while step < len {
        merge_sort_loop(s, &mut buf[..len], step, comp);
        step *= 2;
        merge_sort_loop(&buf[..len], s, step, comp);
        step *= 2;
    }
}

/// `__merge_adaptive` (stl_algo.h:2359) with `__move_merge_adaptive[_backward]`.
fn merge_adaptive<T: Copy>(
    s: &mut [T],
    middle: usize,
    buf: &mut [T],
    comp: &mut impl FnMut(&T, &T) -> bool,
) {
    let n = s.len();
    let (len1, len2) = (middle, n - middle);
    if len1 <= len2 {
        buf[..len1].copy_from_slice(&s[..middle]);
        let (mut i, mut j, mut r) = (0, middle, 0);
        while i < len1 && j < n {
            if comp(&s[j], &buf[i]) {
                s[r] = s[j];
                j += 1;
            } else {
                s[r] = buf[i];
                i += 1;
            }
            r += 1;
        }
        while i < len1 {
            s[r] = buf[i];
            i += 1;
            r += 1;
        }
    } else {
        buf[..len2].copy_from_slice(&s[middle..]);
        if len2 == 0 {
            return;
        }
        // __move_merge_adaptive_backward (stl_algo.h:2277)
        let mut l1 = middle as isize - 1;
        let mut l2 = len2 as isize - 1;
        let mut res = n;
        loop {
            if comp(&buf[l2 as usize], &s[l1 as usize]) {
                res -= 1;
                s[res] = s[l1 as usize];
                if l1 == 0 {
                    // move_backward(first2, ++last2, result)
                    let cnt = (l2 + 1) as usize;
                    for k in (0..cnt).rev() {
                        res -= 1;
                        s[res] = buf[k];
                    }
                    return;
                }
                l1 -= 1;
            } else {
                res -= 1;
                s[res] = buf[l2 as usize];
                if l2 == 0 {
                    return;
                }
                l2 -= 1;
            }
        }
    }
}

/// `std::stable_sort(first, last, comp)` where `comp(a, b)` is "a goes before b".
pub fn stable_sort_by<T: Copy>(v: &mut [T], mut comp: impl FnMut(&T, &T) -> bool) {
    let n = v.len();
    if n == 0 {
        return;
    }
    let half = n.div_ceil(2);
    let mut buf = vec![v[0]; half];
    let (a, b) = v.split_at_mut(half);
    merge_sort_with_buffer(a, &mut buf, &mut comp);
    merge_sort_with_buffer(b, &mut buf, &mut comp);
    merge_adaptive(v, half, &mut buf, &mut comp);
}
