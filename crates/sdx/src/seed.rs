// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Seeds of the end-to-end sweeps (`+SDX_SEED=<n>`, `tools/sdx/sweep.sh`). Seed 0 (the default) perturbs nothing: every run without the plusarg is exactly the
//! run of the unseeded tree. A non-zero seed varies what the specifications leave free, inside the specified ranges: the card's response delay (NCR 2 .. 64
//! edges), the gap before read data, the busy time of a write, the host's idle edges between commands (NCC >= 8) and before write data (NWR >= 2), and the
//! pacing of a driver program.

use crate::eng::{Dev, Reply, Rsp, WrAck};
use periph::Ps;

/// A xorshift64* generator.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03 | 1)
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// A value in `0 .. n` (`n` > 0).
    pub fn below(&mut self, n: u64) -> u64 {
        (self.next_u64() >> 11) % n.max(1)
    }

    /// A value in `lo ..= hi`.
    pub fn range(&mut self, lo: u64, hi: u64) -> u64 {
        lo + self.below(hi - lo + 1)
    }
}

/// A card model whose free timing (NCR, read gap, write busy) is drawn from the seed; seed 0 passes everything through.
pub struct SeedDev<D: Dev> {
    pub inner: D,
    rng: Option<Rng>,
}

impl<D: Dev> SeedDev<D> {
    pub fn new(inner: D, seed: u64) -> SeedDev<D> {
        SeedDev { inner, rng: (seed != 0).then(|| Rng::new(seed)) }
    }
}

impl<D: Dev> Dev for SeedDev<D> {
    fn command(&mut self, idx: u8, arg: u32, crc_ok: bool) -> Reply {
        let mut r = self.inner.command(idx, arg, crc_ok);
        if let Some(g) = self.rng.as_mut()
            && !matches!(r.rsp, Rsp::None)
        {
            // NCR: mostly short, sometimes anywhere in 2 ..= 64
            r.ncr = if g.below(8) == 0 { g.range(2, 64) as u32 } else { g.range(2, 12) as u32 };
            r.rd_gap = g.below(4) as u32;
        }
        r
    }
    fn read_block(&mut self) -> Option<Vec<u8>> {
        self.inner.read_block()
    }
    fn write_len(&self) -> usize {
        self.inner.write_len()
    }
    fn write_block(&mut self, data: &[u8], crc_ok: bool) -> WrAck {
        let a = self.inner.write_block(data, crc_ok);
        match (a, self.rng.as_mut()) {
            (WrAck::Accepted { busy }, Some(g)) => WrAck::Accepted { busy: busy + g.below(20) * 1_000_000 as Ps },
            (a, _) => a,
        }
    }
    fn busy_done(&mut self) {
        self.inner.busy_done();
    }
    fn write_active(&self) -> bool {
        self.inner.write_active()
    }
    fn wide(&self) -> bool {
        self.inner.wide()
    }
    fn dat1(&mut self, in_data: bool) -> Option<bool> {
        self.inner.dat1(in_data)
    }
    fn corrupt_read(&mut self) -> bool {
        self.inner.corrupt_read()
    }
    fn tick(&mut self, t: Ps) {
        self.inner.tick(t);
    }
}
