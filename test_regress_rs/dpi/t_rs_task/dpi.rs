pub fn divmod(a: i32, b: i32, q: &mut i32, r: &mut i32, calls: &mut i32) -> i32 {
    *q = a / b;
    *r = a % b;
    *calls += 1;
    0
}
