//! C `printf` conversions the trace writers rely on (`%.16g`).

/// `printf("%.<prec>g", x)` as glibc renders it.
pub fn fmt_g(x: f64, prec: usize) -> String {
    if x.is_nan() {
        return if x.is_sign_negative() { "-nan" } else { "nan" }.to_string();
    }
    if x.is_infinite() {
        return if x < 0.0 { "-inf" } else { "inf" }.to_string();
    }
    let p = if prec == 0 { 1 } else { prec };
    if x == 0.0 {
        return if x.is_sign_negative() { "-0" } else { "0" }.to_string();
    }
    // Exponent after rounding to p significant digits.
    let e = format!("{:.*e}", p - 1, x);
    let (mant, exp) = e.split_once('e').expect("exp format");
    let exp: i32 = exp.parse().expect("exp value");
    if exp >= -4 && exp < p as i32 {
        let s = format!("{:.*}", (p as i32 - 1 - exp) as usize, x);
        strip_zeros(&s)
    } else {
        let m = strip_zeros(mant);
        let sign = if exp < 0 { '-' } else { '+' };
        format!("{m}e{sign}{:02}", exp.abs())
    }
}

fn strip_zeros(s: &str) -> String {
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::fmt_g;

    #[test]
    fn matches_c() {
        assert_eq!(fmt_g(1.5, 16), "1.5");
        assert_eq!(fmt_g(100.0, 16), "100");
        assert_eq!(fmt_g(0.1, 16), "0.1");
        assert_eq!(fmt_g(1e-5, 16), "1e-05");
        assert_eq!(fmt_g(1e16, 16), "1e+16");
        assert_eq!(fmt_g(123456789012345.0, 16), "123456789012345");
        assert_eq!(fmt_g(-2.5e-7, 16), "-2.5e-07");
        assert_eq!(fmt_g(1.0 / 3.0, 16), "0.3333333333333333");
    }
}
