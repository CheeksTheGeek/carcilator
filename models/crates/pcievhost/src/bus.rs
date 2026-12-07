// SPDX-License-Identifier: GPL-3.0-or-later
//! The register file of the `PcieVhost` Verilog wrapper, owned by the model.
//!
//! In C the model reaches the simulator through VProc: `VWrite`/`VRead` put an address on the wrapper's register bus and the
//! wrapper's `always @(Update)` block (`verilog/pcieVHost/pcieVHost.v`) answers. Here the same block is Rust: the SystemVerilog
//! shell hands the raw pins in once per clock (`clk_main` posedge) and takes the raw pins out. Every behaviour of the wrapper is
//! kept: the lane inversion and reversal on both sides, electrical idle forcing the output to idle, the reset and clock-count
//! registers, the Gen2 clock select, stop/finish/fatal.
//!
//! Timing contract (measured on the oracle, `PLAN.md` 4.2): a lane exchange at posedge T reads the partner's output of posedge
//! T-1 (the testbench samples each node's `LinkOut` on the falling edge); a write to `Out[lane]` drives `LinkOut` from T.

/// Register addresses (`pcie_vhost_map.h`).
pub mod addr {
    pub const LINKADDR0: u32 = 0;
    pub const NODENUMADDR: u32 = 200;
    pub const LANESADDR: u32 = 201;
    pub const PVH_INVERT: u32 = 202;
    pub const EP_ADDR: u32 = 203;
    pub const CLK_COUNT: u32 = 204;
    pub const LINK_STATE: u32 = 205;
    pub const RESET_STATE: u32 = 206;
    pub const DISABLE_SCRAMBLING: u32 = 207;
    pub const DISABLE_8B10B: u32 = 208;
    pub const GEN2_CLK: u32 = 209;
    pub const BLOCK_MODE: u32 = 210;
    pub const PVH_STOP: u32 = 0xffff_fffd;
    pub const PVH_FINISH: u32 = 0xffff_fffe;
    pub const PVH_FATAL: u32 = 0xffff_ffff;
}

/// The wrapper's parameters (fixed per instance).
#[derive(Clone, Copy, Debug, Default)]
pub struct Params {
    pub node: u32,
    pub link_width: u32,
    pub endpoint: u32,
    pub disable_scrambling: u32,
    pub disable_8b10b: u32,
}

/// What the simulator must do after a clock (`PVH_STOP` / `PVH_FINISH` / `PVH_FATAL` were written).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Control {
    #[default]
    Run,
    Stop,
    Finish,
    Fatal,
}

/// Pins in, sampled at the clock edge.
#[derive(Clone, Copy, Debug, Default)]
pub struct PinsIn {
    /// `LinkIn0..15`, 10 bits each.
    pub link_in: [u16; 16],
    /// `ElecIdleIn` (Verilator build: the partner's `ElecIdleOut`).
    pub elec_idle_in: u16,
    /// `RxDetect` bits (`^LinkOut === 1'bx` per lane; zero for a two-state partner).
    pub rx_detect: u16,
    pub not_reset: bool,
}

/// Pins out after the clock.
#[derive(Clone, Copy, Debug, Default)]
pub struct PinsOut {
    pub link_out: [u16; 16],
    pub elec_idle_out: u16,
    pub gen2_clk_sel: bool,
    pub control: Control,
}

/// The wrapper's registers.
#[derive(Clone, Debug)]
pub struct Bus {
    pub params: Params,
    pins_in: PinsIn,
    out: [u16; 16],
    elec_idle_out: u16,
    gen2_clk_sel: bool,
    invert_in: bool,
    invert_out: bool,
    reverse_in: bool,
    reverse_out: bool,
    /// `link_opts::LANE_REVERSE`: the width of the lane reversal (0 = off).
    lane_rev: u32,
    clk_count: u32,
    not_reset_last: bool,
    control: Control,
    /// `specphy`: the spec-mode physical layer is on (set by the shell), and the mode the engine last published.
    pub spec_en: bool,
    pub spec_mode: u32,
    /// `cto`: the Completion Timeout observer switch (harness) and the oldest outstanding Non-Posted Request (engine): tag, issue `CLK_COUNT`, symbol time.
    pub cto_en: bool,
    pub cto_tag: u32,
    pub cto_t0: u32,
    pub cto_sym: u32,
}

impl Bus {
    /// The wrapper's `initial` block.
    pub fn new(params: Params) -> Self {
        Bus {
            params,
            pins_in: PinsIn::default(),
            out: [0; 16],
            elec_idle_out: 0xffff,
            gen2_clk_sel: false,
            invert_in: false,
            invert_out: false,
            reverse_in: false,
            reverse_out: false,
            lane_rev: 0,
            clk_count: 0,
            not_reset_last: false,
            control: Control::Run,
            spec_en: false,
            spec_mode: 0,
            cto_en: false,
            cto_tag: crate::cto::NONE,
            cto_t0: 0,
            cto_sym: 0,
        }
    }

    /// `CLK_COUNT` as the program reads it.
    pub fn clk_count(&self) -> u32 {
        self.clk_count
    }

    /// Start of a clock: the pins of this edge. `ClkCount`/`notResetLast` keep the values of the previous edge until
    /// [`Bus::end_clock`] (they are non-blocking assignments at the same edge in the wrapper).
    pub fn begin_clock(&mut self, pins: PinsIn) {
        self.pins_in = pins;
        // ClkCount <= ClkCount + 1 at this edge: under Verilator the #RegDel is dropped and VProc's Update access runs after
        // the edge's non-blocking assignments, so a CLK_COUNT read during edge N returns N (oracle-measured: TicksSinceReset
        // synced one higher than the pre-edge count, which shifts the UpdateFC consumption phase).
        self.clk_count = self.clk_count.wrapping_add(1);
    }

    /// VProc's `Interrupt` input: `{notReset & ~notResetLast, 2'b00}`.
    pub fn interrupt(&self) -> u32 {
        u32::from(self.pins_in.not_reset && !self.not_reset_last) << 2
    }

    /// End of a clock: the non-blocking updates of the edge, then the pins out.
    pub fn end_clock(&mut self) -> PinsOut {
        self.not_reset_last = self.pins_in.not_reset;
        let c = std::mem::take(&mut self.control);
        PinsOut {
            link_out: self.link_out(),
            elec_idle_out: self.elec_idle_out,
            gen2_clk_sel: self.gen2_clk_sel,
            control: c,
        }
    }

    /// The lane reversal of `link_opts::LANE_REVERSE` (an involution; the identity while off).
    fn rev(&self, l: usize) -> usize {
        let w = self.lane_rev as usize;
        if w > 1 && l < w { w - 1 - l } else { l }
    }

    /// `In[lane]`: the lane as the model sees it (reversal, then inversion).
    pub fn lane_in(&self, lane: usize) -> u16 {
        let lane = self.rev(lane);
        let src = if self.reverse_in { 15 - lane } else { lane };
        let v = self.pins_in.link_in[src] & 0x3ff;
        if self.invert_in { v ^ 0x3ff } else { v }
    }

    /// `LinkOut0..15` (`ELECIDLE` is `10'b0` in the two-state build the oracle runs).
    pub fn link_out(&self) -> [u16; 16] {
        let mut o = [0u16; 16];
        for (k, v) in o.iter_mut().enumerate() {
            let k = self.rev(k);
            if (self.elec_idle_out >> k) & 1 != 0 {
                *v = 0;
            } else {
                let src = if self.reverse_out { 15 - k } else { k };
                *v = (self.out[src] ^ if self.invert_out { 0x3ff } else { 0 }) & 0x3ff;
            }
        }
        o
    }

    /// The wrapper's `always @(Update)` block: one register access. `we` is a write (`VWrite`), else a read (`VRead`).
    /// Returns `DataIn`.
    pub fn access(&mut self, addr: u32, data: u32, we: bool) -> u32 {
        use addr::*;
        let p = self.params;
        match addr {
            NODENUMADDR => p.node,
            LANESADDR => p.link_width,
            EP_ADDR => p.endpoint,
            DISABLE_SCRAMBLING => p.disable_scrambling,
            DISABLE_8B10B => p.disable_8b10b,
            CLK_COUNT => self.clk_count,
            a if a < 16 => {
                if we {
                    self.out[a as usize] = (data & 0x3ff) as u16;
                }
                u32::from(self.lane_in(a as usize))
            }
            RESET_STATE => u32::from(!self.pins_in.not_reset),
            LINK_STATE => {
                if we {
                    let w = p.link_width.min(16);
                    let mask = if w >= 16 { 0xffff } else { (1u32 << w) - 1 };
                    self.elec_idle_out = ((u32::from(self.elec_idle_out) & !mask) | (data & mask)) as u16;
                }
                (u32::from(self.pins_in.rx_detect) << 16) | u32::from(self.pins_in.elec_idle_in)
            }
            crate::cto::REG_CTO_EN => u32::from(self.cto_en),
            crate::cto::REG_CTO_TAG => {
                if we {
                    self.cto_tag = data;
                }
                self.cto_tag
            }
            crate::cto::REG_CTO_T0 => {
                if we {
                    self.cto_t0 = data;
                }
                self.cto_t0
            }
            crate::cto::REG_CTO_SYM => {
                if we {
                    self.cto_sym = data;
                }
                self.cto_sym
            }
            crate::specphy::REG_EN => u32::from(self.spec_en),
            crate::specphy::REG_MODE => {
                if we {
                    self.spec_mode = data;
                }
                self.spec_mode
            }
            crate::link_opts::LANE_REVERSE => {
                if we {
                    self.lane_rev = data.min(16);
                }
                self.lane_rev
            }
            GEN2_CLK => {
                if we {
                    self.gen2_clk_sel = data & 1 != 0;
                }
                u32::from(self.gen2_clk_sel)
            }
            PVH_INVERT => {
                if we {
                    self.invert_in = data & 1 != 0;
                    self.invert_out = data & 2 != 0;
                    self.reverse_in = data & 4 != 0;
                    self.reverse_out = data & 8 != 0;
                }
                u32::from(self.invert_in)
                    | u32::from(self.invert_out) << 1
                    | u32::from(self.reverse_in) << 2
                    | u32::from(self.reverse_out) << 3
            }
            PVH_STOP => {
                if we {
                    self.control = Control::Stop;
                }
                0
            }
            PVH_FINISH => {
                if we {
                    self.control = Control::Finish;
                }
                0
            }
            PVH_FATAL => {
                if we {
                    self.control = Control::Fatal;
                }
                0
            }
            _ => {
                println!("PcieVhost: ***Error. PcieVhost---access to invalid address ({addr:08x}) from VProc");
                self.control = Control::Fatal;
                0
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lanes_invert_reverse_and_idle_like_the_wrapper() {
        let mut b = Bus::new(Params { node: 0, link_width: 16, ..Default::default() });
        let mut pins = PinsIn { not_reset: true, ..Default::default() };
        pins.link_in[0] = 0x111;
        pins.link_in[15] = 0x222;
        b.begin_clock(pins);
        assert_eq!(b.access(0, 0x0aa, true), 0x111);
        // electrical idle holds every output at idle until cleared
        assert_eq!(b.link_out()[0], 0);
        b.access(addr::LINK_STATE, 0, true);
        assert_eq!(b.link_out()[0], 0x0aa);
        // reverse + invert both sides
        b.access(addr::PVH_INVERT, 0xf, true);
        assert_eq!(b.access(0, 0x0aa, true), 0x222 ^ 0x3ff);
        assert_eq!(b.link_out()[15], 0x0aa ^ 0x3ff);
        // the clock count includes this edge (read after its non-blocking update); the reset-rise interrupt uses the
        // pre-edge notResetLast
        assert_eq!(b.access(addr::CLK_COUNT, 0, false), 1);
        assert_eq!(b.interrupt(), 4);
        b.end_clock();
        b.begin_clock(pins);
        assert_eq!(b.access(addr::CLK_COUNT, 0, false), 2);
        assert_eq!(b.interrupt(), 0);
    }
}
