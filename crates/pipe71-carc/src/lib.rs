// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The PIPE 7.1 mode checker (`pipe71`, rules `P71-*`) as a Carcilator foreign module that only observes the PIPE pins.
//!
//! `Pipe71Mon` has one input per PIPE signal and lane (`<signal>_<lane>`, the names of `tools/pipe/gen_shell.py`); every port except `pclk` and `reset_n` is
//! optional and reads as its idle value when the shell does not connect it. It is evaluated at each rising `pclk` edge on the values the pins have at that edge (the
//! MAC's registered outputs and the PHY's registered outputs of the previous edge). At the end of the run it prints, per lane, `P71 RULES lane <l> [<rule ids>]`
//! (the run scripts compare that set exactly) and the first violations of the lane.
//!
//! Parameters: `Mode` (the `PHY mode[3:0]` code: 0 PCIe, 1 USB 3, 2 SATA, 3 DisplayPort, 7 USB4), `Arch` (0 original, 1 SerDes), `Lanes`, `MaxRate` (the highest
//! rate code of the PHY's own model: PCIe 0..4), `PclkInput`, `PhyWaitMax` (ps; 0 = the mode default), `PclkHz` (a fixed PCLK frequency in Hz for modes whose
//! `PCLK Rate` pin does not select it; 0 = decode `pclk_rate`).

use carcilator_rt::foreign::{Foreign, Init, Io};
use pipe71::checker::{Cfg, Checker};
use pipe71::pins::{Env, MacPins, PhyPins};
use pipe71::{Arch, Mode};

#[derive(Default, Clone)]
struct Lane {
    // MAC outputs (monitor inputs)
    phy_mode: Option<usize>,
    power_down: Option<usize>,
    rate: Option<usize>,
    width: Option<usize>,
    pclk_rate: Option<usize>,
    tx_elec_idle: Option<usize>,
    tx_detect_rx: Option<usize>,
    rx_standby: Option<usize>,
    rx_termination: Option<usize>,
    tx_data_valid: Option<usize>,
    tx_start_block: Option<usize>,
    pclk_change_ack: Option<usize>,
    async_power_change_ack: Option<usize>,
    m2p: Option<usize>,
    // PHY outputs (monitor inputs)
    phy_status: Option<usize>,
    rx_valid: Option<usize>,
    rx_elec_idle: Option<usize>,
    rx_status: Option<usize>,
    rx_standby_status: Option<usize>,
    rx_data_valid: Option<usize>,
    rx_start_block: Option<usize>,
    pclk_change_ok: Option<usize>,
    p2m: Option<usize>,
}

pub struct Pipe71Mon {
    chk: Vec<Checker>,
    lanes: Vec<Lane>,
    mode: Mode,
    arch: Arch,
    fixed_hz: u64,
    reset_n: usize,
    out_violations: usize,
    t: u64,
}

fn checker(mode: Mode, arch: Arch, max_rate: u8, pclk_input: bool, phy_wait_max: u64) -> Checker {
    let mut cfg = Cfg::new(mode, arch);
    cfg.pclk_input = pclk_input;
    if mode == Mode::Pcie {
        cfg.pcie_gen = max_rate + 1;
        cfg.deep_pm = false;
        // the PHY model's own completion bound (`PIPE-STA-03`: 1024 PCLK at 500 MHz = 2.048 us, rounded up; the specification leaves it to the datasheet)
        cfg.phy_wait_max = 4_000_000;
    }
    if phy_wait_max != 0 {
        cfg.phy_wait_max = phy_wait_max;
    }
    Checker::new(cfg)
}

impl Foreign for Pipe71Mon {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let p = |n: &str, d: i64| init.param_int(n).unwrap_or(d);
        let code = p("Mode", 0) as u8;
        let mode = Mode::from_code(code).unwrap_or_else(|| panic!("pipe71-carc: Mode {code} is a reserved PHY mode encoding"));
        let arch = if p("Arch", 0) != 0 { Arch::SerDes } else { Arch::Original };
        let n = p("Lanes", 1) as usize;
        let max_rate = p("MaxRate", 1) as u8;
        let pclk_input = p("PclkInput", 1) != 0;
        let wait = p("PhyWaitMax", 0) as u64;
        let lanes = (0..n)
            .map(|l| {
                let i = |name: &str| init.input_index(&format!("{name}_{l}"));
                Lane {
                    phy_mode: i("phy_mode"),
                    power_down: i("power_down"),
                    rate: i("rate"),
                    width: i("width"),
                    pclk_rate: i("pclk_rate"),
                    tx_elec_idle: i("tx_elec_idle"),
                    tx_detect_rx: i("tx_detect_rx"),
                    rx_standby: i("rx_standby"),
                    rx_termination: i("rx_termination"),
                    tx_data_valid: i("tx_data_valid"),
                    tx_start_block: i("tx_start_block"),
                    pclk_change_ack: i("pclk_change_ack"),
                    async_power_change_ack: i("async_power_change_ack"),
                    m2p: i("m2p_message_bus"),
                    phy_status: i("phy_status"),
                    rx_valid: i("rx_valid"),
                    rx_elec_idle: i("rx_elec_idle"),
                    rx_status: i("rx_status"),
                    rx_standby_status: i("rx_standby_status"),
                    rx_data_valid: i("rx_data_valid"),
                    rx_start_block: i("rx_start_block"),
                    pclk_change_ok: i("pclk_change_ok"),
                    p2m: i("p2m_message_bus"),
                }
            })
            .collect();
        Pipe71Mon {
            chk: (0..n).map(|_| checker(mode, arch, max_rate, pclk_input, wait)).collect(),
            lanes,
            mode,
            arch,
            fixed_hz: p("PclkHz", 0) as u64,
            reset_n: init.input_index("reset_n").expect("pipe71-carc: Pipe71Mon has no input `reset_n`"),
            out_violations: init.output_index("p71_violations").expect("pipe71-carc: Pipe71Mon has no output `p71_violations`"),
            t: 0,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.out_violations, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let reset_n = io.input_u64(self.reset_n) & 1 != 0;
        let mut hz = 0;
        for (l, p) in self.lanes.iter().enumerate() {
            let u = |i: Option<usize>, mask: u64, d: u64| i.map_or(d, |i| io.input_u64(i) & mask);
            let b = |i: Option<usize>, d: bool| i.map_or(d, |i| io.input_u64(i) & 1 != 0);
            let width = u(p.width, 7, 0) as u8;
            let pclk_rate = u(p.pclk_rate, 0x1f, 0) as u8;
            let mp = MacPins {
                reset_n,
                phy_mode: u(p.phy_mode, 0xf, u64::from(self.mode.code())) as u8,
                serdes_arch: self.arch == Arch::SerDes,
                power_down: u(p.power_down, 0xf, 0) as u8,
                rate: u(p.rate, 0xf, 0) as u8,
                width,
                rx_width: width,
                pclk_rate,
                tx_elec_idle: u(p.tx_elec_idle, 0xf, 0) as u8,
                tx_detect_rx: b(p.tx_detect_rx, false),
                rx_standby: b(p.rx_standby, false),
                rx_termination: b(p.rx_termination, false),
                tx_data_valid: b(p.tx_data_valid, true),
                tx_start_block: b(p.tx_start_block, false),
                pclk_change_ack: b(p.pclk_change_ack, false),
                async_power_change_ack: b(p.async_power_change_ack, false),
                deep_pm_req_n: true,
                m2p: u(p.m2p, 0xff, 0) as u8,
                ..MacPins::default()
            };
            let rx_elec_idle = b(p.rx_elec_idle, true);
            let pp = PhyPins {
                phy_status: b(p.phy_status, false),
                rx_valid: b(p.rx_valid, false),
                rx_elec_idle,
                rx_status: u(p.rx_status, 7, 0) as u8,
                rx_standby_status: b(p.rx_standby_status, true),
                rx_data_valid: b(p.rx_data_valid, true),
                rx_start_block: b(p.rx_start_block, false),
                pclk_change_ok: b(p.pclk_change_ok, false),
                p2m: u(p.p2m, 0xff, 0) as u8,
                power_present: true,
                ..PhyPins::default()
            };
            hz = if self.fixed_hz != 0 { self.fixed_hz } else { pipe71::tables::pclk_hz(self.mode, pclk_rate).unwrap_or(500_000_000) };
            let env = Env { pclk_hz: hz, far_end: true, line_rx_idle: rx_elec_idle, ..Env::default() };
            self.chk[l].cycle(self.t, &mp, &pp, &env);
        }
        self.t += 1_000_000_000_000 / hz.max(1);
        let n: u64 = self.chk.iter().map(|c| c.v.len() as u64).sum();
        io.set_output(self.out_violations, n);
    }
}

impl Drop for Pipe71Mon {
    fn drop(&mut self) {
        for (l, c) in self.chk.iter().enumerate() {
            eprintln!("P71 RULES lane {l} [{}]", c.rule_set().join(" "));
            for v in c.v.iter().take(5) {
                eprintln!("P71 VIOLATION lane {l} {} t={} ps: {}", v.rule.id(), v.t, v.msg);
            }
        }
    }
}
