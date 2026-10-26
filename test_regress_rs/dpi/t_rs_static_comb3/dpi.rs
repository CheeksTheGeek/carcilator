pub fn poke(cx: &mut crate::DpiCx<'_>, x: i32) -> i32 { cx.set_v(x % 5) }
