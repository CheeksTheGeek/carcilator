// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The pin-level USB 2.0 link of a root port: [`UtmiLink`] is the UTMI PHY and the host side of the bus (`crates/usb`'s `UtmiBench`) as a Carcilator
//! foreign module, with the USB 2.0 protocol checker on the line and the UTMI interface checker on the pins, in front of an RTL device controller
//! (`rtl/usb_ref/usb_dev_utmi.sv`). The host program is not a scripted enumeration: it serves the mailbox (`usbhc::xhci::pinlink`) of the root port the
//! xHCI controller model puts its bus requests into, so the transfers of the xHCI driver session cross the UTMI pins.
//!
//! Ports (names as `usb-carc`'s `UtmiHost`): inputs `clk`, `reset`, `xcvr_select[1:0]`, `term_select`, `suspend_m`, `op_mode[1:0]`, `tx_valid`,
//! `tx_valid_h`, `data_in[15:0]`, `databus16_8`; outputs `data_out[15:0]`, `rx_valid`, `rx_valid_h`, `rx_active`, `rx_error`, `tx_ready`, `line_state[1:0]`.
//! Parameters: `LINK` (the root port number), `HS` (the host runs the chirp handshake), `WIDTH16`. Violations print as `USB VIOLATION [..]` /
//! `UTMI VIOLATION [..]` lines and their rule IDs join the run's `USBHC RULES` line.

use carcilator_rt::foreign::{Foreign, Init, Io};
use usb::checker::CheckerCfg;
use usb::host::{Host as U2Host, HostCfg};
use usb::line::Speed;
use usb::utmi::{PhyCfg, UtmiBench, UtmiIn, UtmiOut, X_CTRL, X_DATA, X_TXVALID, X_TXVALIDH};
use usbhc::xhci::pinlink::{self, Link};

const PRINT_LIMIT: usize = 40;

fn idx_in(init: &Init<'_>, n: &str) -> usize {
    init.input_index(n).unwrap_or_else(|| panic!("usbhc-carc: instance {} has no input port `{n}`", init.instance))
}

fn idx_out(init: &Init<'_>, n: &str) -> usize {
    init.output_index(n).unwrap_or_else(|| panic!("usbhc-carc: instance {} has no output port `{n}`", init.instance))
}

struct Ports {
    reset: usize,
    xcvr: usize,
    term: usize,
    suspend_m: usize,
    opmode: usize,
    tx_valid: usize,
    tx_valid_h: usize,
    data_in: usize,
    width: usize,
    data_out: usize,
    rx_valid: usize,
    rx_valid_h: usize,
    rx_active: usize,
    rx_error: usize,
    tx_ready: usize,
    line_state: usize,
}

/// The UTMI PHY + the host serving a root port's mailbox + checkers.
pub struct UtmiLink {
    bench: UtmiBench,
    p: Ports,
    name: String,
    printed_proto: usize,
    printed_utmi: usize,
    width16: bool,
    out: UtmiOut,
}

impl Foreign for UtmiLink {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let width16 = init.param_int("WIDTH16").unwrap_or(0) != 0;
        let hs = init.param_int("HS").unwrap_or(0) != 0;
        let port = init.param_int("LINK").unwrap_or(1) as u8;
        let link: Link = pinlink::link(port);
        let bench = UtmiBench::new(PhyCfg { width16, ..Default::default() }, CheckerCfg::new(Speed::Fs), move |bus| {
            Box::pin(async move {
                let mut bus = bus;
                // the link needs a moment after reset to settle (defined here: 20 us, as the usb end-to-end program)
                let t = usb::bus::Bus::now(&bus) + 20_000_000;
                usb::bus::Bus::sleep_until(&mut bus, t).await;
                let mut host = U2Host::new(bus, HostCfg { hs_capable: hs, nak_limit: 6, ..HostCfg::default() });
                pinlink::serve_u2(&mut host, &link).await
            })
        });
        UtmiLink {
            bench,
            p: Ports {
                reset: idx_in(init, "reset"),
                xcvr: idx_in(init, "xcvr_select"),
                term: idx_in(init, "term_select"),
                suspend_m: idx_in(init, "suspend_m"),
                opmode: idx_in(init, "op_mode"),
                tx_valid: idx_in(init, "tx_valid"),
                tx_valid_h: idx_in(init, "tx_valid_h"),
                data_in: idx_in(init, "data_in"),
                width: idx_in(init, "databus16_8"),
                data_out: idx_out(init, "data_out"),
                rx_valid: idx_out(init, "rx_valid"),
                rx_valid_h: idx_out(init, "rx_valid_h"),
                rx_active: idx_out(init, "rx_active"),
                rx_error: idx_out(init, "rx_error"),
                tx_ready: idx_out(init, "tx_ready"),
                line_state: idx_out(init, "line_state"),
            },
            name: init.instance.to_string(),
            printed_proto: 0,
            printed_utmi: 0,
            width16,
            out: UtmiOut { tx_ready: true, line_state: 1, ..Default::default() },
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.drive(io);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let p = &self.p;
        let mut x = 0u8;
        if io.input_has_x(p.tx_valid) {
            x |= X_TXVALID;
        }
        if io.input_has_x(p.tx_valid_h) {
            x |= X_TXVALIDH;
        }
        if io.input_has_x(p.data_in) {
            x |= X_DATA;
        }
        if [p.reset, p.xcvr, p.term, p.suspend_m, p.opmode, p.width].iter().any(|&i| io.input_has_x(i)) {
            x |= X_CTRL;
        }
        let reset = io.input_has_x(p.reset) || io.input_u64(p.reset) & 1 != 0;
        let i = UtmiIn {
            reset,
            xcvr: (io.input_u64(p.xcvr) & 3) as u8,
            term: io.input_u64(p.term) & 1 != 0,
            suspend_m: io.input_u64(p.suspend_m) & 1 != 0,
            opmode: (io.input_u64(p.opmode) & 3) as u8,
            tx_valid: io.input_u64(p.tx_valid) & 1 != 0,
            tx_valid_h: io.input_u64(p.tx_valid_h) & 1 != 0,
            data_in: (io.input_u64(p.data_in) & 0xFFFF) as u16,
            width16: io.input_u64(p.width) & 1 != 0,
            x: if reset { 0 } else { x },
        };
        self.out = self.bench.clock(&i);
        self.report(io);
        self.drive(io);
    }
}

impl UtmiLink {
    fn drive(&self, io: &mut Io<'_>) {
        let o = &self.out;
        io.set_output(self.p.data_out, u64::from(o.data_out));
        io.set_output(self.p.rx_valid, u64::from(o.rx_valid));
        io.set_output(self.p.rx_valid_h, u64::from(o.rx_valid_h && self.width16));
        io.set_output(self.p.rx_active, u64::from(o.rx_active));
        io.set_output(self.p.rx_error, u64::from(o.rx_error));
        io.set_output(self.p.tx_ready, u64::from(o.tx_ready));
        io.set_output(self.p.line_state, u64::from(o.line_state));
    }

    fn report(&mut self, io: &mut Io<'_>) {
        let pv = self.bench.protocol_violations();
        while self.printed_proto < pv.len() {
            pinlink::report_rule(pv[self.printed_proto].rule.id());
            if self.printed_proto < PRINT_LIMIT {
                io.print(&format!("USB VIOLATION [{}] {}\n", self.name, pv[self.printed_proto]));
            }
            self.printed_proto += 1;
        }
        let uv = self.bench.utmi_violations();
        while self.printed_utmi < uv.len() {
            pinlink::report_rule(uv[self.printed_utmi].rule.id());
            if self.printed_utmi < PRINT_LIMIT {
                io.print(&format!("UTMI VIOLATION [{}] {}\n", self.name, uv[self.printed_utmi]));
            }
            self.printed_utmi += 1;
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------------------------
// the SuperSpeed link: PIPE PHY + USB 3 host model in front of the RTL device controller
// ---------------------------------------------------------------------------------------------------------------------------------------------------

use usb3::mac::Ux;
use usb3::proto::Job;
use usb3_pipe_carc::Usb3PipeHost;
use usbhc::xhci::backend::{LinkPm, UsbErr};
use usbhc::xhci::pinlink::{Req, Resp};

enum Cur {
    None,
    /// A reset: `job` is true when a Hot Reset job was queued (the link was up already).
    Reset { job: bool },
    Control { inn: bool },
    Out,
    In(Vec<u8>),
    /// A low power state is to be left: `sent` once the exit LFPS (USB 3.2 6.9.2) has been started; done when the link is back in U0.
    Exit { sent: bool },
}

/// The PIPE PHY and the USB 3 host (`usb3-pipe-carc`'s `Usb3PipeHost`, external mode) serving the mailbox of a root port: the xHCI controller's bus requests become
/// the host's jobs (control transfers on the default pipe, bulk OUT data and the bulk IN that has to return it), the link checker and the PIPE checker run on the line
/// and the pins, and their rule IDs join the run's rule line. Ports and parameters as `usb3_pipe_host`, plus `LINK` (the root port number) and `EXT` = 1.
pub struct PipeLink {
    inner: Usb3PipeHost,
    link: Link,
    cur: Cur,
    fifo: Vec<u8>,
    /// The state of a power management entry in flight (1, 2, 3).
    pm_enter: Option<u8>,
    seen: usize,
    up_once: bool,
}

impl Foreign for PipeLink {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        PipeLink { inner: Usb3PipeHost::new(init), link: pinlink::link(init.param_int("LINK").unwrap_or(3) as u8), cur: Cur::None, fifo: Vec::new(), pm_enter: None, seen: 0, up_once: false }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.inner.reset(io);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        self.serve();
        self.inner.eval(io);
        let n = self.inner.violation_count();
        if n != self.seen {
            self.seen = n;
            for id in self.inner.violation_ids() {
                pinlink::report_rule(id);
            }
        }
    }
}

impl PipeLink {
    fn serve(&mut self) {
        let up = self.inner.host_mut().mac.in_u0();
        self.up_once |= up;
        // a request in flight: has it finished?
        match &self.cur {
            Cur::None => {}
            Cur::Reset { job } => {
                let h = self.inner.host_mut();
                if (!*job || h.stats.done) && up {
                    self.link.lock().unwrap().resp = Some(Resp::Speed(Some(4)));
                    self.cur = Cur::None;
                }
                return;
            }
            Cur::Exit { sent } => {
                let sent = *sent;
                let h = self.inner.host_mut();
                if !sent && let Some(ux) = h.mac.ux_state() {
                    // a port stays in U1 for tU1MinResidency before it may send its exit LFPS (the rule U3-P9 of the link checker)
                    if ux == Ux::U1 && h.mac.state_age() < h.mac.cfg.u1_min_residency {
                        return;
                    }
                    // the port that has work leaves the low power state: its exit LFPS, the partner's answer, then Recovery to U0 (USB 3.2 7.2.4.2.7)
                    h.mac.request_exit();
                    self.cur = Cur::Exit { sent: true };
                    return;
                }
                if up {
                    pinlink::note_pm(0);
                    self.link.lock().unwrap().resp = Some(Resp::Unit);
                    self.cur = Cur::None;
                }
                return;
            }
            Cur::Control { .. } | Cur::Out | Cur::In(_) => {
                let h = self.inner.host_mut();
                if !h.stats.done {
                    return;
                }
                let failed = h.stats.failed.clone();
                let got = h.stats.got_descriptor.clone();
                if let (Some(u), None) = (self.pm_enter.take(), &failed) {
                    pinlink::note_pm(u);
                }
                let resp = match (std::mem::replace(&mut self.cur, Cur::None), failed) {
                    (_, Some(f)) => Resp::Err(if f.contains("stall") || f.contains("STALL") { UsbErr::Stall } else { UsbErr::Protocol(f) }),
                    (Cur::Control { inn: true }, None) => Resp::Data(got),
                    (Cur::In(expect), None) => Resp::Data(expect),
                    _ => Resp::Unit,
                };
                self.link.lock().unwrap().resp = Some(resp);
                return;
            }
        }
        let Some(req) = self.link.lock().unwrap().reqs.pop_front() else { return };
        let h = self.inner.host_mut();
        h.stats.done = false;
        h.stats.failed = None;
        match req {
            Req::Reset { warm } => {
                let job = self.up_once;
                if job {
                    h.jobs.push_back(if warm { Job::WarmReset } else { Job::HotReset });
                }
                self.cur = Cur::Reset { job };
            }
            Req::Control { addr, setup, out, .. } => {
                h.addr = addr;
                h.jobs.push_back(Job::Control { setup, out });
                h.stats.got_descriptor.clear();
                self.cur = Cur::Control { inn: setup[0] & 0x80 != 0 };
            }
            Req::Out { addr, data, .. } => {
                h.addr = addr;
                self.fifo.extend_from_slice(&data);
                h.jobs.push_back(Job::BulkOut(data));
                self.cur = Cur::Out;
            }
            Req::In { addr, .. } => {
                if self.fifo.is_empty() {
                    self.link.lock().unwrap().resp = Some(Resp::Err(UsbErr::Nak));
                } else {
                    h.addr = addr;
                    let expect = std::mem::take(&mut self.fifo);
                    h.jobs.push_back(Job::BulkIn { expect: expect.clone() });
                    self.cur = Cur::In(expect);
                }
            }
            Req::Pm(LinkPm::Enter(u)) => {
                // LGO_Ux, LAU and the entry of the state, the way the host program of the USB 3 end-to-end runs does it (`Job::GoUx`); the job ends when the link is in the state
                self.pm_enter = Some(u);
                h.jobs.push_back(Job::GoUx(match u {
                    1 => Ux::U1,
                    2 => Ux::U2,
                    _ => Ux::U3,
                }));
                self.cur = Cur::Out;
            }
            Req::Pm(LinkPm::Exit) => self.cur = Cur::Exit { sent: false },
            Req::ClearToggle(_) | Req::Configure(_) => {}
        }
    }
}
