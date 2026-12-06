// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The pin side of the transaction-level CHI system (`chi_sys.rs`, `ChiSysCfg::ext_rni`): the RN-I is not modelled, its link is brought out to the
//! `ext_*` functions (flits in and out, L-credit pulses, link bring-up and shutdown). A scripted RN-I written here plays ReadOnce against the Home while the
//! RN-Fs run their random traffic: the credits it receives and gives, the flits it gets (CompData of two 32-byte beats) and the data check against the
//! golden snapshot of the Home must all work, and the whole link must shut down with every credit returned.

use amba::chi::{Ch, Flit};
use amba::chi_link::CAP;
use amba::chi_sys::*;

struct Rni {
    /// L-credits the Home gave this RN-I's transmitter, per channel
    credits: [u32; 4],
    beats: u8,
    data: [u64; 8],
    pending: Option<(u16, usize)>,
    next_txn: u16,
    done: u32,
    flits_in: u32,
    credit_pulses: [u32; 4],
}

impl Rni {
    fn new() -> Rni {
        Rni { credits: [0; 4], beats: 0, data: [0; 8], pending: None, next_txn: 0x21, done: 0, flits_in: 0, credit_pulses: [0; 4] }
    }

    /// One cycle of the RN-I around one `step` of the system.
    fn cycle(&mut self, s: &mut ChiSystem, issue: bool, n_lines: usize, cyc: u64) {
        s.step();
        for (c, f) in s.ext_flit_out().into_iter().enumerate() {
            if let Some(f) = f {
                self.flits_in += 1;
                if f.opcode != 0 && f.ch == Ch::Dat && f.opcode == 4 {
                    let h = usize::from(f.data_id >> 1) * 4;
                    self.data[h..h + 4].copy_from_slice(&f.data);
                    self.beats |= 1 << (f.data_id >> 1);
                    if self.beats == 0b11 {
                        let (txn, _) = self.pending.take().expect("a read in flight");
                        s.ext_check_read(txn, &self.data);
                        self.done += 1;
                        self.beats = 0;
                    }
                }
                // a consumed protocol flit gives its credit back to the Home (a link flit of the shutdown consumes nothing)
                if f.opcode != 0 {
                    s.ext_credit(Ch::ALL[c]);
                }
            }
        }
        for (c, p) in s.ext_lcrd().into_iter().enumerate() {
            if p {
                self.credits[c] += 1;
                self.credit_pulses[c] += 1;
            }
        }
        if issue && self.pending.is_none() && self.credits[Ch::Req as usize] > 0 && cyc.is_multiple_of(3) {
            let txn = self.next_txn;
            self.next_txn = self.next_txn % 0x3f + 0x21;
            let line = (txn as usize) % n_lines;
            self.credits[Ch::Req as usize] -= 1;
            s.ext_flit_in(Flit { ch: Ch::Req, src: 4, tgt: HN, txn, opcode: 3, addr: BASE + (line * 64) as u64, size: 6, allow_retry: true, mem_attr: 0b0101, snp_attr: true, ..Default::default() });
            self.pending = Some((txn, line));
        }
    }
}

#[test]
fn a_scripted_rn_i_reads_through_the_pins_and_the_link_shuts_down_with_every_credit_returned() {
    for seed in [1u64, 2, 3] {
        let mut cfg = ChiSysCfg::new(2, true, 3, 400 + seed);
        cfg.ext_rni = true;
        cfg.retry_pct = 0;
        cfg.issue_pct = 25;
        let mut s = ChiSystem::new(cfg);
        s.activate_internal();
        s.ext_run();
        let mut r = Rni::new();
        // the RN-I's receive credits: CAP per channel it receives
        for ch in [Ch::Rsp, Ch::Dat, Ch::Snp] {
            for _ in 0..CAP {
                s.ext_credit(ch);
            }
        }
        for cyc in 0..30_000u64 {
            r.cycle(&mut s, r.done < 60, 3, cyc);
            if r.done >= 60 {
                break;
            }
        }
        assert_eq!(r.done, 60, "seed {seed}: the RN-I completed its reads");
        assert!(s.errors.is_empty(), "seed {seed}: {:?}", s.errors);
        // the Home gave the RN-I's transmitter CAP credits on REQ / RSP / DAT at bring-up (one pulse per channel per cycle) and returned one per consumed flit
        assert!(r.credit_pulses[Ch::Req as usize] >= CAP + 60, "{:?}", r.credit_pulses);
        assert_eq!(r.credit_pulses[Ch::Snp as usize], 0, "the RN-I transmits no SNP");
        assert!(r.flits_in >= 120, "two CompData beats per read: {}", r.flits_in);
        // quiesce and drain
        s.set_quiesce(true);
        let mut cyc = 40_000;
        while !s.quiet() && cyc < 60_000 {
            r.cycle(&mut s, false, 3, cyc);
            cyc += 1;
        }
        assert!(s.quiet(), "seed {seed}: drained");
        // the pin link shuts down: the Home returns every credit it holds with link flits, one per channel and cycle
        let mut n = 0;
        while !s.ext_return_credits() && n < 100 {
            r.cycle(&mut s, false, 3, cyc);
            cyc += 1;
            n += 1;
        }
        assert!(n < 100, "the credits came back");
        assert!(n > 0, "returning the credits takes at least a cycle");
        s.ext_stop();
        s.deactivate_internal();
        s.ck.finish();
        assert!(s.errors.is_empty(), "seed {seed}: {:?}", s.errors);
        assert!(s.ck.violations.is_empty(), "seed {seed}: {:?}", s.ck.violations.iter().take(3).map(|v| v.to_string()).collect::<Vec<_>>());
    }
}

/// A read whose data differs from the Home's snapshot is reported; data for a transaction the Home never snapshotted is reported too.
#[test]
fn ext_check_read_compares_with_the_snapshot_of_the_homes_transaction() {
    let mut cfg = ChiSysCfg::new(1, true, 2, 9);
    cfg.ext_rni = true;
    cfg.retry_pct = 0;
    cfg.issue_pct = 0;
    let mut s = ChiSystem::new(cfg);
    s.activate_internal();
    s.ext_run();
    let mut r = Rni::new();
    for ch in [Ch::Rsp, Ch::Dat, Ch::Snp] {
        for _ in 0..CAP {
            s.ext_credit(ch);
        }
    }
    // a transaction nobody asked for
    s.ext_check_read(0x33, &[0; 8]);
    assert_eq!(s.errors.len(), 1);
    assert!(s.errors[0].contains("rn-i (pins) data for txn 51 without a Home snapshot"), "{:?}", s.errors);
    // a real read, checked with the data it returned, then with a corrupted copy of it
    let mut cyc = 0;
    while r.pending.is_none() && cyc < 200 {
        r.cycle(&mut s, true, 2, cyc);
        cyc += 1;
    }
    let (txn, _) = r.pending.expect("a read in flight");
    while r.pending.is_some() && cyc < 2000 {
        // intercept: collect the data without checking it, to check it here
        s.step();
        for (c, f) in s.ext_flit_out().into_iter().enumerate() {
            if let Some(f) = f {
                if f.opcode == 4 && f.ch == Ch::Dat {
                    let h = usize::from(f.data_id >> 1) * 4;
                    r.data[h..h + 4].copy_from_slice(&f.data);
                    r.beats |= 1 << (f.data_id >> 1);
                }
                if f.opcode != 0 {
                    s.ext_credit(Ch::ALL[c]);
                }
            }
        }
        for (c, p) in s.ext_lcrd().into_iter().enumerate() {
            r.credits[c] += u32::from(p);
        }
        if r.beats == 0b11 {
            break;
        }
        cyc += 1;
    }
    assert_eq!(r.beats, 0b11);
    let mut bad = r.data;
    bad[5] ^= 1;
    let before = s.errors.len();
    s.ext_check_read(txn, &bad);
    assert_eq!(s.errors.len(), before + 1);
    assert!(s.errors[before].contains(&format!("rn-i (pins) read txn {txn} received stale data")), "{}", s.errors[before]);
    // the snapshot is consumed by the first check
    let before = s.errors.len();
    s.ext_check_read(txn, &r.data);
    assert_eq!(s.errors.len(), before + 1);
    assert!(s.errors[before].contains("without a Home snapshot"));
}
