// SPDX-License-Identifier: GPL-3.0-or-later
//! The C library's math functions, called directly so results are bit-identical to the C model (the oracle links glibc's
//! libm). `sqrt`, `fabs`, `ceil` are exact in IEEE arithmetic and Rust's own; the rest go to libm by name. This is the one
//! `unsafe` block of the model crate outside the DPI glue.

unsafe extern "C" {
    #[link_name = "erfc"]
    fn c_erfc(x: f64) -> f64;
    #[link_name = "cos"]
    fn c_cos(x: f64) -> f64;
    #[link_name = "sin"]
    fn c_sin(x: f64) -> f64;
    #[link_name = "pow"]
    fn c_pow(x: f64, y: f64) -> f64;
    #[link_name = "log"]
    fn c_log(x: f64) -> f64;
    #[link_name = "log10"]
    fn c_log10(x: f64) -> f64;
    #[link_name = "fmod"]
    fn c_fmod(x: f64, y: f64) -> f64;
    #[link_name = "lround"]
    fn c_lround(x: f64) -> std::ffi::c_long;
}

macro_rules! wrap {
    ($($name:ident => $c:ident ($($a:ident),*) -> $t:ty;)*) => {$(
        #[inline]
        pub fn $name($($a: f64),*) -> $t {
            // SAFETY: pure libm functions of plain `f64` arguments.
            unsafe { $c($($a),*) as $t }
        }
    )*};
}

wrap! {
    erfc => c_erfc(x) -> f64;
    cos => c_cos(x) -> f64;
    sin => c_sin(x) -> f64;
    pow => c_pow(x, y) -> f64;
    log => c_log(x) -> f64;
    log10 => c_log10(x) -> f64;
    fmod => c_fmod(x, y) -> f64;
    lround => c_lround(x) -> i64;
}

#[cfg(test)]
mod tests {
    #[test]
    fn libm_answers_like_c() {
        assert_eq!(super::lround(2.5), 3);
        assert_eq!(super::lround(-2.5), -3);
        assert_eq!(super::erfc(0.0), 1.0);
    }
}
