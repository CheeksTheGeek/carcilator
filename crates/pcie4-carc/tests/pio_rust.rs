// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The core driven directly (no simulator) by a Rust model of the smoke test's SV PIO app (BAR0 RAM: CQ writes store, CQ
//! reads answer with one CplD), with `m_axis_cq_tready` jittered and a one-TLP CC queue so the handshakes are exercised,
//! running the `pio_smoke` host program at 64/128/256 bits.

use pcie4_axis::{AxiConfig, Interface, Beat, CcDesc, CcItem, CcPacker, CqUnpacker, Width};
use pcie4_carc::cfg::CoreCfg;
use pcie4_carc::core::{Core, Inputs, Path, StreamIn};
use std::collections::VecDeque;

struct PioApp {
    ram: Vec<u8>,
    rx: CqUnpacker,
    cc: CcPacker,
    tx: VecDeque<Beat>,
    rng: u64,
    _width: Width,
    /// Flip a bit of the 8th CplD (2 bytes at BAR0+0)'s payload (negative control).
    corrupt: bool,
    reads: u32,
}

impl PioApp {
    fn new(width: Width, cq: AxiConfig, cc: AxiConfig) -> Self {
        PioApp { ram: vec![0; 4096], rx: CqUnpacker::new(cq).unwrap(), cc: CcPacker::new(cc).unwrap(), tx: VecDeque::new(), rng: 0x1234_5678, _width: width, corrupt: false, reads: 0 }
    }

    fn rand(&mut self) -> u64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        self.rng
    }

    fn handle(&mut self, it: pcie4_axis::CqItem) {
        let d = it.desc;
        let addr = (u64::from(d[1]) << 32 | u64::from(d[0] & !3)) & 0xfff;
        let dc = (d[2] & 0x7ff) as usize;
        let rt = (d[2] >> 11) & 0xf;
        match rt {
            1 => {
                for k in 0..dc {
                    let be = if k == 0 { it.first_be } else if k + 1 == dc { it.last_be } else { 0xf };
                    let w = it.payload[k];
                    for b in 0..4 {
                        if be >> b & 1 != 0 {
                            self.ram[((addr as usize) + 4 * k + b) & 0xfff] = (w >> (8 * b)) as u8;
                        }
                    }
                }
            }
            0 => {
                let (fbe, lbe) = (it.first_be, it.last_be);
                let bc = if dc == 1 {
                    if fbe == 0 { 1 } else { 8 - fbe.leading_zeros() - fbe.trailing_zeros() }
                } else {
                    4 * dc as u32 - if fbe == 0 { 0 } else { fbe.trailing_zeros() } - if lbe == 0 { 0 } else { lbe.leading_zeros() - 4 }
                };
                let la = (addr as u8 & 0x7c) | if fbe == 0 { 0 } else { fbe.trailing_zeros() as u8 };
                let desc = CcDesc {
                    lower_addr: la,
                    byte_count: bc as u16,
                    dword_count: dc as u16,
                    requester_id: (d[2] >> 16) as u16,
                    tag: d[3] as u8,
                    tc: ((d[3] >> 25) & 7) as u8,
                    attr: ((d[3] >> 28) & 7) as u8,
                    ..Default::default()
                };
                let payload = (0..dc)
                    .map(|k| {
                        let a = (addr as usize + 4 * k) & 0xfff;
                        u32::from_le_bytes([self.ram[a], self.ram[a + 1], self.ram[a + 2], self.ram[a + 3]])
                    })
                    .collect::<Vec<u32>>();
                let mut payload = payload;
                self.reads += 1;
                if self.corrupt && self.reads == 8 {
                    payload[0] ^= 1 << 9;
                }
                let beats = self.cc.pack(&CcItem { desc: desc.pack(), payload, discontinue: false }).unwrap();
                self.tx.extend(beats);
            }
            _ => panic!("PIO app: unexpected request type {rt}"),
        }
    }
}

/// The transport under test: composed by default, the fast path with `PCIE4_TEST_PATH=fast` (tools/pcie4/test.sh runs both).
fn path_under_test() -> Path {
    match std::env::var("PCIE4_TEST_PATH").as_deref() {
        Ok("fast") => Path::Fast(pcie4_carc::fast::FastCfg::default()),
        _ => Path::Composed,
    }
}

fn run(width: Width, link_width: u32, jitter: bool) {
    run_ex(width, link_width, jitter, false, 0);
}

fn run_ex(width: Width, link_width: u32, jitter: bool, corrupt: bool, straddle: u8) -> bool {
    run_np(width, link_width, jitter, corrupt, straddle, 0)
}

/// `np_pulse` 0: `pcie_cq_np_req` tied 11. Otherwise it is 00 except a one-cycle 01 every `np_pulse` cycles: one NP credit
/// each, so every read waits for a pulse while writes keep flowing.
fn run_np(width: Width, link_width: u32, jitter: bool, corrupt: bool, straddle: u8, np_pulse: u64) -> bool {
    run_gen(width, link_width, jitter, corrupt, straddle, np_pulse, CoreCfg::default().link_gen)
}

/// [`run_np`] at link speed generation `gen` (1..=8).
fn run_gen(width: Width, link_width: u32, jitter: bool, corrupt: bool, straddle: u8, np_pulse: u64, link_gen: u32) -> bool {
    let cfg = CoreCfg { width, link_width, straddle, link_gen, ..Default::default() };
    let (cqa, cca) = (cfg.axi(Interface::Cq), cfg.axi(Interface::Cc));
    let mut core = Core::new_path(cfg, "pio_smoke", path_under_test()).unwrap();
    core.tx_depth = 1;
    core.enable_check().unwrap();
    let mut app = PioApp::new(width, cqa, cca);
    app.corrupt = corrupt;
    let words = width.bits() / 64;
    let mut out = core.tick(&Inputs::default());
    let (mut pulses, mut np_seen) = (0u64, 0u64);
    let mut lines = Vec::new();
    for cyc in 0..20_000_000u64 {
        // the app's outputs for this cycle
        let cq_tready = app.tx.is_empty() && (!jitter || app.rand() % 3 != 0);
        let cc = match app.tx.front() {
            Some(b) => StreamIn { tvalid: true, tdata: b.tdata.clone(), tkeep: b.tkeep, tlast: b.tlast, tuser: b.tuser.clone() },
            None => StreamIn { tvalid: false, tdata: vec![0; words], tkeep: 0, tlast: false, tuser: vec![0; 1] },
        };
        let np_req = if np_pulse == 0 { 3 } else { u8::from(cyc % np_pulse == 0) };
        if np_pulse != 0 && np_req == 1 {
            pulses += 1;
        }
        // (128/256 bits: the first beat (tuser sop, bit 40) of a CQ TLP carries DW2: a read when its request type is 0)
        if np_pulse != 0 && out.cq.as_ref().is_some_and(|b| b.tuser[0] >> 40 & 1 != 0) && cq_tready {
            let rt = (out.cq.as_ref().unwrap().tdata[1] >> 11) & 0xf;
            if rt == 0 {
                np_seen += 1;
                assert!(np_pulse == 0 || np_seen <= pulses, "an NP request was delivered without a credit");
            }
        }
        let inp = Inputs { sys_reset_n: cyc > 2, cq_tready, rc_tready: true, cc, cq_np_req: np_req, rq: StreamIn { tdata: vec![0; words], tuser: vec![0; 1], ..Default::default() }, ..Default::default() };
        // the edge: both sides see the same values
        if inp.cc.tvalid && out.cc_tready {
            app.tx.pop_front();
        }
        if let Some(b) = out.cq.clone() {
            if cq_tready {
                for it in app.rx.push_all(&b).unwrap() {
                    app.handle(it);
                }
            }
        }
        out = core.tick(&inp);
        for l in &out.log {
            println!("{l}");
            lines.push(l.clone());
        }
        assert!(out.fatal.is_none(), "fatal: {:?}", out.fatal);
        if let Some(p) = out.done {
            println!("{width:?} x{link_width}: {} user_clk cycles, {} symbol clocks, multi-TLP-end beats CQ/RC {:?}", core.cycle(), core.symbol_clocks(), core.multi_end_beats);
            if np_pulse != 0 {
                println!("NP gating: {np_seen} reads delivered on {pulses} credit pulses");
                assert!(np_seen > 20, "the NP gating test saw only {np_seen} reads");
            }
            if straddle != 0 {
                assert!(core.multi_end_beats[0] > 0, "CQ straddle never put two TLP ends in a beat");
            }
            if corrupt {
                assert!(!p && lines.iter().any(|l| l.starts_with("PCIE4: FAIL (pio_smoke:")));
                return p;
            }
            assert!(p, "host program failed");
            assert!(lines.iter().any(|l| l.starts_with("PCIE4: PASS (pio_smoke:")));
            return p;
        }
    }
    panic!("no result");
}

#[test]
fn pio_64_x1() {
    run(Width::W64, 1, true);
}

#[test]
fn pio_128_x4() {
    run(Width::W128, 4, true);
}

#[test]
fn pio_256_x8() {
    run(Width::W256, 8, false);
}

#[test]
fn pio_detects_a_corrupted_byte() {
    assert!(!run_ex(Width::W64, 1, false, true, 0));
}

/// Gen8 (256 GT/s, flit mode PAM4 as modelled in docs/design/pcie-gen8.md) at the narrowest and the widest link.
#[test]
fn pio_gen8_x1_and_x16() {
    assert!(run_gen(Width::W64, 1, true, false, 0, 0, 8));
    assert!(run_gen(Width::W512, 16, true, false, 0, 0, 8));
}

#[test]
fn pio_512_x16() {
    run(Width::W512, 16, true);
}

/// CQ and CC straddled at 512 bits (the app answers through the straddle CC packer).
#[test]
fn pio_512_straddle_cq_cc() {
    use pcie4_carc::cfg::{STRADDLE_CC, STRADDLE_CQ};
    assert!(run_ex(Width::W512, 16, true, false, STRADDLE_CQ | STRADDLE_CC));
}

#[test]
fn pio_np_req_gating() {
    assert!(run_np(Width::W128, 4, false, false, 0, 300));
}
