// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! SD-PM Figure 4-17 (Timing of Multiple Block Read Command): after the end bit of a data block the card leaves NAC cycles before the start bit of the next block (the
//! figure draws `E P * * * * * * P S` between the blocks). The card model counted its NAC gap while the previous block was still being sent, so the gap had run out at the
//! end bit and the next block started in the very next clock; the OpenCores WISHBONE SD controller (mczerski/SD-card-controller, docs/ref/oss-sdc.md) then lost the first
//! nibble of every block after the first.
use periph::sd::host::{Host, HostCfg};
use periph::sd::scripts::{Chain, InitScript, Opts, RwScript};
use periph::sd::{Card, CardCfg, CardTiming, Checker, CheckerCfg, Core, Rig};

#[test]
fn consecutive_blocks_of_a_multiple_block_read_are_separated_by_nac_cycles() {
    let cfg = CardCfg::sdsc();
    let opts = Opts { bus4: true, ..Opts::default() };
    let init = InitScript::new(opts.clone());
    let mut learned = InitScript::new(opts);
    learned.rca = cfg.rca_first;
    learned.cid = cfg.cid.encode();
    learned.high_capacity = cfg.high_capacity;
    let rw = RwScript::new(&learned, 100, cfg.v2);
    let v2 = cfg.v2;
    let timing = CardTiming::default();
    let nac = u64::from(timing.nac);
    let mut r = Rig::new(Host::new(HostCfg::default(), Box::new(Chain::new(Box::new(init), Box::new(rw)))), Card::new(Core::new(cfg), timing), Checker::new(CheckerCfg { v2, ..CheckerCfg::default() }));
    r.dat_trace = Some(Vec::new());
    assert!(r.run_to_end(4_000_000_000_000));
    // 4-bit blocks: a start bit (0), 1024 data nibbles, 16 CRC nibbles, an end bit (f): the start bits of two consecutive blocks are 1042 + gap clocks apart.
    let tr = r.dat_trace.take().unwrap();
    let starts: Vec<usize> = (1..tr.len()).filter(|&k| tr[k] == 0 && tr[k - 1] == 0xf).collect();
    let dist = |d: u64| starts.iter().any(|&a| starts.binary_search(&(a + d as usize)).is_ok());
    assert!(dist(1042 + nac), "no two block start bits are 1042 + NAC ({nac}) clocks apart: consecutive blocks are not separated by NAC cycles");
    assert!(!dist(1042), "two block start bits are 1042 clocks apart: a block starts in the clock after the end bit of the previous one (no NAC gap)");
}
