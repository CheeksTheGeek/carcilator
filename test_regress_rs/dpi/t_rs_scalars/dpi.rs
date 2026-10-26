pub fn f_byte(a: i8) -> i8 { a.wrapping_mul(2) }
pub fn f_short(a: i16) -> i16 { a.wrapping_sub(1) }
pub fn f_int(a: i32, b: i32) -> i32 { a.wrapping_add(b) }
pub fn f_long(a: i64) -> i64 { a.wrapping_add(7) }
pub fn f_bit(a: bool, b: bool) -> bool { a ^ b }
pub fn f_real(a: f64) -> f64 { a * 3.0 }
pub fn f_sreal(a: f32) -> f32 { a + 0.5 }
pub fn f_unsigned(a: u32) -> i32 { (a >> 4) as i32 }
