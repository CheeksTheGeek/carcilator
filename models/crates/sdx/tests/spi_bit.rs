// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! SDIO in SPI mode at bit level: the host program's bytes are clocked out of SCLK / MOSI / CS by `SpiHostEng`, the card answers on MISO behind `SpiCardEng`,
//! `SpiMonEng` decodes the bus for the byte level rule checker. The verdicts must be those of the byte level bench for every fault and every NCR, the pin
//! timing is checked to the picosecond (edge times, output delays), and the limit of SDX-I3 (NCR of 8 bytes) is checked on the bits.

use sdx::fault::IFault;
use sdx::sdio_spi::{BYTE_PS, NCR_MAX, SpiSdioCard, bench};
use sdx::spi_bit::*;

#[test]
fn byte_time_is_eight_bit_times() {
    assert_eq!(BIT_PS * 8, BYTE_PS);
    assert_eq!(BIT_PS, 40_000);
}

#[test]
fn clean_scenario_matches_the_byte_level_bench_for_every_ncr() {
    for ncr in 0..=NCR_MAX {
        let (be, bck) = bench(IFault::None, ncr);
        let (errs, ck, slots) = bit_bench(IFault::None, ncr, 0);
        assert!(errs.is_empty(), "ncr {ncr}: scoreboard {errs:?}");
        assert!(ck.ids().is_empty(), "ncr {ncr}: rules {:?}", ck.ids());
        assert_eq!(errs, be);
        assert_eq!(ck.ids(), bck.ids());
        assert!(slots > 1000, "the monitor decoded {slots} slots");
    }
}

#[test]
fn every_fault_is_caught_by_exactly_its_rule_at_bit_level() {
    let mut bad = Vec::new();
    for &f in IFault::ALL {
        let (_, ck, _) = bit_bench(f, 1, 0);
        let want = vec![f.rule().unwrap().id()];
        if ck.ids() != want {
            bad.push(format!("{}: want {want:?}, got {:?}", f.name(), ck.ids()));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn every_fault_has_the_same_violations_as_the_byte_bench() {
    for &f in IFault::ALL {
        let (_, bck) = bench(f, 1);
        let (_, ck, _) = bit_bench(f, 1, 0);
        let a: Vec<_> = bck.v.iter().map(|v| v.rule.id()).collect();
        let b: Vec<_> = ck.v.iter().map(|v| v.rule.id()).collect();
        assert_eq!(a, b, "{}", f.name());
    }
}

#[test]
fn ncr_limit_on_the_bits() {
    // NCR_MAX bytes is clean, NCR_MAX + 1 bytes is SDX-I3 (and only that)
    let (_, ck, _) = bit_bench(IFault::None, NCR_MAX, 0);
    assert!(!ck.ids().contains(&"SDX-I3"));
    let (_, ck, _) = bit_bench(IFault::NcrLong, 1, 0);
    assert_eq!(ck.ids(), vec!["SDX-I3"]);
}

#[test]
fn seeds_change_the_timing_not_the_verdict() {
    let mut ends = std::collections::BTreeSet::new();
    for seed in 1..=6u64 {
        let mut b = BitBench::new(SpiSdioCard::new(IFault::None, 2), seed);
        let errs = sdx::sdio_spi::SpiProg::new(&mut b).run();
        assert!(errs.is_empty(), "seed {seed}: {errs:?}");
        for _ in 0..40 {
            b.step();
        }
        assert!(b.mon.ck.ids().is_empty(), "seed {seed}: {:?}", b.mon.ck.ids());
        ends.insert(b.t);
    }
    assert!(ends.len() >= 4, "seeds gave {} distinct end times", ends.len());
}

#[test]
fn host_pin_timing_is_exact_to_the_picosecond() {
    // one byte, CS low, 0xA5: events relative to the slot start S: CS and bit 7 at S + 3 ns, rising edges at S + k * 40 ns + 20 ns, falling edges at S + (k + 1) * 40 ns,
    // MOSI changes 3 ns after a falling edge
    let mut h = SpiHostEng::new(0);
    h.submit(true, 0xa5);
    let s: u64 = 1_000_000;
    let mut log: Vec<(u64, bool, bool, bool)> = Vec::new();
    let mut last = h.pins;
    let mut t = s;
    while h.done.is_empty() && t < s + 400_000 {
        let p = h.eval(t, true, true);
        if p != last {
            log.push((t - s, p.sclk, p.mosi, p.cs_n));
            last = p;
        }
        t += 1_000;
    }
    // the first event: CS low and bit 7 (1) at 3 ns
    assert_eq!(log[0], (3_000, false, true, false));
    let mut rises = Vec::new();
    let mut falls = Vec::new();
    for w in log.windows(2) {
        if w[1].1 && !w[0].1 {
            rises.push(w[1].0);
        }
        if !w[1].1 && w[0].1 {
            falls.push(w[1].0);
        }
    }
    assert_eq!(rises, (0..8).map(|k| k * 40_000 + 20_000).collect::<Vec<u64>>());
    assert_eq!(falls, (1..=8).map(|k| k * 40_000).collect::<Vec<u64>>());
    // MOSI value at each rising edge: 1010 0101
    let mut bits = Vec::new();
    for &r in &rises {
        let e = log.iter().rev().find(|e| e.0 <= r).unwrap();
        bits.push(u8::from(e.2));
    }
    assert_eq!(bits, vec![1, 0, 1, 0, 0, 1, 0, 1]);
    // MOSI changes exactly 3 ns after a falling edge
    for k in 1..8u64 {
        let want = k * 40_000 + 3_000;
        let prev_bit = bits[k as usize - 1];
        let this_bit = bits[k as usize];
        if prev_bit != this_bit {
            assert!(log.iter().any(|e| e.0 == want && e.2 == (this_bit == 1)), "no MOSI change at {want}");
        }
    }
}

#[test]
fn card_output_delay_is_six_nanoseconds_after_the_falling_edge() {
    // select the card and clock the idle bytes: MISO is 1; after CMD0 the first answer byte appears on MISO
    let mut c = SpiCardEng::new(SpiSdioCard::new(IFault::None, 0));
    let (mut sclk, mut t) = (false, 1_000_000u64);
    // CS low at t
    let (mut miso, _) = c.eval(t, sclk, true, false);
    assert!(miso);
    // send CMD0 (40 00 00 00 00 95) then read 0xff bytes until the R1 arrives; record when MISO first drops to 0 (bit 7 of 0x01 is 0, bit 0 is 1)
    let cmd = sdx::sdio_spi::cmd_bytes(0, 0, false);
    let mut bytes: Vec<u8> = cmd.to_vec();
    bytes.extend([0xff, 0xff]);
    let mut falls = Vec::new();
    let mut changes: Vec<(u64, bool)> = Vec::new();
    for b in bytes {
        for i in 0..8 {
            let bit = b >> (7 - i) & 1 != 0;
            // the host sets MOSI 3 ns after the falling edge; SCLK rises 20 ns into the bit, falls 40 ns in
            for ns in 0..40u64 {
                let tt = t + ns * 1_000;
                let s = (20..40).contains(&ns);
                let (m, _) = c.eval(tt, s, bit, false);
                if s != sclk && !s {
                    falls.push(tt);
                }
                sclk = s;
                if m != miso {
                    changes.push((tt, m));
                    miso = m;
                }
            }
            t += 40_000;
        }
    }
    // every change of MISO happens exactly 6 ns after a falling edge (CARD_DLY)
    assert!(!changes.is_empty());
    for (tt, _) in &changes {
        assert!(falls.iter().any(|f| *f + CARD_DLY == *tt), "MISO changed at {tt}, not 6 ns after a falling edge");
    }
}

#[test]
fn host_delays_are_exact_to_one_picosecond() {
    // slot starting at s: CS and bit 7 at s + 3000 (not at s + 2999), the rising edge at s + 20000, the falling edge at s + 40000, the next MOSI bit 3000 later
    let s = 5_000_000u64;
    let mut h = SpiHostEng::new(0);
    h.submit(true, 0x80);
    assert!(h.eval(s, true, true).cs_n);
    assert!(h.eval(s + 2_999, true, true).cs_n);
    let p = h.eval(s + 3_000, true, true);
    assert!(!p.cs_n && p.mosi && !p.sclk);
    assert!(!h.eval(s + 19_999, true, true).sclk);
    assert!(h.eval(s + 20_000, true, true).sclk);
    assert!(h.eval(s + 39_999, true, true).sclk);
    assert!(!h.eval(s + 40_000, true, true).sclk);
    assert!(h.eval(s + 42_999, true, true).mosi);
    assert!(!h.eval(s + 43_000, true, true).mosi);
}

#[test]
fn card_delay_is_exact_to_one_picosecond() {
    // the card sends 0x01 in the slot after CMD0: bit 7 is 0 and the bit before it (the 0xff filler) is 1, so MISO falls 6000 ps after the falling edge that
    // starts that bit and not 1 ps earlier
    let mut c = SpiCardEng::new(SpiSdioCard::new(IFault::None, 0));
    let mut t = 1_000_000u64;
    c.eval(t, false, true, false);
    let mut stream: Vec<u8> = sdx::sdio_spi::cmd_bytes(0, 0, false).to_vec();
    stream.extend([0xff; 3]);
    let mut miso_changes: Vec<(u64, bool)> = Vec::new();
    let mut last = true;
    let mut fall = 0u64;
    for b in stream {
        for i in 0..8 {
            let bit = b >> (7 - i) & 1 != 0;
            // offsets within the 40 ns bit time: the falling edge is at 0 (SCLK low), the rising edge at 20000
            for off in [0u64, 5_999, 6_000, 19_999, 20_000, 39_999] {
                let sclk = (20_000..40_000).contains(&off);
                let (m, _) = c.eval(t + off, sclk, bit, false);
                if off == 0 {
                    fall = t;
                }
                if m != last {
                    miso_changes.push((t + off - fall, m));
                    last = m;
                }
            }
            t += 40_000;
        }
    }
    assert!(!miso_changes.is_empty());
    assert!(miso_changes.iter().all(|c| c.0 == CARD_DLY), "MISO changed at offsets {miso_changes:?} after the falling edge, not exactly {CARD_DLY} ps");
}
