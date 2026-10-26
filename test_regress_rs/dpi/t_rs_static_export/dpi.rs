pub fn bump(cx: &mut crate::DpiCx<'_>, a: i32) -> i32 { cx.note(a & 3) }
