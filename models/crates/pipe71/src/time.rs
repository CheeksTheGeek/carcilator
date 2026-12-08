// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! One time base for every limit: picoseconds as `u64`. A PCLK of 421.875 MHz has a period of 2370.37... ps, so a cycle count converts to time with an exact integer
//! division of `cycles * 10^12 / Hz` (floor) and limits are compared on the timestamps the caller supplies; a limit expressed as "N cycles" is compared as a cycle count.

/// Timestamp or duration in picoseconds.
pub type Ps = u64;

/// Time of the rising edge number `k` of a clock of `hz`, in ps (floor).
pub fn edge_ps(k: u64, hz: u64) -> Ps {
    ((k as u128 * 1_000_000_000_000u128) / hz as u128) as u64
}

/// `n` nanoseconds in ps.
pub const fn ns(n: u64) -> Ps {
    n * 1_000
}

/// `n` microseconds in ps.
pub const fn us(n: u64) -> Ps {
    n * 1_000_000
}

/// `n` milliseconds in ps.
pub const fn ms(n: u64) -> Ps {
    n * 1_000_000_000
}

/// Does a span of `cycles` PCLKs of `hz` last at most `limit` ps (exact: `cycles / hz <= limit`)?
pub fn cycles_within(cycles: u64, hz: u64, limit: Ps) -> bool {
    cycles as u128 * 1_000_000_000_000u128 <= limit as u128 * hz as u128
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_integer_periods_are_exact() {
        // 421.875 MHz: 2370.37 ps; 9 edges = 21333.33 ps
        assert_eq!(edge_ps(9, 421_875_000), 21_333);
        assert!(cycles_within(9, 421_875_000, 21_334));
        assert!(!cycles_within(9, 421_875_000, 21_333));
        // 8 cycles of 1 GHz = 8000 ps exactly
        assert!(cycles_within(8, 1_000_000_000, 8_000));
        assert!(!cycles_within(8, 1_000_000_000, 7_999));
    }
}
