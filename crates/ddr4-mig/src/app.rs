// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The MIG-shaped native application interface (docs/ref/mig_ddr4_ports.md): signal groups, the address map and the checker
//! of the application-side rules (`MIG-*`).

/// Bytes in one application data word (BL8 x 64-bit channel).
pub const WORD: usize = 64;

/// What the user logic drives on the native interface during one `ui_clk` cycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AppIn {
    pub en: bool,
    pub cmd: u8,
    pub addr: u64,
    pub hi_pri: bool,
    pub wdf_wren: bool,
    pub wdf_end: bool,
    pub wdf_data: [u8; WORD],
    /// Unknown (X/Z) bits of `wdf_data`: they travel to the DRAM pins as unknowns.
    pub wdf_x: [u8; WORD],
    /// One bit per byte, 1 = byte not written.
    pub wdf_mask: u64,
    pub ref_req: bool,
    pub zq_req: bool,
    pub correct_en: bool,
    /// An unknown (X/Z) bit on a sampled control input of this cycle (set by the simulator glue, D4).
    pub x_ctrl: bool,
    /// The AXI4 slave front end saw an unknown (X/Z) bit on a sampled AXI control input in this cycle (`MIG-X-2`).
    pub x_axi: bool,
}

impl Default for AppIn {
    fn default() -> AppIn {
        AppIn {
            en: false,
            cmd: 0,
            addr: 0,
            hi_pri: false,
            wdf_wren: false,
            wdf_end: false,
            wdf_data: [0; WORD],
            wdf_x: [0; WORD],
            wdf_mask: 0,
            ref_req: false,
            zq_req: false,
            correct_en: true,
            x_ctrl: false,
            x_axi: false,
        }
    }
}

/// What the controller drives during one `ui_clk` cycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AppOut {
    pub rdy: bool,
    pub wdf_rdy: bool,
    pub rd_valid: bool,
    pub rd_end: bool,
    pub rd_data: [u8; WORD],
    /// Unknown (X) bits of `rd_data` (reads of never-written or corrupted cells).
    pub rd_x: [u8; WORD],
    pub calib_complete: bool,
    pub ref_ack: bool,
    pub zq_ack: bool,
    pub ecc_single: u8,
    pub ecc_multiple: u8,
    pub ecc_err_addr: u64,
    /// The first beat of the transfer with a correctable error: (data as returned to the user, i.e. corrected while `correct_en`, check byte as read).
    pub ecc_ce: Option<(u64, u8)>,
    /// The first beat with an uncorrectable error: (data as read, check byte as read).
    pub ecc_ue: Option<(u64, u8)>,
}

impl Default for AppOut {
    fn default() -> AppOut {
        AppOut {
            rdy: false,
            wdf_rdy: false,
            rd_valid: false,
            rd_end: false,
            rd_data: [0; WORD],
            rd_x: [0; WORD],
            calib_complete: false,
            ref_ack: false,
            zq_ack: false,
            ecc_single: 0,
            ecc_multiple: 0,
            ecc_err_addr: 0,
            ecc_ce: None,
            ecc_ue: None,
        }
    }
}

/// `app_cmd` codes.
pub const CMD_WRITE: u8 = 0;
pub const CMD_READ: u8 = 1;
/// Write with byte mask on an ECC channel: read-modify-write (PG150 Table 4-12).
pub const CMD_WR_BYTES: u8 = 3;

/// The address map `ROW_COLUMN_BANK` of the model (one unit = one 64-bit beat; a BL8 burst moves 8 units):
/// `{row, col[col_bits-1:3], ba[1:0], bg, col[2:0]}`, LSB last. So consecutive bursts walk the bank groups first.
#[derive(Clone, Copy, Debug)]
pub struct AddrMap {
    /// Rank address bits above the row (PG150 Table 4-10: `app_addr[BG+BANK+COL+ROW +: RANK_WIDTH]`); 0 for one rank.
    pub rank_bits: u32,
    pub bg_bits: u32,
    pub row_bits: u32,
    pub col_bits: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DramAddr {
    pub rank: u8,
    pub bg: u8,
    pub ba: u8,
    pub row: u32,
    /// Column of the burst start (a multiple of 8).
    pub col: u32,
}

impl AddrMap {
    pub fn new(bank_groups: u32, row_bits: u32, col_bits: u32) -> AddrMap {
        AddrMap {
            rank_bits: 0,
            bg_bits: bank_groups.trailing_zeros(),
            row_bits,
            col_bits,
        }
    }
    /// The same map with `ranks` (1, 2 or 4) ranks.
    pub fn with_ranks(mut self, ranks: usize) -> AddrMap {
        self.rank_bits = (ranks as u32).trailing_zeros();
        self
    }
    pub fn app_bits(&self) -> u32 {
        self.col_bits + self.bg_bits + 2 + self.row_bits + self.rank_bits
    }
    pub fn decode(&self, a: u64) -> DramAddr {
        let bgb = self.bg_bits;
        let bg = ((a >> 3) & ((1 << bgb) - 1)) as u8;
        let ba = ((a >> (3 + bgb)) & 3) as u8;
        let ch = (a >> (5 + bgb)) & ((1 << (self.col_bits - 3)) - 1);
        let row = ((a >> (5 + bgb + self.col_bits - 3)) & ((1 << self.row_bits) - 1)) as u32;
        let rank = ((a >> (5 + bgb + self.col_bits - 3 + self.row_bits)) & ((1 << self.rank_bits) - 1)) as u8;
        DramAddr {
            rank,
            bg,
            ba,
            row,
            col: (ch as u32) << 3,
        }
    }
    pub fn encode(&self, d: DramAddr) -> u64 {
        let bgb = self.bg_bits;
        (d.bg as u64) << 3
            | (d.ba as u64) << (3 + bgb)
            | ((d.col >> 3) as u64) << (5 + bgb)
            | (d.row as u64) << (5 + bgb + self.col_bits - 3)
            | (d.rank as u64) << (5 + bgb + self.col_bits - 3 + self.row_bits)
    }
}

/// An application-interface rule (IDs as in docs/ref/mig_ddr4_ports.md).
pub struct AppRule {
    pub id: &'static str,
    pub text: &'static str,
}

pub const APP_RULES: &[AppRule] = &[
    AppRule { id: "MIG-CMD-1", text: "app_en dropped or the request changed before app_rdy accepted it" },
    AppRule { id: "MIG-CMD-2", text: "app_cmd code other than write (000), read (001) or wr_bytes (011)" },
    AppRule { id: "MIG-WR-1", text: "app_wdf_wren without app_wdf_end (a 4:1 write word is one burst)" },
    AppRule { id: "MIG-WR-2", text: "write data presented more than two clocks after its write command was accepted" },
    AppRule { id: "MIG-WR-3", text: "app_wdf_wren dropped or the write data changed before app_wdf_rdy accepted it" },
    AppRule { id: "MIG-WR-4", text: "ECC channel: a write with a non-zero app_wdf_mask issued as write (000) instead of wr_bytes (011)" },
    AppRule { id: "MIG-X-2", text: "X or Z on a sampled AXI4 slave control input (a valid / ready, or the address-channel fields, wstrb, wlast of a valid channel); the channel is treated as idle" },
    AppRule { id: "MIG-X-1", text: "X or Z on a sampled application control input (app_en, app_cmd, app_addr, app_wdf_wren, app_wdf_end)" },
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppViolation {
    pub rule: &'static str,
    pub cycle: u64,
    pub detail: String,
}

impl std::fmt::Display for AppViolation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} violated at ui_clk cycle {}: {}", self.rule, self.cycle, self.detail)
    }
}

/// Checks the user logic's behaviour on the native interface, once per `ui_clk` cycle.
#[derive(Clone, Debug, Default)]
pub struct AppChecker {
    pub ecc: bool,
    cycle: u64,
    held: Option<(u8, u64, bool)>,
    held_wd: Option<([u8; WORD], u64)>,
    wr_cmds: u64,
    wr_data: u64,
    /// The write-command count of the last three cycles.
    wr_hist: [u64; 3],
    wr_reported: u64,
    /// ECC: per accepted write command whether it was a plain write, per accepted data word whether it carried a mask.
    plain: std::collections::VecDeque<bool>,
    masked: std::collections::VecDeque<bool>,
}

impl AppChecker {
    pub fn new(ecc: bool) -> AppChecker {
        AppChecker {
            ecc,
            ..AppChecker::default()
        }
    }

    /// `app` as driven during the cycle, `out` the controller's outputs during the same cycle.
    pub fn check(&mut self, app: &AppIn, out: &AppOut) -> Vec<AppViolation> {
        let mut v = Vec::new();
        let n = self.cycle;
        let mut add = |rule: &'static str, detail: String| v.push(AppViolation { rule, cycle: n, detail });
        if app.x_ctrl {
            add("MIG-X-1", "unknown bit on a control input".into());
        }
        if app.x_axi {
            add("MIG-X-2", "unknown bit on an AXI4 slave control input".into());
        }
        if let Some(h) = self.held.take()
            && !(app.en && (app.cmd, app.addr, app.hi_pri) == h)
        {
            add("MIG-CMD-1", "request dropped or changed before app_rdy".into());
        }
        let cmd_ok = app.cmd == CMD_WRITE || app.cmd == CMD_READ || app.cmd == CMD_WR_BYTES;
        if app.en {
            if !cmd_ok {
                add("MIG-CMD-2", format!("app_cmd = {}", app.cmd));
            }
            if !out.rdy {
                self.held = Some((app.cmd, app.addr, app.hi_pri));
            } else if app.cmd == CMD_WRITE || app.cmd == CMD_WR_BYTES {
                self.wr_cmds += 1;
                self.plain.push_back(app.cmd == CMD_WRITE);
            }
        }
        if let Some(h) = self.held_wd.take()
            && !(app.wdf_wren && (app.wdf_data, app.wdf_mask) == h)
        {
            add("MIG-WR-3", "write data dropped or changed before app_wdf_rdy".into());
        }
        if app.wdf_wren {
            if !app.wdf_end {
                add("MIG-WR-1", "app_wdf_wren without app_wdf_end".into());
            }
            if out.wdf_rdy {
                self.wr_data += 1;
                self.masked.push_back(app.wdf_mask != 0);
            } else {
                self.held_wd = Some((app.wdf_data, app.wdf_mask));
            }
        }
        while self.ecc && !self.plain.is_empty() && !self.masked.is_empty() {
            let (p, m) = (self.plain.pop_front().unwrap(), self.masked.pop_front().unwrap());
            if p && m {
                add("MIG-WR-4", "ECC write with a non-zero app_wdf_mask must be wr_bytes (011)".into());
            }
        }
        if !self.ecc {
            self.plain.clear();
            self.masked.clear();
        }
        // a write accepted at cycle j needs its data presented (accepted, or being offered) by cycle j + 2
        let presented = self.wr_data + (app.wdf_wren && !out.wdf_rdy) as u64;
        if self.wr_hist[1] > presented && self.wr_hist[1] > self.wr_reported {
            self.wr_reported = self.wr_hist[1];
            add("MIG-WR-2", format!("{} write commands accepted by two clocks ago, {} data words presented", self.wr_hist[1], presented));
        }
        self.wr_hist = [self.wr_cmds, self.wr_hist[0], self.wr_hist[1]];
        self.cycle += 1;
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn address_round_trip() {
        let m = AddrMap::new(4, 15, 10);
        assert_eq!(m.app_bits(), 29);
        let m16 = AddrMap::new(2, 15, 10);
        assert_eq!(m16.app_bits(), 28);
        for a in [0u64, 8, 0x1fff_fff8, 0x1234_5678 & !7, 0x18] {
            let d = m.decode(a);
            assert_eq!(m.encode(d), a & !7 & ((1 << 29) - 1));
        }
        assert_eq!(m.decode(8).bg, 1);
        assert_eq!(m.decode(32).ba, 1);
    }
}
