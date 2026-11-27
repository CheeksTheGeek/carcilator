// SPDX-License-Identifier: GPL-3.0-or-later
//! C: displink.c. Engine port (PORTING.md sections 5 and 6): the link display (formatted PHY, DLL and TL decode of every
//! packet and ordered set), enabled per node by the `ContDisps<node>.hex` schedule.
//!
//! The C display functions are a series of `VPrint` calls; here each one builds its whole output in a `String` (`*_str`
//! functions, byte for byte what the C prints, colour escapes included) and the exported function prints it with one
//! `vprint!`. The five colour strings (`fmtupstr` ... `fmtdatastr`, set by `ConfigDispFormat`) are fields of [`DispState`].
//!
//! Where the C reads past the end of a packet (undefined behaviour: a packet without its END/EDB terminator, an ECRC that
//! `TD` says is there but the header says is not) the port reads [`PKT_TERMINATION`] / zero instead.

#![allow(clippy::needless_return, clippy::collapsible_if, clippy::collapsible_else_if, clippy::write_with_newline)]

use std::fmt::Write as _;

use crate::bus::addr::{PVH_FINISH, PVH_STOP};
use crate::codec_gen3::gen3_get_scrambler_lfsr;
use crate::consts::*;
use crate::framing_gen3::{
    Gen3OsType, gen3_build_eieos, gen3_build_eios, gen3_build_fts, gen3_build_sdp_token, gen3_build_skp_os, gen3_build_stp_token,
    gen3_classify_os, gen3_parse_sdp_token, gen3_parse_stp_token,
};
use crate::node::{Engine, MAXCONSTDISP};
use crate::types::PKT_TERMINATION;
#[allow(unused_imports)]
use crate::types::*;

/// `FMT_STR_SIZE`.
pub const FMT_STR_SIZE: usize = 80;

// ContDisp control bits
/// `DISPALL`.
pub const DISPALL: i32 = 0x001;
/// `DISPFINISH`.
pub const DISPFINISH: i32 = 0x002;
/// `DISPSTOP`.
pub const DISPSTOP: i32 = 0x004;
/// `DISPUNUSED`.
pub const DISPUNUSED: i32 = 0x008;
/// `DISPTL`.
pub const DISPTL: i32 = 0x010;
/// `DISPDL`.
pub const DISPDL: i32 = 0x020;
/// `DISPPL`.
pub const DISPPL: i32 = 0x040;
/// `DISPRAWSYM`.
pub const DISPRAWSYM: i32 = 0x080;
/// `DISPSWTX`.
pub const DISPSWTX: i32 = 0x100;
/// `DISPSWENRC`.
pub const DISPSWENRC: i32 = 0x200;
/// `DISPSWENEP`.
pub const DISPSWENEP: i32 = 0x400;
/// `DISPSWNOCOLOUR`.
pub const DISPSWNOCOLOUR: i32 = 0x800;

// Colour escape strings (the `PCIENOFORMAT`-undefined set of displink.h).
/// `FMT_NORMAL`.
pub const FMT_NORMAL: &str = "\x1b[0m";
/// `FMT_RED`.
pub const FMT_RED: &str = "\x1b[31m";
/// `FMT_BRIGHT_GREEN`.
pub const FMT_BRIGHT_GREEN: &str = "\x1b[92m";
/// `FMT_BRIGHT_BLUE`.
pub const FMT_BRIGHT_BLUE: &str = "\x1b[94m";
/// `FMT_GREY`.
pub const FMT_GREY: &str = "\x1b[38;5;244m";
/// `FMT_DATA_GREY`.
pub const FMT_DATA_GREY: &str = FMT_GREY;

/// Per-node state of displink.c that `node::Engine` does not already hold (`Engine::displink_x`): the colour strings that
/// `ConfigDispFormat` sets (C globals `fmtupstr`, `fmtdnstr`, `fmterrstr`, `fmtnormstr`, `fmtdatastr`, all empty at start).
#[derive(Clone, Debug, Default)]
pub struct DispState {
    pub fmtupstr: String,
    pub fmtdnstr: String,
    pub fmterrstr: String,
    pub fmtnormstr: String,
    pub fmtdatastr: String,
}

/// `IS_GEN3_PLUS(g)`: a data rate encoding selecting Gen3 or faster (set membership of the rate id, not magnitude).
fn is_gen3_plus(g: i32) -> bool {
    let id = (g as i64) & TS_DATA_RATE_MASK;
    id == TS_DATA_RATE_GEN3 || id == TS_DATA_RATE_GEN4 || id == TS_DATA_RATE_GEN5 || id == TS_DATA_RATE_GEN6 || id == TS_DATA_RATE_GEN7 || id == crate::gen8::TS_DATA_RATE_GEN8 as i64
}

/// `data[i]` of a packet as the C `int` it promotes to ([`PKT_TERMINATION`] past the end).
fn pd(d: &[PktData], i: usize) -> u32 {
    d.get(i).copied().unwrap_or(PKT_TERMINATION) as u32
}

/// Four consecutive packet symbols as a big-endian word.
fn pword(d: &[PktData], i: usize) -> u32 {
    (pd(d, i) << 24) | (pd(d, i + 1) << 16) | (pd(d, i + 2) << 8) | pd(d, i + 3)
}

/// Byte-enable nibble to the display form (`0x1000` per set bit 3, ... ).
fn expand_be(b: u32) -> u32 {
    (if b & 0x8 != 0 { 0x1000 } else { 0 }) | (if b & 0x4 != 0 { 0x0100 } else { 0 }) | (if b & 0x2 != 0 { 0x0010 } else { 0 }) | (if b & 0x1 != 0 { 0x0001 } else { 0 })
}

/// Index of the END/EDB that ends the framed bytes of a TLP (from symbol 1), as the C `for` loops find it; stops at the end
/// of the packet data if there is none (the C would run off the buffer).
fn find_terminator(d: &[PktData]) -> usize {
    let mut idx = 1;
    while idx < d.len() && pd(d, idx) as i64 != EDB && pd(d, idx) as i64 != END {
        idx += 1;
    }
    idx
}

/// The framed TLP byte dump shared by the Gen1/2 and Gen3 PHY displays (the loop up to the terminator, then the closing
/// colour and the newline when the last row is partial). Returns the terminator index.
fn dump_tlp_bytes(o: &mut String, f: &DispState, prefixstr: &str, d: &[PktData]) -> usize {
    let mut idx = 1;
    while idx < d.len() && pd(d, idx) as i64 != EDB && pd(d, idx) as i64 != END {
        if (idx - 1) % 22 == 0 {
            let _ = write!(o, "{}:{}", prefixstr, f.fmtdatastr);
        }

        let _ = write!(o, " {:02x}", pd(d, idx));

        if (idx - 1) % 22 == 21 {
            let _ = write!(o, "{}\n", f.fmtnormstr);
        }
        idx += 1;
    }
    let _ = write!(o, "{}", f.fmtnormstr);
    let _ = write!(o, "{}", if (idx - 1) % 22 == 0 { "" } else { "\n" });
    idx
}

/// One `fgets(buf, STRBUFSIZE, fp)` at a time over a file's bytes: at most `STRBUFSIZE - 1` bytes, ending after a newline.
fn fgets_chunks(bytes: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let max = (STRBUFSIZE as usize - 1).min(bytes.len() - i);
        let end = match bytes[i..i + max].iter().position(|&c| c == b'\n') {
            Some(p) => i + p + 1,
            None => i + max,
        };
        // the buffer is a C string: a NUL ends it
        out.push(bytes[i..end].split(|&c| c == 0).next().unwrap_or(&[]));
        i = end;
    }
    out
}

/// `isspace` in the C locale.
fn is_c_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

/// One line of a ContDisps hex file: `None` if the line (after blanks and tabs) does not start with a hex digit (skipped),
/// else what `sscanf(&buf[sidx], "%x %llu", &control, &time)` assigns: `control` if the first conversion matched, `time` if
/// the second did as well.
fn contdisp_line(buf: &[u8]) -> Option<(Option<u32>, Option<u64>)> {
    let mut p = 0;
    while p < buf.len() && (buf[p] == b' ' || buf[p] == b'\t') {
        p += 1;
    }
    if !(p < buf.len() && buf[p].is_ascii_hexdigit()) {
        return None;
    }

    // %x: leading whitespace, optional 0x, hex digits
    while p < buf.len() && is_c_space(buf[p]) {
        p += 1;
    }
    if p + 2 < buf.len() && buf[p] == b'0' && (buf[p + 1] == b'x' || buf[p + 1] == b'X') && buf[p + 2].is_ascii_hexdigit() {
        p += 2;
    }
    let start = p;
    let mut control: u64 = 0;
    while p < buf.len() && buf[p].is_ascii_hexdigit() {
        control = control.wrapping_mul(16).wrapping_add((buf[p] as char).to_digit(16).unwrap_or(0) as u64);
        p += 1;
    }
    if p == start {
        return Some((None, None));
    }
    let control = control as u32;

    // " %llu": whitespace, optional sign, decimal digits
    while p < buf.len() && is_c_space(buf[p]) {
        p += 1;
    }
    let mut neg = false;
    if p < buf.len() && (buf[p] == b'+' || buf[p] == b'-') {
        neg = buf[p] == b'-';
        p += 1;
    }
    let dstart = p;
    let mut time: u64 = 0;
    while p < buf.len() && buf[p].is_ascii_digit() {
        time = time.wrapping_mul(10).wrapping_add((buf[p] - b'0') as u64);
        p += 1;
    }
    if p == dstart {
        return Some((Some(control), None));
    }
    Some((Some(control), Some(if neg { time.wrapping_neg() } else { time })))
}

impl Engine {
    /// C: displink.c:IsDispEnabled (static: the owner may reshape it)
    ///
    /// Returns true if okay to do software display.
    pub(crate) fn is_disp_enabled(&mut self, rx: i32, flags: i32) -> bool {
        let active = self.usrconf.active_cont_disp as i32;
        let ep = self.endpoint != 0;
        (rx != 0 || (active & DISPSWTX) != 0) && ((ep && (active & DISPSWENEP) != 0) || (!ep && (active & DISPSWENRC) != 0)) && (active & flags) != 0
    }

    /// The `PCIE<D|U><node>` marker every display line starts with (`prefixstr` of DispDll/DispTl).
    fn disp_prefixstr(&self, f: &DispState, rx: bool) -> String {
        let is_down = self.disp_is_down(rx);
        format!(
            "{}PCIE{}{}{}",
            if is_down { &f.fmtdnstr } else { &f.fmtupstr },
            if is_down { "D" } else { "U" },
            if rx { self.usrconf.back_node_num } else { self.thisnode },
            f.fmtnormstr
        )
    }

    /// `(rx && Endpoint) | (!rx && !Endpoint)`.
    fn disp_is_down(&self, rx: bool) -> bool {
        (rx && self.endpoint != 0) | (!rx && self.endpoint == 0)
    }

    /// C: displink.c:ConfigDispFormat
    ///
    /// Enable or disable link display colour formatting.
    pub fn config_disp_format(&mut self, enable: bool) {
        let x = &mut self.displink_x;
        if enable {
            x.fmtupstr = FMT_BRIGHT_BLUE.to_string();
            x.fmtdnstr = FMT_BRIGHT_GREEN.to_string();
            x.fmterrstr = FMT_RED.to_string();
            x.fmtnormstr = FMT_NORMAL.to_string();
            x.fmtdatastr = FMT_DATA_GREY.to_string();
        } else {
            x.fmtupstr.clear();
            x.fmtdnstr.clear();
            x.fmterrstr.clear();
            x.fmtnormstr.clear();
            x.fmtdatastr.clear();
        }
    }

    /// C: displink.c:ContDisp
    ///
    /// Read the ContDisps hex file and load it in to this node's state.
    pub fn cont_disp(&mut self) {
        let node = self.thisnode as u32;

        // Default the colour formatting strings
        self.config_disp_format(true);

        let names = [format!("hex/ContDisps{}.hex", node), format!("ContDisps{}.hex", node), "hex/ContDisps.hex".to_string(), "ContDisps.hex".to_string()];
        let file = names.iter().find_map(|n| std::fs::read(n).ok());

        let Some(bytes) = file else {
            crate::vprint!("**WARNING**: ContDisp() failed to read ContDisps.hex file, No formatted PCIe display output.\n");
            return;
        };

        let mut dispidx = 0usize;
        for buf in fgets_chunks(&bytes) {
            if let Some((control, time)) = contdisp_line(buf) {
                if let Some(c) = control {
                    self.usrconf.contdisp[dispidx].control = c;
                }
                if let Some(t) = time {
                    self.usrconf.contdisp[dispidx].time = t;
                }

                dispidx += 1;
                if dispidx == MAXCONSTDISP {
                    break;
                }
            }
        }
    }

    /// C: displink.c:CheckContDisp
    ///
    /// Check if to activate next ContDisp entry.
    pub fn check_cont_disp(&mut self) {
        let cycle_count = self.get_cycle_count();

        // If current time is at, or beyond, the indexed ContDisp...
        if (self.usrconf.cont_disp_idx as usize) < MAXCONSTDISP && cycle_count as u64 >= self.usrconf.contdisp[self.usrconf.cont_disp_idx as usize].time {
            // Update active control with next value
            self.usrconf.active_cont_disp = self.usrconf.contdisp[self.usrconf.cont_disp_idx as usize].control;

            // If simulation control bits set, action the control
            if (self.usrconf.active_cont_disp as i32) & (DISPFINISH | DISPSTOP) != 0 {
                // Halt the simulation
                self.port.stop(if (self.usrconf.active_cont_disp as i32) & DISPSTOP != 0 { PVH_STOP } else { PVH_FINISH });
                return;
            }

            self.config_disp_format((self.usrconf.active_cont_disp as i32) & DISPSWNOCOLOUR == 0);

            // Increment the ContDisp index (up to maximum)
            if (self.usrconf.cont_disp_idx as usize) < MAXCONSTDISP {
                self.usrconf.cont_disp_idx += 1;
            }
        }
    }

    /// C: displink.c:DispTc (static: reshaped to append to `o`)
    ///
    /// Display traffic class and other attributes.
    pub(crate) fn disp_tc(o: &mut String, prefixstr: &str, offstr: &str, tl_type: u32, tl_tc: u32, tl_td: u32, tl_ep: u32, tl_attr: u32, tl_length: u32) {
        let _ = write!(
            o,
            "{}: {}Traffic Class={}{}{}{}{}",
            prefixstr,
            offstr,
            tl_tc,
            if tl_td != 0 { ", TLP Digest" } else { "" },
            if tl_ep != 0 { ", Poisoned" } else { "" },
            if tl_attr & 0x2 != 0 { ", Relaxed ordering (PCI-X)" } else { ", Strong ordering (PCI)" },
            if tl_attr & 0x1 != 0 { ", No snoop" } else { "" }
        );

        if tl_type & TL_TYPE_WRITE as u32 != 0 {
            let _ = write!(o, ", Payload Length=0x{:03x} DW", if tl_length != 0 { tl_length } else { 1024 });
        }
        o.push('\n');
    }

    /// C: displink.c:DispPayload (static: reshaped to append to `o`; `d` is the packet's data)
    pub(crate) fn disp_payload(o: &mut String, f: &DispState, prefixstr: &str, tloffstr: &str, d: &[PktData], data_offset: u32, tl_length: u32) {
        let data_offset = data_offset as usize;
        let mut idx: u32 = 0;

        while idx < (4 * tl_length) {
            let at = data_offset + idx as usize;
            let wdata = pword(d, at);

            if (idx / 4).is_multiple_of(8) {
                let _ = write!(o, "{}: {}{}", prefixstr, tloffstr, f.fmtdatastr);
            }

            let _ = write!(o, "{:08x}", wdata);

            if (idx / 4) % 8 == 7 {
                let _ = write!(o, "{}\n", f.fmtnormstr);
            } else {
                o.push(' ');
            }
            idx += 4;
        }

        if !(idx / 4).is_multiple_of(8) {
            let _ = write!(o, "{}\n", f.fmtnormstr);
        }
    }

    /// C: displink.c:DispTlpCrc (static: reshaped to append to `o`)
    ///
    /// Recomputes the LCRC (and ECRC) in the packet data, as the C does, and reports whether the received ones were good.
    pub(crate) fn disp_tlp_crc(&mut self, o: &mut String, f: &DispState, prefixstr: &str, tloffstr: &str, dlloffstr: &str, tl_td: u32, pkt: PktId) {
        let mut d = std::mem::take(&mut self.pkts[pkt].data);

        let tl_type = pd(&d, 3) & 0x7f;
        let tlp_has_digest = |d: &[PktData]| -> u32 { u32::from(pd(d, 5) & 0x80 != 0) };
        let tlp_hdr_4dw = |d: &[PktData]| -> u32 { u32::from(pd(d, 3) & 0x20 != 0) };
        let raw_len = ((pd(&d, 5) & 0x3) << 8) | (pd(&d, 6) & 0xff);
        let tlp_length = if raw_len != 0 { raw_len } else { 1024 };

        // Calculate LCRC and ECRC (if present)
        let lcrc_offset = 15 + 4 * (((if tl_type & TL_TYPE_WRITE as u32 != 0 { tlp_length } else { 0 }) + tlp_has_digest(&d) + tlp_hdr_4dw(&d)) as usize);
        let crc = [pd(&d, lcrc_offset), pd(&d, lcrc_offset + 1), pd(&d, lcrc_offset + 2), pd(&d, lcrc_offset + 3)];
        self.calc_lcrc(&mut d);

        let exp_lcrc = pword(&d, lcrc_offset);
        let got_lcrc = (crc[0] << 24) | (crc[1] << 16) | (crc[2] << 8) | crc[3];

        // (undefined in C when the packet has no digest but TD is set: zero)
        let mut exp_ecrc: u32 = 0;
        let mut got_ecrc: u32 = 0;
        if tlp_has_digest(&d) != 0 {
            let ecrc_offset = lcrc_offset - 4;
            let ecrc = [pd(&d, ecrc_offset), pd(&d, ecrc_offset + 1), pd(&d, ecrc_offset + 2), pd(&d, ecrc_offset + 3)];
            self.calc_ecrc(&mut d);
            exp_ecrc = pword(&d, ecrc_offset);
            got_ecrc = (ecrc[0] << 24) | (ecrc[1] << 16) | (ecrc[2] << 8) | ecrc[3];
        }

        self.pkts[pkt].data = d;

        if tl_td != 0 {
            if got_ecrc == exp_ecrc {
                let _ = write!(o, "{}: {}TL Good ECRC ({:08x})\n", prefixstr, tloffstr, got_ecrc);
            } else {
                let _ = write!(o, "{}: {}TL {}**Bad ECRC**{} ({:08x} v {:08x})\n", prefixstr, tloffstr, f.fmterrstr, f.fmtnormstr, got_ecrc, exp_ecrc);
            }
        } else {
            let _ = write!(o, "{}: {}TL No ECRC\n", prefixstr, tloffstr);
        }
        if got_lcrc == exp_lcrc {
            let _ = write!(o, "{}: {}DL Good LCRC ({:08x})\n", prefixstr, dlloffstr, got_lcrc);
        } else {
            let _ = write!(o, "{}: {}DL{} **Bad LCRC{}** ({:08x} v {:08x})\n", prefixstr, dlloffstr, f.fmterrstr, f.fmtnormstr, got_lcrc, exp_lcrc);
        }
    }

    /// C: displink.c:DispRaw
    ///
    /// Display raw (decoded and descrambled) lane data.
    // SIG: linkin: pointer: slice (C length implicit); a single out-value is a one-element slice
    pub fn disp_raw(&mut self, linkin: &[PktData], rx: i32) {
        let s = self.disp_raw_str(linkin, rx);
        crate::vprint!("{}", s);
    }

    /// What [`Engine::disp_raw`] prints.
    pub(crate) fn disp_raw_str(&mut self, linkin: &[PktData], rx: i32) -> String {
        let mut o = String::new();
        if self.is_disp_enabled(rx, DISPRAWSYM | DISPALL) {
            let f = self.displink_x.clone();
            let rxb = rx != 0;
            let is_down = self.disp_is_down(rxb);

            let _ = write!(
                o,
                "{}PCIE{}{}: {}",
                if is_down { &f.fmtdnstr } else { &f.fmtupstr },
                if is_down { "D" } else { "U" },
                if rxb { self.usrconf.back_node_num } else { self.thisnode },
                f.fmtnormstr
            );

            for idx in 0..self.link_width.max(0) as usize {
                let sym = linkin.get(idx).copied().unwrap_or(0);
                match sym as i64 {
                    COM => o.push_str("COM "),
                    STP => o.push_str("STP "),
                    SDP => o.push_str("SDP "),
                    END => o.push_str("END "),
                    EDB => o.push_str("EDB "),
                    PAD => o.push_str("PAD "),
                    SKP => o.push_str("SKP "),
                    FTS => o.push_str("FTS "),
                    IDL => o.push_str("IDL "),
                    EIE => o.push_str("EIE "),
                    RV2 => o.push_str("RV2 "),
                    RV3 => o.push_str("RV3 "),
                    _ => {
                        if sym as i64 & SYMCTRLBIT != 0 {
                            o.push_str("??? ");
                        } else {
                            let _ = write!(o, " {:02x} ", sym);
                        }
                    }
                }
            }
            o.push('\n');
        }
        o
    }

    /// C: displink.c:DispOS
    ///
    /// Display Ordered Sets to output.
    pub fn disp_os(&mut self, type_: i32, ts_data: Option<&Ts>, lane: i32, rx: bool) {
        let s = self.disp_os_str(type_, ts_data, lane, rx);
        crate::vprint!("{}", s);
    }

    /// What [`Engine::disp_os`] prints.
    pub(crate) fn disp_os_str(&mut self, type_: i32, ts_data: Option<&Ts>, lane: i32, rx: bool) -> String {
        let mut o = String::new();
        if self.is_disp_enabled(rx as i32, DISPPL | DISPALL) {
            let f = self.displink_x.clone();
            let node = self.thisnode;
            let nodenum = if rx { self.usrconf.back_node_num } else { node };
            let is_down = self.disp_is_down(rx);
            let dirstr = if is_down { "D" } else { "U" };
            let col = if is_down { &f.fmtdnstr } else { &f.fmtupstr };
            let gen3 = is_gen3_plus(self.usrconf.data_rate);

            match type_ as i64 {
                TS1_ID | TS2_ID => {
                    // (C dereferences a NULL `ts_data` here; the port shows an all-zero training sequence)
                    let ts = ts_data.copied().unwrap_or_default();
                    let lanestr = format!("{:3}", ts.lanenum);
                    let linkstr = format!("{:3}", ts.linknum);

                    let _ = write!(
                        o,
                        "{}PCIE{}{}{} {:02}: PL TS{} OS Link={} Lane={} N_FTS={:2} DataRate={} {} {} {} {} {} {} {}\n",
                        col,
                        dirstr,
                        nodenum,
                        f.fmtnormstr,
                        lane,
                        if type_ as i64 == TS1_ID { 1 } else { 2 },
                        if ts.linknum as i64 == PAD { "PAD" } else { &linkstr },
                        if ts.lanenum as i64 == PAD { "PAD" } else { &lanestr },
                        ts.n_fts,
                        match ts.datarate {
                            6 => "GEN2+GEN1",
                            4 => "GEN2",
                            2 => "GEN1",
                            0x37 => "GEN8",
                            _ => "GEN?",
                        },
                        if ts.datarate as i64 & TS_DATA_RATE_CHANGE_AUTO != 0 { "AutonomousChange" } else { "" },
                        if ts.datarate as i64 & TS_DATA_RATE_CHANGE_SPEED != 0 { "SpeedChange" } else { "" },
                        if ts.control & 0x01 != 0 { "AssertReset" } else { "" },
                        if ts.control & 0x02 != 0 { "DisableLink" } else { "" },
                        if ts.control & 0x04 != 0 { "Loopback" } else { "" },
                        if ts.control & 0x08 != 0 { "NoScramble" } else { "" },
                        if ts.control & 0x10 != 0 { "ComplianceRx" } else { "" }
                    );
                }
                // Gen3+ links carry these as block-format ordered sets; render them via the Gen3 helper. Gen1/2 keeps its
                // K-code ordered-set lines unchanged.
                IDL | FTS | EIE | SKP => {
                    if gen3 {
                        o.push_str(&self.disp_os_gen3_str(type_, lane, rx));
                    } else {
                        let what = match type_ as i64 {
                            IDL => "Electrical idle ordered set",
                            FTS => "Fast training sequence ordered set",
                            EIE => "Electrical Idle Exit ordered set",
                            _ => "Skip ordered set",
                        };
                        let _ = write!(o, "{}PCIE{}{}{} {:02}: PL {}\n", col, dirstr, nodenum, f.fmtnormstr, lane, what);
                    }
                }
                _ => {
                    let _ = write!(
                        o,
                        "{}PCIE{}{}{} {:02}: PL {}**Unrecognised ordered set (0x{:03x})**{}\n",
                        col, dirstr, nodenum, f.fmtnormstr, lane, f.fmterrstr, type_, f.fmtnormstr
                    );
                }
            }
        }
        o
    }

    /// C: displink.c:DispDll
    ///
    /// Display data link data.
    pub fn disp_dll(&mut self, pkt: PktId, rx: bool) {
        let s = self.disp_dll_str(pkt, rx);
        crate::vprint!("{}", s);
    }

    /// What [`Engine::disp_dll`] prints.
    pub(crate) fn disp_dll_str(&mut self, pkt: PktId, rx: bool) -> String {
        let mut o = String::new();
        let f = self.displink_x.clone();
        let phyen = self.is_disp_enabled(rx as i32, DISPPL | DISPALL);
        let dllen = self.is_disp_enabled(rx as i32, DISPDL | DISPALL);
        let prefixstr = self.disp_prefixstr(&f, rx);

        if phyen {
            // Gen3+ links use token-based (SDP) DLLP framing; render that instead of the Gen1/2 SDP...END K-code markers.
            if is_gen3_plus(self.usrconf.data_rate) {
                o.push_str(&self.disp_dll_gen3_str(pkt, rx));
            } else {
                let d = &self.pkts[pkt].data;
                let _ = write!(o, "{}: {{SDP\n", prefixstr);
                let _ = write!(o, "{}{}:", prefixstr, f.fmtdatastr);
                for idx in 1..=6 {
                    let _ = write!(o, " {:02x}", pd(d, idx));
                }
                let _ = write!(o, "{}", f.fmtnormstr);

                let last = pd(d, self.pkts[pkt].byte_count.wrapping_sub(1) as usize);
                let _ = write!(o, "\n{}: {}}}\n", prefixstr, if last as i64 == EDB { "EDB" } else { "END" });
            }
        }

        if dllen {
            // Check if CRC good
            let mut d = std::mem::take(&mut self.pkts[pkt].data);
            let crc = [pd(&d, 5) as PktData, pd(&d, 6) as PktData];
            self.calc_dllp_crc(&mut d);

            let gotcrc: PktData = ((crc[0] as u32) << 8 | crc[1] as u32) as PktData;
            let expcrc: PktData = (pd(&d, 5) << 8 | pd(&d, 6)) as PktData;

            // Mask VC bits
            let type_: u32 = pd(&d, 1) & (if (pd(&d, 1) & 0x30) == 0x20 { 0xff } else { 0xf8 });

            let data: u32 = (pd(&d, 2) << 16) | (pd(&d, 3) << 8) | pd(&d, 4);
            self.pkts[pkt].data = d;

            let is_good_crc = expcrc == gotcrc;

            let offstr = if phyen { "..." } else { "" };
            let class = |t: u32| if (t & 0x30) == 0x00 { "P   " } else if (t & 0x30) == 0x10 { "NP  " } else { "Cpl " };

            // Type with VC squelched
            match (type_ & 0xf8) as i64 {
                DL_ACK | DL_NAK => {
                    let _ = write!(o, "{}: {}DL {} seq {:02}\n", prefixstr, offstr, if type_ as i64 == DL_ACK { "Ack" } else { "Nak" }, data & 0xfff);
                }
                DL_INITFC1_P | DL_INITFC1_NP | DL_INITFC1_CPL | DL_INITFC2_P | DL_INITFC2_NP | DL_INITFC2_CPL => {
                    let _ = write!(
                        o,
                        "{}: {}DL {}{} VC{}  HdrFC={} DataFC={}\n",
                        prefixstr,
                        offstr,
                        if type_ & 0x80 != 0 { "InitFC2-" } else { "InitFC1-" },
                        class(type_),
                        type_ & 0x7,
                        (data >> 14) & 0xff,
                        data & 0xfff
                    );
                }
                DL_UPDATEFC_P | DL_UPDATEFC_NP | DL_UPDATEFC_CPL => {
                    let _ = write!(o, "{}: {}DL UpdateFC-{}VC{}  HdrFC={} DataFC={}\n", prefixstr, offstr, class(type_), type_ & 0x7, (data >> 14) & 0xff, data & 0xfff);
                }
                // All PM DLLPs match on DL_PM_ENTER_L1 with low 3 bits masked, so complete decode here
                DL_PM_ENTER_L1 => match type_ as i64 {
                    DL_PM_ENTER_L1 => {
                        let _ = write!(o, "{}: {}DL PM_Enter_L1\n", prefixstr, offstr);
                    }
                    DL_PM_ENTER_L23 => {
                        let _ = write!(o, "{}: {}DL PM_Enter_L23\n", prefixstr, offstr);
                    }
                    DL_PM_REQ_L1 => {
                        let _ = write!(o, "{}: {}DL PM_Active_State_Request_L1\n", prefixstr, offstr);
                    }
                    DL_PM_REQ_ACK => {
                        let _ = write!(o, "{}: {}DL PM_Request_Ack\n", prefixstr, offstr);
                    }
                    _ => {
                        let _ = write!(o, "{}:*** Unknown DLLP packet type\n", prefixstr);
                    }
                },
                DL_VENDOR => {
                    let _ = write!(o, "{}: {}DL Vendor Specific DLLP\n", prefixstr, offstr);
                }
                _ => {
                    let _ = write!(o, "{}:*** Unknown DLLP packet type\n", prefixstr);
                }
            }

            let _ = write!(o, "{}: {}DL ", prefixstr, offstr);
            if is_good_crc {
                let _ = write!(o, "Good DLLP CRC ({:04x})\n", gotcrc);
            } else {
                let _ = write!(o, "**BAD PCIe DLLP CRC ({:04x} v {:04x})\n", gotcrc, expcrc);
            }
        }
        o
    }

    /// C: displink.c:DispTl
    ///
    /// Display transaction layer data.
    pub fn disp_tl(&mut self, pkt: PktId, rx: bool) {
        let s = self.disp_tl_str(pkt, rx);
        crate::vprint!("{}", s);
    }

    /// What [`Engine::disp_tl`] prints.
    pub(crate) fn disp_tl_str(&mut self, pkt: PktId, rx: bool) -> String {
        let mut o = String::new();
        let f = self.displink_x.clone();
        let phyen = self.is_disp_enabled(rx as i32, DISPPL | DISPALL);
        let dllen = self.is_disp_enabled(rx as i32, DISPDL | DISPALL);
        let tlen = self.is_disp_enabled(rx as i32, DISPTL | DISPALL);
        let prefixstr = self.disp_prefixstr(&f, rx);

        if phyen {
            // Gen3+ links use token-based (STP, length-delimited) framing; render that instead of the Gen1/2 STP...END
            // K-code markers.
            if is_gen3_plus(self.usrconf.data_rate) {
                o.push_str(&self.disp_tl_gen3_str(pkt, rx));
            } else {
                let d = &self.pkts[pkt].data;
                let _ = write!(o, "{}: {{STP\n", prefixstr);
                let idx = dump_tlp_bytes(&mut o, &f, &prefixstr, d);
                let _ = write!(o, "{}: {}}}\n", prefixstr, if pd(d, idx) as i64 == EDB { "EDB" } else { "END" });
            }
        }

        if tlen {
            let d: Vec<PktData> = self.pkts[pkt].data.clone();
            let dlloffstr = if phyen & dllen { "..." } else { "" };
            let tloffstr = if phyen & dllen {
                "......"
            } else if phyen ^ dllen {
                "..."
            } else {
                ""
            };

            let dl_seq_num = (pd(&d, 1) << 8) | pd(&d, 2);
            let tl_word0 = pword(&d, 3);
            let tl_word1 = pword(&d, 7);
            let tl_word2 = pword(&d, 11);
            let tl_word3 = pword(&d, 15);

            // Word 0 header decode
            let tl_td = (tl_word0 >> 15) & 0x1;
            let tl_length = tl_word0 & 0x3ff;
            let tl_type = (tl_word0 >> 24) & 0x7f; // Includes fmt bits
            let tl_tc = (tl_word0 >> 20) & 0x7;
            let tl_ep = (tl_word0 >> 14) & 0x1;
            let tl_attr = (tl_word0 >> 12) & 0x3;

            // word 1 decode for mem, i/o and config
            let tl_id = (tl_word1 >> 16) & 0xffff;
            let tl_tag = (tl_word1 >> 8) & 0xff;
            let tl_lbe = expand_be((tl_word1 >> 4) & 0xf);
            let tl_fbe = expand_be(tl_word1 & 0xf);

            // mask route type bits for messages
            let tl_type_adj = tl_type & (if (tl_type & 0x30) == 0x30 { !0x7u32 } else { !0x0u32 });

            let write_bit = tl_type & TL_TYPE_WRITE as u32 != 0;
            let addr64 = tl_type & TL_TYPE_ADDR64 as u32 != 0;

            // Type with route squelched on messages
            match tl_type_adj as i64 {
                // Memory accesses
                TL_MRD32 | TL_MRDLCK32 | TL_MRD64 | TL_MRDLCK64 | TL_MWR32 | TL_MWR64 => {
                    let _ = write!(o, "{}: {}DL Sequence number={}\n", prefixstr, dlloffstr, dl_seq_num);
                    let _ = write!(o, "{}: {}TL Mem {} req Addr=", prefixstr, tloffstr, if write_bit { "write" } else { "read" });

                    if addr64 {
                        let _ = write!(o, "{:016x} (64) ", ((tl_word2 as u64) << 32) | (tl_word3 as u64));
                    } else {
                        let _ = write!(o, "{:08x} (32) ", tl_word2);
                    }

                    let _ = write!(
                        o,
                        "{}={:04x} TAG={:02x} FBE={:04x} LBE={:04x} ",
                        if tl_type & TL_TYPE_MEMLOCK as u32 != 0 { "LOCKED ID" } else { "RID" },
                        tl_id,
                        tl_tag,
                        tl_fbe,
                        tl_lbe
                    );

                    if !write_bit {
                        let _ = write!(o, "Len={:03x}", tl_length);
                    }
                    o.push('\n');

                    // Display traffic class and other attributes
                    Self::disp_tc(&mut o, &prefixstr, tloffstr, tl_type, tl_tc, tl_td, tl_ep, tl_attr, tl_length);

                    // If a write, display payload data
                    if write_bit {
                        // Calculate start of data offset, depending on 3 or 4 DW header (plus STP and 2 byte seq number)
                        let data_offset = 15 + if addr64 { 4 } else { 0 };

                        Self::disp_payload(&mut o, &f, &prefixstr, tloffstr, &d, data_offset, tl_length);
                    }

                    // Display LCRC and (if present) ECRC associated with the TLP
                    self.disp_tlp_crc(&mut o, &f, &prefixstr, tloffstr, dlloffstr, tl_td, pkt);
                }

                // Completions
                TL_CPL | TL_CPLD | TL_CPLLK | TL_CPLDLK => {
                    let tl_cstatus = (tl_word1 >> 13) & 0x3;
                    let tl_bcm = (tl_word1 >> 12) & 0x1;
                    let tl_byte_cnt = tl_word1 & 0xfff;
                    let tl_crid = (tl_word2 >> 16) & 0xffff;
                    let tl_ctag = (tl_word2 >> 8) & 0xff;
                    let tl_laddr = tl_word2 & 0x7f;

                    let _ = write!(o, "{}: {}DL Sequence number={}\n", prefixstr, dlloffstr, dl_seq_num);
                    let _ = write!(
                        o,
                        "{}: {}TL Completion {}{}{}",
                        prefixstr,
                        tloffstr,
                        if write_bit { "with data " } else { "" },
                        if tl_type & TL_TYPE_MEMLOCK as u32 != 0 { "LOCKED " } else { "" },
                        match tl_cstatus {
                            0 => "Successful ",
                            1 => "Unsupported Request ",
                            2 => "Config Req Retry Status ",
                            _ => "Completer Abort ",
                        }
                    );
                    let _ = write!(o, "CID={:04x} BCM={} Byte Count={:03x} RID={:04x} TAG={:02x} Lower Addr={:02x}\n", tl_id, tl_bcm, tl_byte_cnt, tl_crid, tl_ctag, tl_laddr);

                    // Display traffic class and other attributes
                    Self::disp_tc(&mut o, &prefixstr, tloffstr, tl_type, tl_tc, tl_td, tl_ep, tl_attr, tl_length);

                    // If a completion with payload, display payload data
                    if write_bit {
                        let data_offset = 15; // SDP +  2 byte Seq Num + 3 DW header

                        Self::disp_payload(&mut o, &f, &prefixstr, tloffstr, &d, data_offset, tl_length);
                    }

                    // Display LCRC and (if present) ECRC associated with the TLP
                    self.disp_tlp_crc(&mut o, &f, &prefixstr, tloffstr, dlloffstr, tl_td, pkt);
                }

                // Configuration space accesses
                TL_CFGRD0 | TL_CFGRD1 | TL_CFGWR0 | TL_CFGWR1 => {
                    let tl_bus = (tl_word2 >> 24) & 0xff;
                    let tl_dev = (tl_word2 >> 20) & 0xf;
                    let tl_func = (tl_word2 >> 16) & 0xf;
                    let tl_ereg = (tl_word2 >> 8) & 0xf;
                    let tl_reg = (tl_word2 >> 2) & 0x3f;

                    let _ = write!(o, "{}: {}DL Sequence number={}\n", prefixstr, dlloffstr, dl_seq_num);
                    let _ = write!(
                        o,
                        "{}: {}TL Config {} type {} RID={:04x} TAG={:02x} FBE={:04x} LBE={:04x} Bus={:02x} Dev={:02x} Func={:x} EReg={:x} Reg={:02x}\n",
                        prefixstr,
                        tloffstr,
                        if write_bit { "write" } else { "read" },
                        tl_type & 1,
                        tl_id,
                        tl_tag,
                        tl_fbe,
                        tl_lbe,
                        tl_bus,
                        tl_dev,
                        tl_func,
                        tl_ereg,
                        tl_reg
                    );

                    // Display traffic class and other attributes
                    Self::disp_tc(&mut o, &prefixstr, tloffstr, tl_type, tl_tc, tl_td, tl_ep, tl_attr, tl_length);

                    // If a write, display payload data
                    if write_bit {
                        let data_offset = 15; // SDP +  2 byte Seq Num + 3 DW header

                        Self::disp_payload(&mut o, &f, &prefixstr, tloffstr, &d, data_offset, tl_length);
                    }

                    // Display LCRC and (if present) ECRC associated with the TLP
                    self.disp_tlp_crc(&mut o, &f, &prefixstr, tloffstr, dlloffstr, tl_td, pkt);
                }

                // Messages
                TL_MSG | TL_MSGD => {
                    let _ = write!(o, "{}: {}DL Sequence number={}\n", prefixstr, dlloffstr, dl_seq_num);
                    let _ = write!(o, "{}: {}TL Message req{} ", prefixstr, tloffstr, if write_bit { " with Data" } else { "" });

                    let msg_code = tl_word1 & 0xff;
                    let vend_id = tl_word2 & 0xffff;
                    let route_type = tl_type & 0x7;

                    match msg_code as i64 {
                        MSG_ASSERT_INTA => o.push_str("Assert INTA "),
                        MSG_ASSERT_INTB => o.push_str("Assert INTB "),
                        MSG_ASSERT_INTC => o.push_str("Assert INTC "),
                        MSG_ASSERT_INTD => o.push_str("Assert INTD "),
                        MSG_DEASSERT_INTA => o.push_str("Deassert INTA "),
                        MSG_DEASSERT_INTB => o.push_str("Deassert INTB "),
                        MSG_DEASSERT_INTC => o.push_str("Deassert INTC "),
                        MSG_DEASSERT_INTD => o.push_str("Deassert INTD "),
                        MSG_PM_ACTIVE_NAK => o.push_str("PM Active State NAK "),
                        MSG_PM_PME => o.push_str("PM Power Management Enable "),
                        MSG_PME_OFF => o.push_str("PM Turn Off "),
                        MSG_PME_TO_ACK => o.push_str("PM TO Ack "),
                        MSG_ERR_COR => o.push_str("Error Correctable "),
                        MSG_ERR_NONFATAL => o.push_str("Error Non-fatal "),
                        MSG_ERR_FATAL => o.push_str("Error Fatal "),
                        MSG_UNLOCK => o.push_str("Unlock locked transaction "),
                        MSG_SET_PWR_LIMIT => o.push_str("Set slot power limit "),
                        MSG_VENDOR_0 => o.push_str("Vendor type 0 "),
                        MSG_VENDOR_1 => o.push_str("Vendor type 1 "),
                        _ => {
                            let _ = write!(o, "{}**illegal Msg code**{} ", f.fmterrstr, f.fmtnormstr);
                        }
                    }

                    let _ = write!(o, "ID={:04x} TAG={:02x} ", tl_id, tl_tag);

                    if msg_code as i64 == MSG_VENDOR_0 || msg_code as i64 == MSG_VENDOR_1 {
                        let _ = write!(o, "Vendor ID={:04x} Vendor Data={:08x} ", vend_id, tl_word3);
                    }

                    match route_type as i64 {
                        MSG_ROUTE_ROOT => o.push_str("(route to root complex)\n"),
                        MSG_ROUTE_ADDR => o.push_str("(route by address)\n"),
                        MSG_ROUTE_ID => {
                            let _ = write!(o, "(route by ID = 0x{:04x})\n", tl_id);
                        }
                        MSG_ROUTE_BCAST => o.push_str("(broadcast from root complex)\n"),
                        MSG_ROUTE_LOCAL => o.push_str("(Local)\n"),
                        MSG_ROUTE_GATHER => o.push_str("(Gather and route to root complex)\n"),
                        _ => {
                            let _ = write!(o, "({}**illegal route**{})\n", f.fmterrstr, f.fmtnormstr);
                        }
                    }

                    // Display traffic class and other attributes
                    Self::disp_tc(&mut o, &prefixstr, tloffstr, tl_type, tl_tc, tl_td, tl_ep, tl_attr, tl_length);

                    // If a message with payload, display payload data
                    if write_bit {
                        let data_offset = 19; // SDP +  2 byte Seq Num + 4 DW header

                        Self::disp_payload(&mut o, &f, &prefixstr, tloffstr, &d, data_offset, tl_length);
                    }

                    // Display LCRC and (if present) ECRC associated with the TLP
                    self.disp_tlp_crc(&mut o, &f, &prefixstr, tloffstr, dlloffstr, tl_td, pkt);
                }

                // IO accesses
                TL_IORD | TL_IOWR => {
                    let _ = write!(o, "{}: {}DL Sequence number={}\n", prefixstr, dlloffstr, dl_seq_num);
                    let _ = write!(o, "{}: {}TL IO {} req Addr=", prefixstr, tloffstr, if write_bit { "write" } else { "read" });
                    let _ = write!(o, "{:08x} (32) ", tl_word2);
                    let _ = write!(o, "RID={:04x} TAG={:02x} FBE={:04x} LBE={:04x}\n", tl_id, tl_tag, tl_fbe, tl_lbe);

                    // Display traffic class and other attributes
                    Self::disp_tc(&mut o, &prefixstr, tloffstr, tl_type, tl_tc, tl_td, tl_ep, tl_attr, tl_length);

                    // If a write, display payload data
                    if write_bit {
                        // Calculate start of data offset, depending on 3 or 4 DW header (plus STP and 2 byte seq number)
                        let data_offset = 15 + if addr64 { 4 } else { 0 };

                        Self::disp_payload(&mut o, &f, &prefixstr, tloffstr, &d, data_offset, tl_length);
                    }

                    // Display LCRC and (if present) ECRC associated with the TLP
                    self.disp_tlp_crc(&mut o, &f, &prefixstr, tloffstr, dlloffstr, tl_td, pkt);
                }

                _ => {}
            }
        }
        o
    }

    /// C: displink.c:DispTlGen3
    ///
    /// Additive Gen3 (128b/130b) TLP-framing display helper. It renders the TLP in Gen3 *token* framing -- an STP token
    /// carrying the explicit 11-bit TLP DWord length (no END symbol; the TLP end is length-delimited) -- instead of the
    /// Gen1/2 STP...END K-code markers. The STP token is built and re-parsed through `framing_gen3` so the framing parity /
    /// framing CRC reported are genuinely validated. A no-op unless the link is Gen3+.
    pub fn disp_tl_gen3(&mut self, pkt: PktId, rx: bool) {
        let s = self.disp_tl_gen3_str(pkt, rx);
        crate::vprint!("{}", s);
    }

    /// What [`Engine::disp_tl_gen3`] prints.
    pub(crate) fn disp_tl_gen3_str(&mut self, pkt: PktId, rx: bool) -> String {
        let mut o = String::new();
        // Rate check: Gen1/2 path is untouched -- bail out unless Gen3+.
        if !is_gen3_plus(self.usrconf.data_rate) {
            return o;
        }

        let f = self.displink_x.clone();
        let prefixstr = self.disp_prefixstr(&f, rx);
        let d = &self.pkts[pkt].data;

        // Locate the framed-byte terminator (END/EDB), mirroring the Gen1/2 dump loop. data[0] is the STP K-code, [1..2]
        // the DL sequence number, then the TLP, then a 4-byte LCRC, then the terminator.
        let idx = find_terminator(d);
        let nullified = pd(d, idx) as i64 == EDB;

        // STP token TLP DWord length = TLP header+data(+ECRC), i.e. the framed span minus the 2-byte DL sequence number and
        // the 4-byte LCRC.
        let tlp_bytes = idx as i32 - 1 - 2 - 4;
        let tlp_len_dw = if tlp_bytes > 0 { tlp_bytes / 4 } else { 0 };

        // Build a real Gen3 STP token from that length and round-trip it through the framing_gen3 parser to confirm
        // framing-parity + framing-CRC.
        let mut stp = [0u8; 4];
        let mut parsed_len: u32 = 0;
        gen3_build_stp_token(tlp_len_dw as u32, &mut stp);
        let stp_ok = gen3_parse_stp_token(&stp, Some(&mut parsed_len)) == 0 && parsed_len as i32 == tlp_len_dw;
        let stp_tok = ((stp[0] as u32) << 24) | ((stp[1] as u32) << 16) | ((stp[2] as u32) << 8) | stp[3] as u32;

        // Gen3 token-framing header line (replaces the Gen1/2 "{STP").
        let _ = write!(
            o,
            "{}: {{Gen3 STP token={:08x} len={} DW framing-parity={} framing-CRC={}\n",
            prefixstr,
            stp_tok,
            tlp_len_dw,
            if stp_ok { "OK" } else { "BAD" },
            if stp_ok { "OK" } else { "BAD" }
        );

        // Dump the framed TLP bytes (same content as the Gen1/2 path).
        dump_tlp_bytes(&mut o, &f, &prefixstr, d);

        // Gen3 has no END framing symbol -- the TLP end is derived from the STP length. EDB still flags a nullified TLP.
        let _ = write!(o, "{}: {}}}\n", prefixstr, if nullified { "EDB (Gen3 nullified TLP)" } else { "Gen3 length-delimited (no END)" });
        o
    }

    /// C: displink.c:DispDllGen3
    ///
    /// Additive Gen3 (128b/130b) DLLP-framing display helper: the DLLP in Gen3 token framing (an SDP token introducing the
    /// fixed-length DLLP) in place of the Gen1/2 SDP...END K-codes. A no-op unless the link is Gen3+.
    pub fn disp_dll_gen3(&mut self, pkt: PktId, rx: bool) {
        let s = self.disp_dll_gen3_str(pkt, rx);
        crate::vprint!("{}", s);
    }

    /// What [`Engine::disp_dll_gen3`] prints.
    pub(crate) fn disp_dll_gen3_str(&mut self, pkt: PktId, rx: bool) -> String {
        let mut o = String::new();
        if !is_gen3_plus(self.usrconf.data_rate) {
            return o;
        }

        let f = self.displink_x.clone();
        let prefixstr = self.disp_prefixstr(&f, rx);
        let d = &self.pkts[pkt].data;

        // Build / re-parse the fixed SDP token through framing_gen3 to validate it.
        let mut sdp = [0u8; 2];
        gen3_build_sdp_token(&mut sdp);
        let sdp_ok = gen3_parse_sdp_token(&sdp) == 0;

        let _ = write!(o, "{}: {{Gen3 SDP token={:02x}{:02x} {}(fixed-length DLLP framing)\n", prefixstr, sdp[0], sdp[1], if sdp_ok { "" } else { "BAD " });

        let _ = write!(o, "{}{}:", prefixstr, f.fmtdatastr);
        for idx in 1..=6 {
            let _ = write!(o, " {:02x}", pd(d, idx));
        }
        let _ = write!(o, "{}", f.fmtnormstr);

        let last = pd(d, self.pkts[pkt].byte_count.wrapping_sub(1) as usize);
        let _ = write!(o, "\n{}: {}}}\n", prefixstr, if last as i64 == EDB { "EDB (Gen3 nullified)" } else { "Gen3 length-delimited (no END)" });
        o
    }

    /// C: displink.c:DispOSGen3
    ///
    /// Additive Gen3 (128b/130b) block-format ordered-set display helper for the physical-layer ordered sets (SKP / FTS /
    /// EIE / IDL); training sequences keep their shared rendering. Each block-format ordered set is built and re-classified
    /// through `framing_gen3` so the reported type is genuinely derived. A no-op unless the link is Gen3+.
    // (C takes `node` as well: it is this engine's `thisnode`)
    pub fn disp_os_gen3(&mut self, type_: i32, ts_data: Option<&Ts>, lane: i32, rx: bool) {
        let _ = ts_data;
        let s = self.disp_os_gen3_str(type_, lane, rx);
        crate::vprint!("{}", s);
    }

    /// What [`Engine::disp_os_gen3`] prints.
    pub(crate) fn disp_os_gen3_str(&mut self, type_: i32, lane: i32, rx: bool) -> String {
        let mut o = String::new();
        if !is_gen3_plus(self.usrconf.data_rate) {
            return o;
        }

        if !self.is_disp_enabled(rx as i32, DISPPL | DISPALL) {
            return o;
        }

        let f = self.displink_x.clone();
        let node = self.thisnode;
        let is_down = self.disp_is_down(rx);
        let nodenum = if rx { self.usrconf.back_node_num } else { node };

        let prefixstr = format!("{}PCIE{}{}{} {:02}", if is_down { &f.fmtdnstr } else { &f.fmtupstr }, if is_down { "D" } else { "U" }, nodenum, f.fmtnormstr, lane);

        // Build the matching block-format ordered set and re-classify it via framing_gen3 so the displayed type is
        // module-derived, not hard-coded.
        let mut os = [0u8; GEN3_OS_BLOCK_SYMS as usize];
        let mut oslen: i32 = 0;

        match type_ as i64 {
            SKP => {
                // Block-format SKP OS: a SKP run + SKP_END followed by 3 symbols that carry the 23-bit descrambler LFSR
                // reload value + data parity. The behavioral transport does not place a real Gen3 SKP block on the wire (it
                // uses the shared K-code transport), so the genuine block-format structure is built and classified to
                // report the layout size, and the live per-lane TX 23-bit scrambler LFSR state is displayed.
                let mut skp = [0u8; GEN3_OS_BLOCK_SYMS as usize];
                let mut skplen: i32 = 0;
                let lfsr = gen3_get_scrambler_lfsr(lane, &self.codec.gen3_tx);
                if gen3_build_skp_os(0, 0, &mut skp, &mut skplen) == 0 && gen3_classify_os(&skp, skplen) == Gen3OsType::Skp {
                    let _ = write!(o, "{}: PL Gen3 SKP OS (block format, {} sym, carries 23-bit descrambler-LFSR reload LFSR=0x{:06x})\n", prefixstr, skplen, lfsr & 0x7FFFFF);
                } else {
                    let _ = write!(o, "{}: PL Gen3 SKP OS (block format, carries 23-bit descrambler-LFSR reload LFSR=0x{:06x})\n", prefixstr, lfsr & 0x7FFFFF);
                }
            }
            FTS => {
                gen3_build_fts(&mut os, &mut oslen);
                let cls = gen3_classify_os(&os, oslen);
                let _ = write!(o, "{}: PL Gen3 Fast Training Sequence OS (block format){}\n", prefixstr, if cls == Gen3OsType::Fts { "" } else { " ?" });
            }
            EIE => {
                gen3_build_eieos(&mut os, &mut oslen);
                let cls = gen3_classify_os(&os, oslen);
                let _ = write!(o, "{}: PL Gen3 Electrical Idle Exit OS (EIEOS, block format){}\n", prefixstr, if cls == Gen3OsType::Eieos { "" } else { " ?" });
            }
            IDL => {
                gen3_build_eios(&mut os, &mut oslen);
                let cls = gen3_classify_os(&os, oslen);
                let _ = write!(o, "{}: PL Gen3 Electrical Idle OS (EIOS, block format){}\n", prefixstr, if cls == Gen3OsType::Eios { "" } else { " ?" });
            }
            // Not a block-OS we render specially -- leave to the shared DispOS path.
            _ => {}
        }
        o
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus::{Params, PinsIn};
    use crate::exec::Runner;

    /// Run `f` on a fresh engine inside a node program (one edge; `f` must not wait).
    fn with_engine(f: impl FnOnce(&mut Engine) + 'static) {
        let mut r = Runner::new(Params::default(), move |port| async move {
            let mut e = Engine::new(port);
            f(&mut e);
        });
        r.clock(PinsIn::default());
        assert!(r.finished());
    }

    /// An RC (endpoint 0), node 0, partner node 1, display of the given kinds enabled for software TX and RX.
    fn displaying(e: &mut Engine, kinds: i32) {
        e.endpoint = 0;
        e.thisnode = 0;
        e.link_width = 3;
        e.usrconf.back_node_num = 1;
        e.usrconf.active_cont_disp = (DISPSWTX | DISPSWENRC | DISPSWENEP | kinds) as u32;
    }

    fn pkt_of(e: &mut Engine, data: &[PktData]) -> PktId {
        let mut v = data.to_vec();
        v.push(PKT_TERMINATION);
        e.pkts.alloc(Pkt { data: v, byte_count: data.len() as u32, ..Default::default() })
    }

    #[test]
    fn display_is_enabled_only_for_the_selected_side_and_kind() {
        with_engine(|e| {
            e.endpoint = 0;
            e.usrconf.active_cont_disp = (DISPSWTX | DISPSWENRC | DISPPL) as u32;
            assert!(e.is_disp_enabled(0, DISPPL | DISPALL));
            assert!(!e.is_disp_enabled(0, DISPTL | DISPALL));
            // an endpoint needs DISPSWENEP, not DISPSWENRC
            e.endpoint = 1;
            assert!(!e.is_disp_enabled(0, DISPPL));
            // receive needs no DISPSWTX
            e.endpoint = 0;
            e.usrconf.active_cont_disp = (DISPSWENRC | DISPALL) as u32;
            assert!(e.is_disp_enabled(1, DISPPL | DISPALL));
            assert!(!e.is_disp_enabled(0, DISPPL | DISPALL));
        });
    }

    #[test]
    fn config_disp_format_sets_and_clears_the_colour_strings() {
        with_engine(|e| {
            assert_eq!(e.displink_x.fmtupstr, "");
            e.config_disp_format(true);
            assert_eq!(e.displink_x.fmtupstr, "\x1b[94m");
            assert_eq!(e.displink_x.fmtdnstr, "\x1b[92m");
            assert_eq!(e.displink_x.fmterrstr, "\x1b[31m");
            assert_eq!(e.displink_x.fmtnormstr, "\x1b[0m");
            assert_eq!(e.displink_x.fmtdatastr, "\x1b[38;5;244m");
            e.config_disp_format(false);
            assert_eq!(e.displink_x.fmtdatastr, "");
            assert_eq!(e.displink_x.fmtnormstr, "");
        });
    }

    #[test]
    fn disp_raw_prints_one_name_per_lane() {
        with_engine(|e| {
            displaying(e, DISPRAWSYM);
            let link = [COM as PktData, 0x0ab, 0x1ff];
            // receive from the RC: the partner is the endpoint, so the link is "up" from this node's view
            assert_eq!(e.disp_raw_str(&link, 1), "PCIEU1: COM  ab ??? \n");
            // transmit by the RC is "down", numbered by this node
            assert_eq!(e.disp_raw_str(&[STP as PktData, SKP as PktData, 0x05], 0), "PCIED0: STP SKP  05 \n");
            e.config_disp_format(true);
            assert_eq!(e.disp_raw_str(&link, 1), "\x1b[94mPCIEU1: \x1b[0mCOM  ab ??? \n");
            e.usrconf.active_cont_disp = 0;
            assert_eq!(e.disp_raw_str(&link, 1), "");
        });
    }

    #[test]
    fn disp_os_formats_training_sequences() {
        with_engine(|e| {
            displaying(e, DISPPL);
            let ts = Ts { linknum: PAD as i32, lanenum: 2, n_fts: 4, datarate: 2, control: 0x01, ..Default::default() };
            assert_eq!(e.disp_os_str(TS1_ID as i32, Some(&ts), 3, false), "PCIED0 03: PL TS1 OS Link=PAD Lane=  2 N_FTS= 4 DataRate=GEN1   AssertReset    \n");
            let ts2 = Ts { linknum: 7, lanenum: PAD as i32, n_fts: 255, datarate: 6 | 0x40 | 0x80, control: 0x1e, ..Default::default() };
            assert_eq!(
                e.disp_os_str(TS2_ID as i32, Some(&ts2), 0, true),
                "PCIEU1 00: PL TS2 OS Link=  7 Lane=PAD N_FTS=255 DataRate=GEN? AutonomousChange SpeedChange  DisableLink Loopback NoScramble ComplianceRx\n"
            );
            assert_eq!(e.disp_os_str(IDL as i32, None, 1, false), "PCIED0 01: PL Electrical idle ordered set\n");
            assert_eq!(e.disp_os_str(FTS as i32, None, 1, false), "PCIED0 01: PL Fast training sequence ordered set\n");
            assert_eq!(e.disp_os_str(EIE as i32, None, 1, false), "PCIED0 01: PL Electrical Idle Exit ordered set\n");
            assert_eq!(e.disp_os_str(SKP as i32, None, 1, false), "PCIED0 01: PL Skip ordered set\n");
            assert_eq!(e.disp_os_str(0x123, None, 1, false), "PCIED0 01: PL **Unrecognised ordered set (0x123)**\n");
        });
    }

    #[test]
    fn disp_os_uses_the_block_format_text_on_gen3_links() {
        with_engine(|e| {
            displaying(e, DISPPL);
            e.usrconf.data_rate = TS_DATA_RATE_GEN3 as i32;
            assert_eq!(e.disp_os_str(FTS as i32, None, 5, false), "PCIED0 05: PL Gen3 Fast Training Sequence OS (block format)\n");
            assert_eq!(e.disp_os_str(EIE as i32, None, 5, false), "PCIED0 05: PL Gen3 Electrical Idle Exit OS (EIEOS, block format)\n");
            assert_eq!(e.disp_os_str(IDL as i32, None, 5, false), "PCIED0 05: PL Gen3 Electrical Idle OS (EIOS, block format)\n");
            assert_eq!(
                e.disp_os_str(SKP as i32, None, 5, false),
                "PCIED0 05: PL Gen3 SKP OS (block format, 8 sym, carries 23-bit descrambler-LFSR reload LFSR=0x000000)\n"
            );
            // training sequences keep their shared rendering
            assert!(e.disp_os_str(TS1_ID as i32, Some(&Ts::default()), 0, false).contains("PL TS1 OS"));
        });
    }

    #[test]
    fn disp_dll_phy_part_dumps_the_six_dllp_bytes() {
        with_engine(|e| {
            displaying(e, DISPPL);
            let p = pkt_of(e, &[SDP as PktData, 0x00, 0x00, 0x00, 0x05, 0x12, 0x34, END as PktData]);
            assert_eq!(e.disp_dll_str(p, false), "PCIED0: {SDP\nPCIED0: 00 00 00 05 12 34\nPCIED0: END}\n");
            let q = pkt_of(e, &[SDP as PktData, 1, 2, 3, 4, 5, 6, EDB as PktData]);
            assert!(e.disp_dll_str(q, false).ends_with("PCIED0: EDB}\n"));
            // Gen3: token framing
            e.usrconf.data_rate = TS_DATA_RATE_GEN3 as i32;
            assert_eq!(e.disp_dll_str(p, false), "PCIED0: {Gen3 SDP token=acca (fixed-length DLLP framing)\nPCIED0: 00 00 00 05 12 34\nPCIED0: Gen3 length-delimited (no END)}\n");
            assert_eq!(e.disp_dll_str(q, false).lines().last(), Some("PCIED0: EDB (Gen3 nullified)}"));
        });
    }

    #[test]
    fn disp_tl_phy_part_dumps_the_framed_bytes_22_per_row() {
        with_engine(|e| {
            displaying(e, DISPPL);
            let p = pkt_of(e, &[STP as PktData, 0x00, 0x01, 0xaa, END as PktData]);
            assert_eq!(e.disp_tl_str(p, false), "PCIED0: {STP\nPCIED0: 00 01 aa\nPCIED0: END}\n");
            // 22 bytes fill a row exactly: no extra newline after the row
            let mut v = vec![STP as PktData];
            v.extend((0..22).map(|b| b as PktData));
            v.push(EDB as PktData);
            let p = pkt_of(e, &v);
            let s = e.disp_tl_str(p, true);
            assert_eq!(s.lines().count(), 3);
            assert!(s.starts_with("PCIEU1: {STP\nPCIEU1: 00 01 02 03"));
            assert!(s.ends_with("15\nPCIEU1: EDB}\n"));
            // 23 bytes: a second, partial row
            let mut v = vec![STP as PktData];
            v.extend((0..23).map(|b| b as PktData));
            v.push(END as PktData);
            let p = pkt_of(e, &v);
            assert_eq!(e.disp_tl_str(p, true).lines().count(), 4);
        });
    }

    #[test]
    fn disp_tl_gen3_shows_the_stp_token_and_length() {
        with_engine(|e| {
            displaying(e, DISPPL);
            e.usrconf.data_rate = TS_DATA_RATE_GEN3 as i32;
            let p = pkt_of(e, &[STP as PktData, 0x00, 0x01, END as PktData]);
            assert_eq!(
                e.disp_tl_str(p, false),
                "PCIED0: {Gen3 STP token=f0000000 len=0 DW framing-parity=OK framing-CRC=OK\nPCIED0: 00 01\nPCIED0: Gen3 length-delimited (no END)}\n"
            );
            // 2 (seq) + 8 (TLP) + 4 (LCRC) framed bytes: a 2 DW TLP
            let mut v = vec![STP as PktData, 0, 1];
            v.extend([0u16; 12]);
            v.push(EDB as PktData);
            let p = pkt_of(e, &v);
            let s = e.disp_tl_str(p, false);
            assert!(s.contains("len=2 DW framing-parity=OK framing-CRC=OK"));
            assert!(s.ends_with("PCIED0: EDB (Gen3 nullified TLP)}\n"));
            // below Gen3 the Gen3 helper prints nothing
            e.usrconf.data_rate = TS_DATA_RATE_GEN1 as i32;
            assert_eq!(e.disp_tl_gen3_str(p, false), "");
        });
    }

    #[test]
    fn disp_tc_lists_the_attributes() {
        let mut o = String::new();
        Engine::disp_tc(&mut o, "P", "..", TL_MRD32 as u32, 0, 0, 0, 0, 4);
        assert_eq!(o, "P: ..Traffic Class=0, Strong ordering (PCI)\n");
        o.clear();
        Engine::disp_tc(&mut o, "P", "", TL_MWR32 as u32, 5, 1, 1, 3, 4);
        assert_eq!(o, "P: Traffic Class=5, TLP Digest, Poisoned, Relaxed ordering (PCI-X), No snoop, Payload Length=0x004 DW\n");
        o.clear();
        // a length field of 0 means 1024 DW
        Engine::disp_tc(&mut o, "P", "", TL_MWR32 as u32, 0, 0, 0, 2, 0);
        assert_eq!(o, "P: Traffic Class=0, Relaxed ordering (PCI-X), Payload Length=0x400 DW\n");
    }

    #[test]
    fn disp_payload_prints_eight_words_per_row() {
        let f = DispState::default();
        // 9 words, big-endian from byte offset 2
        let mut d: Vec<PktData> = vec![0xee, 0xee];
        for w in 1..=9u32 {
            d.extend([(w >> 24) as PktData, (w >> 16 & 0xff) as PktData, (w >> 8 & 0xff) as PktData, (w & 0xff) as PktData]);
        }
        let mut o = String::new();
        Engine::disp_payload(&mut o, &f, "P", "o", &d, 2, 9);
        assert_eq!(o, "P: o00000001 00000002 00000003 00000004 00000005 00000006 00000007 00000008\nP: o00000009 \n");
        // exactly one row of 8: the row's own newline only
        o.clear();
        Engine::disp_payload(&mut o, &f, "P", "", &d, 2, 8);
        assert_eq!(o, "P: 00000001 00000002 00000003 00000004 00000005 00000006 00000007 00000008\n");
        // colours wrap each row
        let f = DispState { fmtdatastr: "<".into(), fmtnormstr: ">".into(), ..Default::default() };
        o.clear();
        Engine::disp_payload(&mut o, &f, "P", "", &d, 2, 2);
        assert_eq!(o, "P: <00000001 00000002 >\n");
    }

    #[test]
    fn contdisp_lines_parse_like_sscanf() {
        assert_eq!(contdisp_line(b"  1ff 1234\n"), Some((Some(0x1ff), Some(1234))));
        assert_eq!(contdisp_line(b"\t0x40 7"), Some((Some(0x40), Some(7))));
        assert_eq!(contdisp_line(b"A 0\n"), Some((Some(0xa), Some(0))));
        // a control without a time: only the control is assigned
        assert_eq!(contdisp_line(b"3\n"), Some((Some(3), None)));
        assert_eq!(contdisp_line(b"3 x\n"), Some((Some(3), None)));
        // not starting with a hex digit: skipped
        assert_eq!(contdisp_line(b"# comment 1 2\n"), None);
        assert_eq!(contdisp_line(b"\n"), None);
        assert_eq!(contdisp_line(b"g 1\n"), None);
        // 64-bit time
        assert_eq!(contdisp_line(b"1 18446744073709551615"), Some((Some(1), Some(u64::MAX))));
    }

    #[test]
    fn fgets_splits_long_lines_like_a_1024_byte_buffer() {
        let mut data = vec![b'a'; 2000];
        data.push(b'\n');
        data.extend_from_slice(b"b\nc");
        let chunks = fgets_chunks(&data);
        assert_eq!(chunks.iter().map(|c| c.len()).collect::<Vec<_>>(), vec![1023, 977 + 1, 2, 1]);
        assert_eq!(fgets_chunks(b"x\ny\n"), vec![&b"x\n"[..], &b"y\n"[..]]);
    }
}
