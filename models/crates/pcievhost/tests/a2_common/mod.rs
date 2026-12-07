// SPDX-License-Identifier: GPL-3.0-or-later
//! Shared helpers of the group A2 tests: the C KATs' `report`/`check_int` and their xorshift32 generator.
#![allow(dead_code)]

/// Accumulates `[PASS]`/`[FAIL]` lines the way the C KAT binaries print them.
#[derive(Default)]
pub struct Rep {
    pub fail: bool,
    pub lines: Vec<String>,
}

impl Rep {
    pub fn new() -> Rep {
        Rep::default()
    }

    /// C `report(name, ok)`.
    pub fn report(&mut self, name: &str, ok: bool) {
        let line = format!("[{}] {}", if ok { "PASS" } else { "FAIL" }, name);
        println!("{line}");
        self.lines.push(line);
        if !ok {
            self.fail = true;
        }
    }

    /// C `check_int(name, got, want)`.
    pub fn check_int(&mut self, name: &str, got: i64, want: i64) {
        if got != want {
            let line = format!("[FAIL] {name}: got {got}, want {want}");
            println!("{line}");
            self.lines.push(line);
            self.fail = true;
        } else {
            let line = format!("[PASS] {name} (= {got})");
            println!("{line}");
            self.lines.push(line);
        }
    }

    /// Fail the Rust test if any line failed.
    pub fn finish(&self) {
        assert!(!self.fail, "KAT failures:\n{}", self.lines.iter().filter(|l| l.starts_with("[FAIL]")).cloned().collect::<Vec<_>>().join("\n"));
    }
}

/// Deterministic xorshift64* generator for the differential tests (same seed, same inputs on every run).
pub struct Rng(pub u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    pub fn u32(&mut self) -> u32 {
        (self.next_u64() >> 32) as u32
    }

    /// Uniform in `0..n` (`n > 0`).
    pub fn below(&mut self, n: u32) -> u32 {
        self.u32() % n
    }

    /// Uniform in `lo..=hi`.
    pub fn range(&mut self, lo: i32, hi: i32) -> i32 {
        lo + self.below((hi - lo + 1) as u32) as i32
    }

    pub fn byte(&mut self) -> u8 {
        (self.u32() >> 8) as u8
    }

    pub fn fill(&mut self, buf: &mut [u8]) {
        for b in buf.iter_mut() {
            *b = self.byte();
        }
    }

    pub fn chance(&mut self, num: u32, den: u32) -> bool {
        self.below(den) < num
    }
}

/// The KATs' xorshift32 (`rng ^= rng<<13; rng ^= rng>>17; rng ^= rng<<5`).
pub struct Xs(pub u32);

impl Xs {
    pub fn rnd(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
}
