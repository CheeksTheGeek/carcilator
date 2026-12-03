// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Every numeric limit of the checkers goes through [`lim`] with a stable key. With the cargo feature `mutation`,
//! `DDR5MOD_MUTATE=<key>:<delta>` offsets that one limit by `delta`; `DDR5MOD_MUTATE_MARK=<file>` is written the first time the
//! named key is read (tools/ddr5mod/mutate.sh requires the marker, so a mutant whose key never ran cannot count as killed).
//! `tools/ddr5mod/mutate.sh` enumerates the keys from the `lim("<key>"` literals of the source tree (tests/catalogue.rs checks that the
//! documented list in docs/ref/ddr5mod/mutation-keys.txt matches).

#[cfg(feature = "mutation")]
fn spec() -> Option<&'static (String, i64)> {
    use std::sync::OnceLock;
    static S: OnceLock<Option<(String, i64)>> = OnceLock::new();
    S.get_or_init(|| {
        let full = std::env::var("DDR5MOD_MUTATE").ok()?;
        let (k, d) = full.rsplit_once(':')?;
        Some((k.to_string(), d.parse().ok()?))
    })
    .as_ref()
}

/// A limit: `base` unless the mutation hook names `key`.
#[allow(unused_variables)]
pub fn lim(key: &str, base: i64) -> i64 {
    #[cfg(feature = "mutation")]
    if let Some((k, d)) = spec()
        && k == key
    {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            if let Ok(p) = std::env::var("DDR5MOD_MUTATE_MARK") {
                let _ = std::fs::write(p, "applied\n");
            }
        });
        return base + d;
    }
    base
}

/// `lim` for unsigned picosecond values.
pub fn limu(key: &str, base: u64) -> u64 {
    lim(key, base as i64) as u64
}
