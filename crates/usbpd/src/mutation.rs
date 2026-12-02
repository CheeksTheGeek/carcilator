// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Mutation hooks of the rule checker. Without the `mutation` feature `lim` is the identity (and `off` is false), so the hooks cost nothing. With the feature the environment
//! variable `USBPD_MUTATE` selects one mutant of the checker: `<limit>:<delta>` shifts the named numeric limit by `delta` (+1 / -1 in the unit of the limit), `off:<rule id>` makes the
//! checker drop every report of that rule. `USBPD_MUTATE_MARK` names a file that is created the first time the mutant's limit is evaluated (a mutant whose limit is never reached by
//! a test is reported `na`, not `survived`). Used by `tools/usbpd/mutate.sh`.

#[cfg(feature = "mutation")]
mod imp {
    use std::sync::OnceLock;

    fn spec() -> &'static Option<(String, i64)> {
        static S: OnceLock<Option<(String, i64)>> = OnceLock::new();
        S.get_or_init(|| {
            let v = std::env::var("USBPD_MUTATE").ok()?;
            let (n, d) = v.rsplit_once(':')?;
            if n == "off" {
                return Some((format!("off:{d}"), 0));
            }
            Some((n.to_string(), d.parse().ok()?))
        })
    }

    fn mark() {
        static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if !DONE.swap(true, std::sync::atomic::Ordering::Relaxed)
            && let Ok(p) = std::env::var("USBPD_MUTATE_MARK")
        {
            let _ = std::fs::write(p, b"1");
        }
    }

    pub fn lim(name: &str, v: i64) -> i64 {
        match spec() {
            Some((n, d)) if n == name => {
                mark();
                v + d
            }
            _ => v,
        }
    }

    pub fn off(id: &str) -> bool {
        match spec() {
            Some((n, _)) if n.strip_prefix("off:") == Some(id) => {
                mark();
                true
            }
            _ => false,
        }
    }
}

#[cfg(not(feature = "mutation"))]
mod imp {
    #[inline(always)]
    pub fn lim(_: &str, v: i64) -> i64 {
        v
    }
    #[inline(always)]
    pub fn off(_: &str) -> bool {
        false
    }
}

/// A numeric limit of the checker (the value of the specification) that a mutant may shift.
#[inline(always)]
pub fn lim(name: &str, v: i64) -> i64 {
    imp::lim(name, v)
}

/// The same for the unsigned quantities (picoseconds, counts).
#[inline(always)]
pub fn limu(name: &str, v: u64) -> u64 {
    imp::lim(name, v as i64).max(0) as u64
}

/// Is the rule `id` switched off by the selected mutant?
#[inline(always)]
pub fn off(id: &str) -> bool {
    imp::off(id)
}
