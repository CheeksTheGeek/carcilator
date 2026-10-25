// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Drives `tests/c/user_dpi.c` (plain `svdpi.h` C, compiled by `build.rs`) against the Rust
//! DPI layer through the C ABI.

use carcilator_dpi::open_array::OpenArray;
use carcilator_dpi::scope::{register_scope, with_dpi_context};
use carcilator_dpi::{set_thread_context, svLogicVecVal};
use carcilator_rt::ContextRef;
use std::ffi::{CStr, c_char, c_void};

unsafe extern "C" {
    fn c_sum_1d(h: *mut c_void, info: *mut i32) -> i32;
    fn c_fill_2d(h: *mut c_void);
    fn c_read_2d(h: *mut c_void, i: i32, j: i32) -> i32;
    fn c_elem_ptr_2d(h: *mut c_void, i: i32, j: i32) -> i32;
    fn c_wide(h: *mut c_void, i: i32, out: *mut u32);
    fn c_logic(h: *mut c_void, out: *mut svLogicVecVal);
    fn c_bits_elem(h: *mut c_void) -> i32;
    fn c_oob(h: *mut c_void);
    fn c_scope(
        name: *mut c_char,
        cap: i32,
        file: *mut c_char,
        fcap: i32,
        line: *mut i32,
        out: *mut i32,
    ) -> i32;
    fn c_no_context() -> i32;
    fn c_version() -> *const c_char;
    fn c_get_partsel(dp: *mut u32, sp: *const u32, lsb: i32, w: i32);
    fn c_put_partsel(dp: *mut u32, s: u32, lbit: i32, w: i32);
    fn c_get_partsel_l(dp: *mut svLogicVecVal, sp: *const svLogicVecVal, lsb: i32, w: i32);
    fn c_put_partsel_l(dp: *mut svLogicVecVal, s: svLogicVecVal, lbit: i32, w: i32);
    fn c_get_bitsel(sp: *const u32, b: i32) -> i32;
    fn c_put_bitsel(dp: *mut u32, b: i32, v: i32);
    fn c_get_bitsel_l(sp: *const svLogicVecVal, b: i32) -> i32;
    fn c_put_bitsel_l(dp: *mut svLogicVecVal, b: i32, v: i32);
}

fn ctx() -> ContextRef {
    let c = ContextRef::for_test();
    set_thread_context(Some(c.clone()));
    // Keep every exported symbol alive for the C object (see `force_link`).
    assert_ne!(carcilator_dpi::force_link(), 0);
    c
}

fn captured(c: &ContextRef) -> String {
    String::from_utf8(c.take_captured()).unwrap()
}

const PATTERN: u128 = 0x0123_4567_89ab_cdef_fedc_ba98_7654_3210;

fn words(v: u128) -> [u32; 3] {
    [v as u32, (v >> 32) as u32, (v >> 64) as u32]
}
fn mask(w: u32) -> u128 {
    (1u128 << w) - 1
}

#[test]
fn part_selects_match_a_wide_integer_reference() {
    let _c = ctx();
    let src = words(PATTERN);
    let mut n = 0;
    for lsb in 0..96i32 {
        for w in 1..=(96 - lsb) {
            let mut dp = [0xffff_ffffu32; 3];
            unsafe { c_get_partsel(dp.as_mut_ptr(), src.as_ptr(), lsb, w) };
            let want = words((PATTERN >> lsb) & mask(w as u32));
            let nw = (w as usize).div_ceil(32);
            assert_eq!(dp[..nw], want[..nw], "get lsb={lsb} w={w}");
            // words past the selection are untouched
            assert!(dp[nw..].iter().all(|&x| x == 0xffff_ffff));
            n += 1;
        }
    }
    for lbit in 0..96i32 {
        for w in 1..=(96 - lbit).min(32) {
            let s = 0xa5c3_9e17u32;
            let mut dp = src;
            unsafe { c_put_partsel(dp.as_mut_ptr(), s, lbit, w) };
            let m = mask(w as u32) << lbit;
            let want = words((PATTERN & !m) | ((u128::from(s) << lbit) & m));
            // Aligned full words store `s` unmasked (width 32), which equals the masked form.
            assert_eq!(dp, want, "put lbit={lbit} w={w}");
            n += 1;
        }
    }
    println!("bit part-select cases checked: {n}");
}

#[test]
fn logic_part_selects_apply_to_both_planes() {
    let _c = ctx();
    let a = PATTERN;
    let b = !PATTERN.rotate_left(17);
    let to = |a: u128, b: u128| -> [svLogicVecVal; 3] {
        let (wa, wb) = (words(a), words(b));
        std::array::from_fn(|i| svLogicVecVal {
            aval: wa[i],
            bval: wb[i],
        })
    };
    let src = to(a, b);
    let mut n = 0;
    for lsb in 0..96i32 {
        for w in 1..=(96 - lsb) {
            let mut dp = [svLogicVecVal::default(); 3];
            unsafe { c_get_partsel_l(dp.as_mut_ptr(), src.as_ptr(), lsb, w) };
            let nw = (w as usize).div_ceil(32);
            let want = to((a >> lsb) & mask(w as u32), (b >> lsb) & mask(w as u32));
            assert_eq!(dp[..nw], want[..nw], "get lsb={lsb} w={w}");
            n += 1;
        }
    }
    for lbit in 0..96i32 {
        for w in 1..=(96 - lbit).min(32) {
            let s = svLogicVecVal {
                aval: 0x1357_9bdf,
                bval: 0xfeed_c0de,
            };
            let mut dp = src;
            unsafe { c_put_partsel_l(dp.as_mut_ptr(), s, lbit, w) };
            let m = mask(w as u32) << lbit;
            let want = to(
                (a & !m) | ((u128::from(s.aval) << lbit) & m),
                (b & !m) | ((u128::from(s.bval) << lbit) & m),
            );
            assert_eq!(dp, want, "put lbit={lbit} w={w}");
            n += 1;
        }
    }
    println!("logic part-select cases checked: {n}");
}

#[test]
fn bit_selects() {
    let _c = ctx();
    let mut v = words(PATTERN);
    for b in 0..96 {
        assert_eq!(
            unsafe { c_get_bitsel(v.as_ptr(), b) },
            ((PATTERN >> b) & 1) as i32
        );
    }
    unsafe {
        c_put_bitsel(v.as_mut_ptr(), 40, 1);
        c_put_bitsel(v.as_mut_ptr(), 41, 0);
        c_put_bitsel(v.as_mut_ptr(), 42, 3); // only bit 0 of the value is used
    }
    let want = (PATTERN | (1 << 40) | (1 << 42)) & !(1 << 41);
    assert_eq!(v, words(want));

    // Logic: value bit 0 -> aval, bit 1 -> bval; get returns aval | bval << 1.
    let mut l = [svLogicVecVal::default(); 3];
    for (b, val) in [(0, 0), (1, 1), (33, 2), (70, 3)] {
        unsafe { c_put_bitsel_l(l.as_mut_ptr(), b, val) };
        assert_eq!(unsafe { c_get_bitsel_l(l.as_ptr(), b) }, val, "bit {b}");
    }
    assert_eq!(l[1].bval, 1 << 1);
    assert_eq!(l[1].aval, 0);
    assert_eq!(
        l[2],
        svLogicVecVal {
            aval: 1 << 6,
            bval: 1 << 6
        }
    );
}

#[test]
fn one_dimensional_queries_and_element_reads() {
    let _c = ctx();
    // [4:0] is descending (increment 1 per the LRM: left >= right), [2:6] ascending (-1).
    let mut data: [u32; 5] = [10, 20, 30, 40, 50];
    let desc = OpenArray::new(data.as_mut_ptr().cast(), 32, &[(4, 0)]);
    let mut info = [0i32; 9];
    assert_eq!(unsafe { c_sum_1d(desc.handle(), info.as_mut_ptr()) }, 150);
    // dims, low, high, left, right, increment, size, bytes, has-ptr
    assert_eq!(info, [1, 0, 4, 4, 0, 1, 5, 20, 1]);

    let asc = OpenArray::new(data.as_mut_ptr().cast(), 32, &[(2, 6)]);
    assert_eq!(unsafe { c_sum_1d(asc.handle(), info.as_mut_ptr()) }, 150);
    assert_eq!(info, [1, 2, 6, 2, 6, -1, 5, 20, 1]);

    let nonstd = OpenArray::new(data.as_mut_ptr().cast(), 32, &[(4, 0)]).non_std_layout();
    unsafe { c_sum_1d(nonstd.handle(), info.as_mut_ptr()) };
    assert_eq!(
        (info[7], info[8]),
        (0, 0),
        "no size/pointer without C layout"
    );
}

#[test]
fn two_dimensional_variadic_access() {
    let c = ctx();
    // [1:3][3:0]: rows ascending, columns descending; storage is low-to-high regardless.
    let mut data = [0u32; 12];
    let a = OpenArray::new(data.as_mut_ptr().cast(), 32, &[(1, 3), (3, 0)]);
    unsafe { c_fill_2d(a.handle()) };
    for i in 1..=3 {
        for j in 0..=3 {
            let slot = (i - 1) as usize * 4 + j as usize;
            assert_eq!(data[slot], (i * 100 + j) as u32, "storage ({i},{j})");
            assert_eq!(unsafe { c_read_2d(a.handle(), i, j) }, i * 100 + j);
            assert_eq!(unsafe { c_elem_ptr_2d(a.handle(), i, j) }, i * 100 + j);
        }
    }
    assert_eq!(captured(&c), "");
    // Out-of-range pointer lookups are NULL.
    assert_eq!(unsafe { c_elem_ptr_2d(a.handle(), 4, 0) }, -1);
    assert_eq!(
        captured(&c),
        "%Warning: DPI svOpenArrayHandle function index 1 out of bounds; 4 outside [1:3].\n"
    );
}

#[test]
fn element_widths_and_four_state() {
    let _c = ctx();
    let mut wide = [0u32; 9]; // three 80-bit elements, 3 words each
    wide[..3].copy_from_slice(&[0x1111_1111, 0x2222_2222, 0x3333]);
    let a = OpenArray::new(wide.as_mut_ptr().cast(), 80, &[(0, 2)]);
    let mut out = [0u32; 3];
    unsafe { c_wide(a.handle(), 0, out.as_mut_ptr()) };
    assert_eq!(out, [0x1111_1111, 0x2222_2222, 0x3333]);
    assert_eq!(wide[3..6], [0x3333, 0x2222_2222, 0x1111_1111]);

    let mut q = [0x1_2345_6789u64, 0];
    let b = OpenArray::new(q.as_mut_ptr().cast(), 64, &[(0, 1)]);
    let mut l = [svLogicVecVal { aval: 7, bval: 7 }; 2];
    unsafe { c_logic(b.handle(), l.as_mut_ptr()) };
    assert_eq!(
        l[0],
        svLogicVecVal {
            aval: 0x2345_6789,
            bval: 0
        }
    );
    assert_eq!(l[1], svLogicVecVal { aval: 1, bval: 0 });
    // Put stores the aval plane of both words (bval ignored).
    assert_eq!(q[1], 0x9abc_def0_1234_5678);

    let mut bytes = [0u8, 0u8];
    let c8 = OpenArray::new(bytes.as_mut_ptr().cast(), 1, &[(0, 1)]);
    assert_eq!(unsafe { c_bits_elem(c8.handle()) }, 10);
    assert_eq!(bytes, [1, 0]);
}

#[test]
fn bad_indices_warn_and_do_nothing() {
    let c = ctx();
    let mut data = [5u32; 2];
    let a = OpenArray::new(data.as_mut_ptr().cast(), 32, &[(0, 1)]);
    unsafe { c_oob(a.handle()) };
    assert_eq!(
        captured(&c),
        "%Warning: DPI svOpenArrayHandle function index 1 out of bounds; 9999 outside [0:1].\n\
         %Warning: DPI svOpenArrayHandle function called on 1 dimensional array using 2 dimensional function.\n"
    );
    assert_eq!(data, [5, 5]);
}

#[test]
fn scope_context_time_and_user_data() {
    let c = ctx();
    c.set_timeunit(-9);
    c.set_timeprecision(-12);
    c.set_time(0x3_0000_0005);
    let s = register_scope("top.sub", -6);

    // Outside a context import, svGetScope warns and returns NULL.
    assert_eq!(unsafe { c_no_context() }, 1);
    assert_eq!(
        captured(&c),
        "%Warning: DPI C Function called by Verilog DPI import with missing 'context' keyword.\n"
    );

    let (mut name, mut file) = ([0 as c_char; 64], [0 as c_char; 64]);
    let (mut line, mut out) = (0i32, [0i32; 7]);
    let ok = with_dpi_context(s, c"t/top.sv", 42, || unsafe {
        c_scope(
            name.as_mut_ptr(),
            64,
            file.as_mut_ptr(),
            64,
            &mut line,
            out.as_mut_ptr(),
        )
    });
    assert_eq!(ok, 1);
    assert_eq!(unsafe { CStr::from_ptr(name.as_ptr()) }, c"top.sub");
    assert_eq!(unsafe { CStr::from_ptr(file.as_ptr()) }, c"t/top.sv");
    assert_eq!(line, 42);
    // found-by-name, user data, time low, time high, scope unit, global unit, precision
    assert_eq!(out, [1, 42, 5, 3, -6, -9, -12]);
    assert_eq!(captured(&c), "");

    // The context ends with the call.
    assert_eq!(unsafe { c_no_context() }, 1);
    assert!(captured(&c).starts_with("%Warning: DPI C Function"));
}

#[test]
fn version_string() {
    assert_eq!(unsafe { CStr::from_ptr(c_version()) }, c"1800-2005");
}
