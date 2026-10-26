pub fn str_len(s: &str) -> i32 { s.len() as i32 }
pub fn str_sum(s: &str) -> i32 { s.bytes().map(|b| b as i32).sum() }
