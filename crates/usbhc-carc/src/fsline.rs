// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `FsLine`: the device end of a full-speed D+ / D- line as a Carcilator foreign module. It samples the pins of a host controller's PHY on every PHY clock, rebuilds the
//! packets the host drives (NRZI edges to bytes with `usb::line::decode`), hands them to the packet-level `usb::device::Device` (a bulk-loopback function) and drives its
//! answer back onto the line (`usb::line::encode`); a bus reset (SE0 for more than 2.5 us) resets the device, an idle line shows the device's pull-up (J). Defined here:
//! the PHY clock counts as 48 MHz (20833 ps a cycle, four per bit) whatever its simulation frequency, and the device answers one bit time after the packet's EOP.
//!
//! Ports: input `clk` (the PHY clock), `dp_w`, `dp_we`, `dm_w`, `dm_we` (the host's output values and output enables); outputs `dp_r`, `dm_r` (the resolved line).

use carcilator_rt::foreign::{Foreign, Init, Io};
use usb::device::Device;
use usb::line::{Edge, Line, Speed, Src, TxOpts, decode, encode};
use usb::pkt::parse;

const CYC_PS: u64 = 20_833;
const BIT_PS: u64 = 83_333;
/// Defined here: 5000 PHY cycles (about 100 us at 48 MHz) after the start the device is plugged in.
const ATTACH_CYCLES: u64 = 5000;

pub struct FsLine {
    dp_w: usize,
    dp_we: usize,
    dm_w: usize,
    dm_we: usize,
    dp_r: usize,
    dm_r: usize,
    dev: Device,
    cyc: u64,
    /// The host's driven state last cycle (None: not driven).
    last: Option<Line>,
    edges: Vec<Edge>,
    in_pkt: bool,
    se0_cycles: u64,
    reset_done: bool,
    /// The device's answer on the line: edges with absolute times and the time it ends.
    wave: Option<(Vec<Edge>, u64)>,
    /// A packet received that waits for its turnaround before the answer starts: (bytes of the answer, start time).
    answer: Option<(Vec<u8>, u64)>,
    /// How many packets and answers: printed at the end of a run for the logs.
    pub packets: u64,
    pub answers: u64,
    trace: bool,
}

fn line_of(w: bool, we: bool, w2: bool, we2: bool) -> Option<Line> {
    if !we && !we2 {
        return None;
    }
    Some(match (we.then_some(w).unwrap_or(false), we2.then_some(w2).unwrap_or(false)) {
        (true, false) => Line::J,
        (false, true) => Line::K,
        _ => Line::Se0,
    })
}

impl Foreign for FsLine {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let i = |n: &str| init.input_index(n).unwrap_or_else(|| panic!("usbhc-carc: instance {} has no input port `{n}`", init.instance));
        let o = |n: &str| init.output_index(n).unwrap_or_else(|| panic!("usbhc-carc: instance {} has no output port `{n}`", init.instance));
        FsLine {
            dp_w: i("dp_w"),
            dp_we: i("dp_we"),
            dm_w: i("dm_w"),
            dm_we: i("dm_we"),
            dp_r: o("dp_r"),
            dm_r: o("dm_r"),
            dev: Device::bulk_loopback(false),
            cyc: 0,
            last: None,
            edges: Vec::new(),
            in_pkt: false,
            se0_cycles: 0,
            reset_done: false,
            wave: None,
            answer: None,
            packets: 0,
            answers: 0,
            trace: init.test_plusarg("USBHC_LINETRACE"),
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.dp_r, 1);
        io.set_output(self.dm_r, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        self.cyc += 1;
        if self.trace && (self.cyc == ATTACH_CYCLES || self.cyc % 200_000 == 0) {
            io.print(&format!("FSLINE cyc={} host_we={}{}\n", self.cyc, io.input_u64(self.dp_we), io.input_u64(self.dm_we)));
        }
        let now = self.cyc * CYC_PS;
        let known = |i: usize| !io.input_has_x(i);
        let (dpw, dpe, dmw, dme) = (
            known(self.dp_w) && io.input_u64(self.dp_w) & 1 != 0,
            known(self.dp_we) && io.input_u64(self.dp_we) & 1 != 0,
            known(self.dm_w) && io.input_u64(self.dm_w) & 1 != 0,
            known(self.dm_we) && io.input_u64(self.dm_we) & 1 != 0,
        );
        let host = line_of(dpw, dpe, dmw, dme);
        // bus reset: SE0 for more than 2.5 us (120 cycles)
        if host == Some(Line::Se0) {
            self.se0_cycles += 1;
            if self.se0_cycles > 120 && !self.reset_done {
                self.dev.bus_reset(Speed::Fs);
                self.reset_done = true;
                self.in_pkt = false;
                self.wave = None;
                self.answer = None;
            }
        } else {
            self.se0_cycles = 0;
        }
        if host != Some(Line::Se0) || self.se0_cycles == 0 {
            // a packet's EOP (SE0 of two bit times) is shorter than the reset
        }
        // packet capture
        if let Some(l) = host {
            if self.last != Some(l) {
                if !self.in_pkt && l == Line::K && self.last.is_none_or(|p| p == Line::J) {
                    self.in_pkt = true;
                    self.edges.clear();
                    self.edges.push((now, Line::K));
                } else if self.in_pkt {
                    self.edges.push((now, l));
                }
            }
            if self.in_pkt && l == Line::J && self.last == Some(Line::Se0) {
                // the EOP: SE0 then J
                self.in_pkt = false;
                let rx = decode(Speed::Fs, Src::Host, &self.edges, None);
                self.packets += 1;
                if self.trace {
                    io.print(&format!("FSLINE t={} host packet sync_ok={} stuff={} partial={} bytes={:02x?}\n", self.cyc, rx.sync_ok, rx.stuff_error, rx.partial_byte, rx.bytes));
                }
                if rx.sync_ok && !rx.stuff_error && !rx.partial_byte {
                    let parsed = parse(&rx.bytes);
                    if let Some(r) = self.dev.rx(&parsed) {
                        self.answers += 1;
                        let start = now + (1.0 + r.delay_bits) as u64 * BIT_PS;
                        self.answer = Some((r.pkt.to_bytes_with(r.fault), start));
                    }
                }
                self.reset_done = false;
            }
        } else if self.in_pkt && self.last == Some(Line::Se0) {
            // the host released the line after its EOP's SE0 (a device sees J by its pull-up)
            self.in_pkt = false;
            let mut e = self.edges.clone();
            e.push((now, Line::J));
            let rx = decode(Speed::Fs, Src::Host, &e, None);
            self.packets += 1;
            if self.trace {
                io.print(&format!("FSLINE t={} host packet (released) sync_ok={} stuff={} partial={} bytes={:02x?}\n", self.cyc, rx.sync_ok, rx.stuff_error, rx.partial_byte, rx.bytes));
            }
            if rx.sync_ok && !rx.stuff_error && !rx.partial_byte {
                let parsed = parse(&rx.bytes);
                if let Some(r) = self.dev.rx(&parsed) {
                    self.answers += 1;
                    let start = now + (1.0 + r.delay_bits) as u64 * BIT_PS;
                    self.answer = Some((r.pkt.to_bytes_with(r.fault), start));
                }
            }
        }
        self.last = host;
        // the device's answer
        if let Some((bytes, start)) = &self.answer {
            if now >= *start {
                let w = encode(Speed::Fs, *start, bytes, false, &TxOpts::default());
                let end = w.end + 2 * BIT_PS;
                self.wave = Some((w.edges, end));
                self.answer = None;
            }
        }
        let mut dev_line = None;
        if let Some((edges, end)) = &self.wave {
            if now > *end {
                self.wave = None;
            } else {
                dev_line = edges.iter().rev().find(|(t, _)| *t <= now).map(|&(_, l)| l);
            }
        }
        // the resolved line: the host's drive, else the device's, else the pull-up
        // the device attaches (its pull-up shows J) ATTACH_CYCLES after the start; before that nothing is plugged in and the line floats at SE0
        let seen = host.or(dev_line).unwrap_or(if self.cyc < ATTACH_CYCLES { Line::Se0 } else { Line::J });
        let (dp, dm) = match seen {
            Line::J => (1, 0),
            Line::K => (0, 1),
            _ => (0, 0),
        };
        io.set_output(self.dp_r, dp);
        io.set_output(self.dm_r, dm);
    }
}
