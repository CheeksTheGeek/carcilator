// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// DPI module of func_probe.sv.
use carcilator_rt::native::bitvec::BitVec;

pub fn t_str(s: &str) {
    println!("PROBE str {s}");
}
pub fn t_struct(s: &BitVec, o: &mut BitVec) {
    *o = s.clone();
}
pub fn t_logic(a: &BitVec, o: &mut BitVec) {
    println!("PROBE logic in val={:?} unk={:?}", a.val_plane(), a.unk_plane());
    *o = a.clone();
}
pub fn t_wide(a: &BitVec, o: &mut BitVec) {
    *o = a.clone();
}
pub fn t_byte(a: u8, b: u16, c: i64) -> u8 {
    println!("PROBE byte args {a} {b} {c}");
    a.wrapping_add(1)
}
pub fn t_ret16(a: &BitVec) -> u16 {
    a.val_plane()[0] as u16
}
pub fn c_call(cx: &mut crate::DpiCx<'_>, x: i32) -> i32 {
    println!("PROBE c_call scope={}", cx.scope());
    cx.e_add(x, 100)
}
pub fn c_nest(cx: &mut crate::DpiCx<'_>, x: i32) -> i32 {
    println!("PROBE c_nest scope={}", cx.scope());
    cx.e_nest(x)
}
pub fn c_task(cx: &mut crate::DpiCx<'_>, x: i32, r: &mut i32) -> i32 {
    *r = cx.e_add(x, 1);
    0
}
pub fn c_wait_task(cx: &mut crate::DpiCx<'_>, n: i32) -> i32 {
    cx.e_wait(n);
    0
}
