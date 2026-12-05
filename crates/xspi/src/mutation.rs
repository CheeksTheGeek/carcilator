// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Test-only limit mutation hook (cargo feature `mutation`, off by default). `XSPI_MUTATE=<name>:<delta>` offsets the named table limit
//! (`tCKMPW`, `tISUddr`, ...) by `delta` ps in the checker and the model; without the feature `delta` is always 0.

/// Offset in ps for the limit `name`.
pub fn delta(name: &str) -> i64 {
    #[cfg(feature = "mutation")]
    {
        if let Ok(v) = std::env::var("XSPI_MUTATE") {
            if let Some((n, d)) = v.rsplit_once(':') {
                if n == name {
                    hit();
                    return d.parse().unwrap_or(0);
                }
            }
        }
    }
    let _ = name;
    0
}

/// Write the applied marker (file named by XSPI_MUTATE_MARK) once per process.
#[cfg(feature = "mutation")]
pub fn hit() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if let Ok(p) = std::env::var("XSPI_MUTATE_MARK") {
            let _ = std::fs::write(p, "applied\n");
        }
    });
}
