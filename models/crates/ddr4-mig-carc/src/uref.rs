// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Versal NoC DDRMC user refresh port (PG313 Table 14) as a Carcilator foreign module (`rtl/versal_uref/uref_core.sv`): the DDRMC model, the PS register
//! script (`versal_uref::bench::Ps`) and the port monitor (`versal_uref::chk::Monitor`, rules UR-1..13) around the shell's pins.
//! Parameters: `MC_CLK_PS`, `TREFI_PS`, `CAL_CYCLES`. Plusarg `+UR_FAULT=<n>` (1-based `versal_uref::Fault::ALL`): PS and DDRMC faults are applied here; the PL
//! faults (1-4) are applied by the SV master (`+UR_FAULT` is read there too). Prints `UR: VIOLATION UR-n ...` per violation and `UR: PASS` / `UR: FAIL`.

use super::*;
use versal_uref::bench::Ps;
use versal_uref::chk::{Ev, Monitor, Pins};
use versal_uref::fault::Fault as UFault;
use versal_uref::rules::Owner;
use versal_uref::{Cfg, In, Model, Reg1};

static UR_VIOL: AtomicU64 = AtomicU64::new(0);
static UR_ACKS: AtomicU64 = AtomicU64::new(0);
static UR_REFS: AtomicU64 = AtomicU64::new(0);
static UR_LIVE: AtomicU64 = AtomicU64::new(0);

pub struct UrefMc {
    model: Model,
    mon: Monitor,
    ps: Ps,
    en: [usize; 2],
    req: [usize; 2],
    ack: [usize; 2],
    avail: usize,
    cal: usize,
    seen_ack: bool,
    name: String,
    reported: usize,
    printed: u64,
    quiet: bool,
    mc_clk_ps: u64,
    cycles: u64,
    reg_writes: u64,
}

impl Foreign for UrefMc {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let n = init.plusarg("UR_FAULT=").and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
        let f = UFault::from_index(n);
        // PL faults live in the SV master; the model and the script get only their own
        let own = match f.rule().map(|r| r.info().owner) {
            Some(Owner::Ps) | Some(Owner::Ddrmc) => f,
            _ => UFault::None,
        };
        let mut cfg = Cfg::new(own);
        cfg.mc_clk_ps = init.param_int("MC_CLK_PS").unwrap_or(3000) as u64;
        cfg.trefi_ps = init.param_int("TREFI_PS").unwrap_or(7_800_000) as u64;
        cfg.cal_cycles = init.param_int("CAL_CYCLES").unwrap_or(200) as u64;
        UR_LIVE.fetch_add(1, Ordering::SeqCst);
        let mut mon_cfg = cfg;
        mon_cfg.fault = UFault::None;
        UrefMc {
            model: Model::new(cfg),
            mon: Monitor::new(mon_cfg),
            ps: Ps::new(cfg),
            en: [pin(init, "ref_rank_en_0_0"), pin(init, "ref_rank_en_1_0")],
            req: [pin(init, "ref_req_0_0"), pin(init, "ref_req_1_0")],
            ack: [pout(init, "ref_ack_0_0"), pout(init, "ref_ack_1_0")],
            avail: pout(init, "ref_usr_port_available"),
            cal: pout(init, "ref_usr_port_cal_done"),
            seen_ack: false,
            name: init.instance.to_string(),
            reported: 0,
            printed: 0,
            quiet: init.test_plusarg("UR_QUIET"),
            mc_clk_ps: cfg.mc_clk_ps,
            cycles: 0,
            reg_writes: 0,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        for p in self.ack {
            io.set_output(p, 0);
        }
        io.set_output(self.avail, 0);
        io.set_output(self.cal, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        // an unknown bit is an idle request (never read as 0 with a value)
        let rd = |io: &Io<'_>, p: usize, n: usize| if has_x(io, p) { 0 } else { word(io, p, n) };
        let en = [rd(io, self.en[0], 4) as u8, rd(io, self.en[1], 4) as u8];
        let rq = [rd(io, self.req[0], 1) == 1, rd(io, self.req[1], 1) == 1];
        let c = self.model.cycle() + 1;
        let w = self.ps.step(c, self.seen_ack);
        if w.is_some() {
            self.reg_writes += 1;
        }
        let reg: Reg1 = self.ps.reg();
        let o = self.model.step(&In { rank_en: en, ref_req: rq, reg });
        self.mon.step(c * self.mc_clk_ps, &Pins { en, ack: o.ack, available: o.available, cal_done: o.cal_done }, &Ev { reg: w, refs: o.refs });
        self.seen_ack |= o.ack.iter().any(|&a| a != 0);
        self.cycles = c;
        while self.reported < self.mon.viol.len() {
            let v = self.mon.viol[self.reported];
            self.reported += 1;
            UR_VIOL.fetch_add(1, Ordering::SeqCst);
            if !self.quiet && self.printed < PRINT_LIMIT {
                self.printed += 1;
                io.print(&format!("UR: VIOLATION {} [{}] t={} ps channel {} rank {}\n", v.rule.info().id, self.name, v.t, v.ch, v.rank));
            }
        }
        io.set_output(self.ack[0], o.ack[0] as u64);
        io.set_output(self.ack[1], o.ack[1] as u64);
        io.set_output(self.avail, o.available as u64);
        io.set_output(self.cal, o.cal_done as u64);
    }
}

impl Drop for UrefMc {
    fn drop(&mut self) {
        UR_ACKS.fetch_add(self.mon.acks.iter().flatten().sum::<u64>(), Ordering::SeqCst);
        UR_REFS.fetch_add(self.mon.refs.iter().flatten().sum::<u64>(), Ordering::SeqCst);
        if UR_LIVE.fetch_sub(1, Ordering::SeqCst) == 1 {
            let n = UR_VIOL.load(Ordering::SeqCst);
            println!("UR STATS [{}]: handshakes {} refreshes {} register writes {} cycles {}", self.name, UR_ACKS.load(Ordering::SeqCst), UR_REFS.load(Ordering::SeqCst), self.reg_writes, self.cycles);
            println!("UR: {} ({n} violations)", if n == 0 { "PASS" } else { "FAIL" });
        }
    }
}
