use std::sync::atomic::{AtomicI32, Ordering};
static ACC: AtomicI32 = AtomicI32::new(100);
pub fn next(step: i32) -> i32 { ACC.fetch_add(step, Ordering::Relaxed) + step }
