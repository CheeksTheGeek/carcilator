// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The port monitor of the AXI Bridge for PCI Express Gen3: one [`Snap`] per rising `axi_aclk` edge (every signal sampled just before
//! the edge, the edge's time in ps), the PG194 rules that are observable at the pins ([`crate::rules::Kind::Pin`]) reported with the
//! rule ID and the edge's time. The monitor checks the IP and its user alike: a rule says who owes the behaviour.

use crate::regs::{MASK_EP, OFF_DECODE, OFF_MASK, OFF_STATUS};
use crate::rules::Rule;
use std::collections::VecDeque;

#[derive(Clone, Debug, Default)]
pub struct MPort {
    pub aw_valid: bool,
    pub aw_ready: bool,
    pub aw_addr: u64,
    pub aw_len: u8,
    pub aw_size: u8,
    pub aw_burst: u8,
    pub w_valid: bool,
    pub w_ready: bool,
    pub w_strb: u64,
    pub w_last: bool,
    pub ar_valid: bool,
    pub ar_ready: bool,
    pub ar_addr: u64,
    pub ar_len: u8,
    pub ar_size: u8,
    pub ar_burst: u8,
}

#[derive(Clone, Debug, Default)]
pub struct SPort {
    pub aw_valid: bool,
    pub aw_ready: bool,
    pub aw_addr: u64,
    pub aw_len: u8,
    pub aw_burst: u8,
    pub w_valid: bool,
    pub w_ready: bool,
    pub w_last: bool,
    pub b_valid: bool,
    pub b_ready: bool,
    pub b_resp: u8,
    pub ar_valid: bool,
    pub ar_ready: bool,
    pub ar_addr: u64,
    pub ar_len: u8,
    pub ar_burst: u8,
    pub r_valid: bool,
    pub r_ready: bool,
    pub r_resp: u8,
    pub r_last: bool,
}

/// The AXI4-Lite control port (`s_axi_ctl_*`).
#[derive(Clone, Debug, Default)]
pub struct Ctl {
    pub aw_valid: bool,
    pub aw_ready: bool,
    pub aw_addr: u32,
    pub w_valid: bool,
    pub w_ready: bool,
    pub w_data: u32,
    pub ar_valid: bool,
    pub ar_ready: bool,
    pub ar_addr: u32,
    pub r_valid: bool,
    pub r_ready: bool,
    pub r_data: u32,
}

#[derive(Clone, Debug, Default)]
pub struct Snap {
    pub t_ps: u64,
    pub sys_rst_n: bool,
    pub axi_aresetn: bool,
    pub axi_ctl_aresetn: bool,
    pub m: MPort,
    pub s: SPort,
    pub ctl: Ctl,
    pub interrupt_out: bool,
    pub intx_msi_request: bool,
    pub intx_msi_grant: bool,
    pub msi_enable: bool,
    pub msi_vector_num: u8,
    pub msi_vector_width: u8,
    pub msix_enable: bool,
    pub msix_int: bool,
    pub msix_sent: bool,
    pub msix_fail: bool,
}

#[derive(Clone, Debug)]
pub struct MonCfg {
    pub data_bytes: usize,
    /// axi_aclk period in ps (the configured user clock).
    pub period_ps: u64,
    /// AXI BAR apertures `base..=high` (slave port).
    pub apertures: Vec<(u64, u64)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    pub rule: Rule,
    pub t_ps: u64,
    pub msg: String,
}

pub struct Monitor {
    cfg: MonCfg,
    pub violations: Vec<Violation>,
    prev: Snap,
    seen: bool,
    prev_t: Option<u64>,
    // master write beats
    m_beat: usize,
    // slave expected responses: Some(rule) = this transaction must be answered SLVERR for that rule
    s_b: VecDeque<Option<Rule>>,
    s_r: VecDeque<(Option<Rule>, usize)>,
    // control shadow
    aw: Option<u32>,
    wd: Option<u32>,
    ar: Option<u32>,
    mask: u32,
    gd: bool,
    // interrupts
    owed_assert: bool,
    owed_deassert: bool,
    msi_out: u32,
    msix_busy: bool,
    // resets
    rst_edge: Option<u64>,
}

impl Monitor {
    pub fn new(cfg: MonCfg) -> Monitor {
        Monitor {
            cfg,
            violations: Vec::new(),
            prev: Snap::default(),
            seen: false,
            prev_t: None,
            m_beat: 0,
            s_b: VecDeque::new(),
            s_r: VecDeque::new(),
            aw: None,
            wd: None,
            ar: None,
            mask: 0,
            gd: false,
            owed_assert: false,
            owed_deassert: false,
            msi_out: 0,
            msix_busy: false,
            rst_edge: None,
        }
    }

    fn flag(&mut self, rule: Rule, t: u64, msg: String) {
        self.violations.push(Violation { rule, t_ps: t, msg });
    }

    fn lanes(&self) -> u64 {
        self.cfg.data_bytes as u64
    }

    /// One rising `axi_aclk` edge.
    pub fn step(&mut self, s: &Snap) {
        let t = s.t_ps;
        let p = std::mem::take(&mut self.prev);
        let had_prev = self.seen;
        // ---- A3-CLK-1: the period of axi_aclk
        if let Some(pt) = self.prev_t
            && t - pt != self.cfg.period_ps {
                self.flag(Rule::ClkPeriod, t, format!("axi_aclk period {} ps, configured {} ps", t - pt, self.cfg.period_ps));
            }
        self.prev_t = Some(t);
        let bytes = self.lanes();
        // ---- master port
        if s.m.aw_valid && s.m.aw_ready {
            if s.m.aw_burst != 1 {
                self.flag(Rule::MstBurst, t, format!("master awburst {} is not INCR", s.m.aw_burst));
            }
            self.check_size(t, s.m.aw_size, s.m.aw_len, s.m.aw_addr, bytes);
        }
        if s.m.ar_valid && s.m.ar_ready {
            if s.m.ar_burst != 1 {
                self.flag(Rule::MstBurst, t, format!("master arburst {} is not INCR", s.m.ar_burst));
            }
            self.check_size(t, s.m.ar_size, s.m.ar_len, s.m.ar_addr, bytes);
        }
        if s.m.w_valid && s.m.w_ready {
            let first = self.m_beat == 0;
            let sb = s.m.w_strb & (if bytes >= 64 { u64::MAX } else { (1u64 << bytes) - 1 });
            let full = if bytes >= 64 { u64::MAX } else { (1u64 << bytes) - 1 };
            let tz = sb.trailing_zeros();
            let ok = if sb == 0 {
                false
            } else if first && s.m.w_last {
                (sb >> tz) & ((sb >> tz) + 1) == 0
            } else if first {
                sb == full << tz & full
            } else if s.m.w_last {
                sb & (sb + 1) == 0
            } else {
                sb == full
            };
            if !ok {
                self.flag(Rule::MstStrobe, t, format!("master wstrb {sb:#x} on beat {} (last {})", self.m_beat, s.m.w_last));
            }
            self.m_beat = if s.m.w_last { 0 } else { self.m_beat + 1 };
        }
        // ---- slave port: transactions the bridge must answer SLVERR
        if s.s.aw_valid && s.s.aw_ready {
            let forced = if s.s.aw_burst != 1 {
                Some(Rule::SlvBurst)
            } else if !self.in_aperture(s.s.aw_addr) {
                Some(Rule::TrnMiss)
            } else {
                None
            };
            self.s_b.push_back(forced);
        }
        if s.s.ar_valid && s.s.ar_ready {
            let forced = if s.s.ar_burst != 1 {
                Some(Rule::SlvBurst)
            } else if !self.in_aperture(s.s.ar_addr) {
                Some(Rule::TrnMiss)
            } else {
                None
            };
            self.s_r.push_back((forced, usize::from(s.s.ar_len) + 1));
        }
        if s.s.b_valid && s.s.b_ready
            && let Some(Some(rule)) = self.s_b.pop_front()
            && s.s.b_resp != 2 {
                self.flag(rule, t, format!("slave bresp {} for a transaction that must be answered SLVERR", s.s.b_resp));
            }
        if s.s.r_valid && s.s.r_ready
            && let Some((forced, n)) = self.s_r.front_mut() {
                if let Some(rule) = *forced
                    && s.s.r_resp != 2 {
                        let rule = rule;
                        self.violations.push(Violation { rule, t_ps: t, msg: format!("slave rresp {} for a read that must be answered SLVERR", s.s.r_resp) });
                    }
                *n -= 1;
                if s.s.r_last || *n == 0 {
                    self.s_r.pop_front();
                }
            }
        // ---- control port shadow (interrupt registers)
        if s.ctl.aw_valid && s.ctl.aw_ready {
            self.aw = Some(s.ctl.aw_addr & 0xfff);
        }
        if s.ctl.w_valid && s.ctl.w_ready {
            self.wd = Some(s.ctl.w_data);
        }
        if let (Some(a), Some(d)) = (self.aw, self.wd) {
            self.aw = None;
            self.wd = None;
            match a & !3 {
                OFF_MASK => self.mask = d & MASK_EP,
                OFF_STATUS => self.gd = d & 0x100 != 0,
                _ => {}
            }
        }
        if s.ctl.ar_valid && s.ctl.ar_ready {
            self.ar = Some(s.ctl.ar_addr & 0xfff);
        }
        if s.ctl.r_valid && s.ctl.r_ready
            && let Some(a) = self.ar.take()
            && a & !3 == OFF_DECODE && s.ctl.r_data & self.mask != 0 && !self.gd && !s.interrupt_out {
                self.flag(Rule::IntOut, t, format!("Interrupt Decode read {:#x} with mask {:#x} but interrupt_out is low", s.ctl.r_data, self.mask));
            }
        if s.interrupt_out && (self.gd || self.mask == 0) {
            self.flag(Rule::IntOut, t, format!("interrupt_out high with mask {:#x}, global disable {}", self.mask, self.gd));
        }
        // ---- legacy interrupt
        if !s.msi_enable {
            let rise = s.intx_msi_request && !p.intx_msi_request;
            let fall = !s.intx_msi_request && p.intx_msi_request;
            if rise && self.owed_deassert && had_prev {
                self.flag(Rule::IntxReassert, t, "intx_msi_request reasserted before the second intx_msi_grant".into());
            }
            if rise {
                self.owed_assert = true;
            }
            if fall && !self.owed_assert {
                self.owed_deassert = true;
            }
            if s.intx_msi_grant {
                if self.owed_assert {
                    self.owed_assert = false;
                    if fall || !s.intx_msi_request {
                        self.owed_deassert = true;
                    }
                } else {
                    self.owed_deassert = false;
                }
            }
        } else {
            // ---- MSI
            let rise = s.intx_msi_request && !p.intx_msi_request;
            if s.intx_msi_request && p.intx_msi_request {
                self.flag(Rule::MsiPulse, t, "intx_msi_request held for more than one axi_aclk cycle".into());
            }
            if rise {
                self.msi_out += 1;
                let vectors = 1u32 << s.msi_vector_width.min(5);
                if u32::from(s.msi_vector_num) >= vectors {
                    self.flag(Rule::MsiVector, t, format!("MSI vector {} with {} enabled", s.msi_vector_num, vectors));
                }
            }
            if s.intx_msi_grant {
                if self.msi_out == 0 {
                    self.flag(Rule::MsiGrant, t, "intx_msi_grant with no MSI request outstanding".into());
                } else {
                    self.msi_out -= 1;
                }
            }
        }
        // ---- MSI-X
        if s.msix_sent || s.msix_fail {
            self.msix_busy = false;
        }
        if s.msix_int && !p.msix_int {
            if !s.msix_enable || self.msix_busy {
                self.flag(Rule::MsixSeq, t, format!("cfg_interrupt_msix_int with enable {} busy {}", s.msix_enable, self.msix_busy));
            }
            self.msix_busy = true;
        }
        // ---- resets (A3-RST-1, A3-RST-2)
        if s.axi_aresetn && (!s.sys_rst_n || !s.axi_ctl_aresetn) {
            self.flag(Rule::RstAxi, t, format!("axi_aresetn high with sys_rst_n {} axi_ctl_aresetn {}", s.sys_rst_n, s.axi_ctl_aresetn));
        }
        if s.sys_rst_n {
            // a trace that starts with the resets already released (the reset was before the first edge) is settled
            let n = *self.rst_edge.get_or_insert(if !had_prev && s.axi_ctl_aresetn { 1000 } else { 0 });
            // edge 0 samples sys_rst_n high; axi_ctl_aresetn is first sampled high at edge 3 (two axi_aclk cycles of delay)
            if s.axi_ctl_aresetn && n < 3 && !p.axi_ctl_aresetn {
                self.flag(Rule::RstCtl, t, format!("axi_ctl_aresetn deasserted {n} edges after sys_rst_n, want 3"));
            }
            if !s.axi_ctl_aresetn && n == 3 {
                self.flag(Rule::RstCtl, t, "axi_ctl_aresetn still asserted two axi_aclk cycles after sys_rst_n deasserted".into());
            }
            self.rst_edge = Some(n + 1);
        } else {
            self.rst_edge = None;
            if s.axi_ctl_aresetn {
                self.flag(Rule::RstCtl, t, "axi_ctl_aresetn deasserted while sys_rst_n is low".into());
            }
        }
        self.seen = true;
        self.prev = s.clone();
    }

    fn in_aperture(&self, a: u64) -> bool {
        self.cfg.apertures.iter().any(|&(lo, hi)| a >= lo && a <= hi)
    }

    fn check_size(&mut self, t: u64, size: u8, len: u8, addr: u64, bytes: u64) {
        let full = bytes.trailing_zeros() as u8;
        let ok = size == full || (len == 0 && size == 2);
        if !ok {
            self.flag(Rule::MstSize, t, format!("master burst size {size} len {len}: want {full}, or size 2 on a single beat"));
        }
        let sz = 1u64 << size.min(7);
        let end = (addr & !(sz - 1)) + (u64::from(len) + 1) * sz;
        if addr & !0xfff != (end - 1) & !0xfff {
            self.flag(Rule::MstBoundary, t, format!("master burst {addr:#x}..{end:#x} crosses a 4 KB boundary"));
        }
    }
}
