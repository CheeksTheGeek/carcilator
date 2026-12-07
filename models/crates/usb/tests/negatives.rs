// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! One scenario per rule, in a clean form and a defective form: the clean form must raise nothing, the defective form must raise
//! exactly that rule's ID and no other. `scenario` and `utmi_scenario` match every rule variant exhaustively, so a rule without a
//! negative test does not compile.

use periph::Violation;
use usb::checker::CheckerCfg;
use usb::desc::{Descriptors, EpDesc, EpType, Setup, dtype};
use usb::line::{Line, Speed, Src, TxOpts};
use usb::pkt::{Fault, Packet, Pid};
use usb::wire::Wire;
use usb::{Ps, Rule};

const H: Src = Src::Host;
const D: Src = Src::Device;
const MS: Ps = 1_000_000_000;
const US: Ps = 1_000_000;
const ADDR: u8 = 5;

fn cfg(sp: Speed) -> CheckerCfg {
    let mut c = CheckerCfg::new(sp);
    c.dev_addr = ADDR;
    let iso_out = EpDesc { address: 0x03, ty: EpType::Isochronous, max_packet: 64, interval: 1 };
    let iso_in = EpDesc { address: 0x83, ty: EpType::Isochronous, max_packet: 64, interval: 1 };
    let bulk_out = EpDesc { address: 0x01, ty: EpType::Bulk, max_packet: if sp == Speed::Hs { 512 } else { 64 }, interval: 0 };
    let bulk_in = EpDesc { address: 0x81, ..bulk_out };
    let int_out = EpDesc { address: 0x02, ty: EpType::Interrupt, max_packet: 8, interval: 4 };
    c.eps = vec![iso_out, iso_in, bulk_out, bulk_in, int_out];
    c
}

struct T {
    w: Wire,
    hs: bool,
}

impl T {
    fn new(sp: Speed) -> T {
        T { w: Wire::new(cfg(sp)), hs: sp == Speed::Hs }
    }
    /// gap between two host packets / before a response (bit times)
    fn hg(&self) -> f64 {
        if self.hs { 100.0 } else { 4.0 }
    }
    fn rg(&self) -> f64 {
        if self.hs { 24.0 } else { 4.0 }
    }
    /// a gap that outlasts the host's response timeout
    fn slow(&self) -> f64 {
        if self.hs { 900.0 } else { 30.0 }
    }
    fn tok(&mut self, pid: Pid, ep: u8, gap: f64) {
        self.w.send(H, &Packet::token(pid, ADDR, ep), gap);
    }
    fn data(&mut self, src: Src, pid: Pid, d: &[u8], gap: f64) {
        self.w.send(src, &Packet::data(pid, d), gap);
    }
    fn hshake(&mut self, src: Src, h: Pid, gap: f64) {
        self.w.send(src, &Packet::Handshake(h), gap);
    }
    fn out(&mut self, ep: u8, pid: Pid, d: &[u8], h: Option<Pid>) {
        self.tok(Pid::Out, ep, self.hg());
        self.data(H, pid, d, self.hg());
        if let Some(h) = h {
            self.hshake(D, h, self.rg());
        }
    }
    fn inn(&mut self, ep: u8, pid: Pid, d: &[u8], ack: bool) {
        self.tok(Pid::In, ep, self.hg());
        self.data(D, pid, d, self.rg());
        if ack {
            self.hshake(H, Pid::Ack, self.rg());
        }
    }
    fn setup(&mut self, s: Setup, pid: Pid, h: Pid) {
        self.tok(Pid::Setup, 0, self.hg());
        self.data(H, pid, &s.bytes(), self.hg());
        self.hshake(D, h, self.rg());
    }
    /// A control read: SETUP, IN packets of `mps` bytes, zero-length OUT status.
    fn ctl_read(&mut self, s: Setup, resp: &[u8], mps: usize) {
        self.setup(s, Pid::Data0, Pid::Ack);
        let mut bit = true;
        let mut chunks: Vec<&[u8]> = resp.chunks(mps).collect();
        if resp.len().is_multiple_of(mps) {
            chunks.push(&[]);
        }
        for c in chunks {
            self.inn(0, if bit { Pid::Data1 } else { Pid::Data0 }, c, true);
            bit = !bit;
        }
        self.out(0, Pid::Data1, &[], Some(Pid::Ack));
    }
    fn finish(mut self) -> Wire {
        let t = self.w.t + 1_000_000;
        self.w.chk.finish(t + 10 * MS);
        self.w
    }
}

/// A full or high-speed reset with optional chirps. Times in ps from the start of reset.
struct Reset {
    dev_chirp: Option<(Ps, Ps)>,
    host_first_delay: Ps,
    host_width: Ps,
    /// time the host chirps end before the end of reset
    end_margin: Ps,
    total: Ps,
}

impl Reset {
    fn good() -> Reset {
        Reset { dev_chirp: Some((120 * US, 1500 * US)), host_first_delay: 50 * US, host_width: 50 * US, end_margin: 250 * US, total: 10 * MS }
    }
}

fn do_reset(w: &mut Wire, r: &Reset) {
    let t0 = w.t;
    w.edge(H, Line::Se0);
    if let Some((start, len)) = r.dev_chirp {
        w.t = t0 + start;
        w.edge(D, Line::K);
        w.t += len;
        w.edge(H, Line::Se0);
        w.t += r.host_first_delay;
        let stop = t0 + r.total - r.end_margin;
        let mut st = Line::K;
        while w.t + r.host_width <= stop {
            w.edge(H, st);
            w.t += r.host_width;
            st = if st == Line::K { Line::J } else { Line::K };
        }
        w.edge(H, Line::Se0);
    }
    w.t = t0 + r.total;
    let idle = w.idle_state();
    w.edge(H, idle);
    w.last_end = w.t;
}

fn resume(w: &mut Wire, src: Src, dur: Ps, fs_eop: bool) {
    w.edge(src, Line::K);
    w.t += dur;
    if fs_eop {
        w.edge(src, Line::Se0);
        w.t += w.speed.bits_ps(2);
    }
    w.edge(src, Line::J);
    w.last_end = w.t;
}

fn sof_pair(w: &mut Wire, f2: u16, interval: Ps) {
    let (s, _) = w.send_at(H, &Packet::Sof { frame: 5 }, 100 * US);
    w.send_at(H, &Packet::Sof { frame: f2 }, s + interval);
}

fn scenario(rule: Rule, bad: bool) -> Wire {
    use Rule::*;
    let mut t = T::new(Speed::Fs);
    match rule {
        PidCheck => {
            let f = if bad { Fault::BadPidCheck } else { Fault::None };
            t.w.send_fault(H, &Packet::Sof { frame: 3 }, 100.0, f);
        }
        PidSpeed => {
            let p = if bad { Pid::Data2 } else { Pid::Data1 };
            t.w.send(H, &Packet::data(p, &[1]), 100.0);
        }
        TokenFromDevice => {
            let src = if bad { D } else { H };
            t.w.send(src, &Packet::Sof { frame: 3 }, 100.0);
        }
        HostNakStall => {
            let src = if bad { H } else { D };
            t.w.send(src, &Packet::Handshake(Pid::Nak), 100.0);
        }
        TokenLength => {
            let f = if bad { Fault::ExtraByte } else { Fault::None };
            t.w.send_fault(H, &Packet::token(Pid::Out, 9, 1), 100.0, f);
        }
        Crc5 => {
            let f = if bad { Fault::BadCrc } else { Fault::None };
            t.w.send_fault(H, &Packet::token(Pid::Out, 9, 1), 100.0, f);
        }
        HandshakeLength => {
            let f = if bad { Fault::ExtraByte } else { Fault::None };
            t.w.send_fault(D, &Packet::Handshake(Pid::Ack), 100.0, f);
        }
        DataLength => {
            if bad {
                t.w.send_bytes(H, &[Pid::Data0.byte(), 0x12], 100.0, &TxOpts::default(), "short data");
            } else {
                t.w.send(H, &Packet::data(Pid::Data0, &[]), 100.0);
            }
        }
        Crc16 => {
            let f = if bad { Fault::BadCrc } else { Fault::None };
            t.w.send_fault(H, &Packet::data(Pid::Data0, &[1, 2, 3]), 100.0, f);
        }
        MaxPayload => {
            let n = if bad { 1024 } else { 1023 };
            t.w.send(H, &Packet::data(Pid::Data0, &vec![0x5A; n]), 100.0);
        }
        PreambleMissing => {
            let mut c = cfg(Speed::Ls);
            c.ls_via_hub = true;
            t.w = Wire::new(c);
            if !bad {
                t.w.set_speed(Speed::Fs);
                t.w.send(H, &Packet::Handshake(Pid::Pre), 100.0);
                t.w.set_speed(Speed::Ls);
                t.w.send(H, &Packet::token(Pid::Out, ADDR, 1), 1.0);
            } else {
                t.w.send(H, &Packet::token(Pid::Out, ADDR, 1), 100.0);
            }
        }
        PreambleGap => {
            let mut c = cfg(Speed::Fs);
            c.ls_via_hub = true;
            t.w = Wire::new(c);
            t.w.send(H, &Packet::Handshake(Pid::Pre), 100.0);
            t.w.set_speed(Speed::Ls);
            t.w.send(H, &Packet::token(Pid::Out, ADDR, 1), if bad { 0.2 } else { 1.0 });
        }
        SofNumber => sof_pair(&mut t.w, if bad { 7 } else { 6 }, MS),
        // ---- X
        MissingHandshake => {
            t.out(1, Pid::Data0, &[1, 2], if bad { None } else { Some(Pid::Ack) });
            t.w.send(H, &Packet::Sof { frame: 1 }, t.slow());
        }
        MissingData => {
            t.tok(Pid::In, 1, 100.0);
            if !bad {
                t.hshake(D, Pid::Nak, 4.0);
            }
            t.w.send(H, &Packet::Sof { frame: 1 }, t.slow());
        }
        HostNoAck => {
            t.inn(1, Pid::Data0, &[7], !bad);
            t.w.send(H, &Packet::Sof { frame: 1 }, t.slow());
        }
        DataToggle => {
            t.out(1, Pid::Data0, &[1], Some(Pid::Ack));
            t.out(1, if bad { Pid::Data0 } else { Pid::Data1 }, &[2], Some(Pid::Ack));
        }
        IsoHandshake => {
            t.out(3, Pid::Data0, &[1], if bad { Some(Pid::Ack) } else { None });
            t.w.send(H, &Packet::Sof { frame: 1 }, 30.0);
        }
        IsoPid => {
            t.out(3, if bad { Pid::Data1 } else { Pid::Data0 }, &[1], None);
            t.w.send(H, &Packet::Sof { frame: 1 }, 30.0);
        }
        SetupData => {
            t.setup(Setup::set_configuration(1), if bad { Pid::Data1 } else { Pid::Data0 }, Pid::Ack);
        }
        SetupHandshake => {
            t.setup(Setup::set_configuration(1), Pid::Data0, if bad { Pid::Nak } else { Pid::Ack });
        }
        HandshakeKind => {
            t.tok(Pid::In, 1, 100.0);
            t.hshake(D, if bad { Pid::Ack } else { Pid::Nak }, 4.0);
        }
        StatusStage => {
            t.setup(Setup::set_configuration(1), Pid::Data0, Pid::Ack);
            let d: &[u8] = if bad { &[0] } else { &[] };
            t.inn(0, Pid::Data1, d, true);
        }
        NakRate => {
            // a high-speed bulk OUT endpoint with bInterval 4 NAKs at most once per 4 microframes
            let mut c = cfg(Speed::Hs);
            c.eps[2].interval = 4;
            t = T { w: Wire::new(c), hs: true };
            let second = if bad { 3 } else { 4 };
            for uf in 0..=4u64 {
                t.w.send_at(H, &Packet::Sof { frame: 1 }, 100 * US + uf * 125 * US);
                if uf == 0 || uf == second {
                    t.out(1, Pid::Data0, &[1], Some(Pid::Nak));
                }
            }
        }
        ZlpTermination => {
            // a 128-byte transfer of 64-byte packets: ended by a zero-length packet, or not ended at all
            let mut pkts = vec![64, 64];
            if !bad {
                pkts.push(0);
            }
            let log = [usb::xfer::XferRec { ep: 1, dir_in: false, mps: 64, pkts, delimited: false, t: 1_000 }];
            t.out(1, Pid::Data0, &[1], Some(Pid::Ack));
            t.w.chk.extend_violations(usb::xfer::check(&log));
        }
        // ---- D
        DeviceDescriptor => {
            let mut d = Descriptors::bulk_loopback(64, false).device();
            if bad {
                d[7] = 9;
            }
            t.ctl_read(Setup::get_descriptor(dtype::DEVICE, 0, 18), &d, 8);
        }
        ConfigTotalLength => {
            let mut c = Descriptors::bulk_loopback(64, false).configuration();
            if bad {
                c[2] += 1;
            }
            t.ctl_read(Setup::get_descriptor(dtype::CONFIGURATION, 0, 255), &c, 8);
        }
        EndpointDescriptor => {
            let mut c = Descriptors::bulk_loopback(64, false).configuration();
            if bad {
                c[9 + 9 + 2] = 0x51;
            }
            t.ctl_read(Setup::get_descriptor(dtype::CONFIGURATION, 0, 255), &c, 8);
        }
        GetDescriptorLength => {
            let d = Descriptors::bulk_loopback(64, false).device();
            let n = if bad { 12 } else { 8 };
            t.ctl_read(Setup::get_descriptor(dtype::DEVICE, 0, 8), &d[..n], 64);
        }
        SetAddressStatus => {
            t.setup(Setup::new(0, 5, if bad { 200 } else { 7 }, 0, 0), Pid::Data0, Pid::Ack);
        }
        SetInterfaceRequest => {
            t.setup(Setup::new(if bad { 0x00 } else { 0x01 }, 11, 1, 0, 0), Pid::Data0, Pid::Ack);
        }
        BcdUsb => {
            let mut d = Descriptors::bulk_loopback(64, false).device();
            if bad {
                d[2] = 0x1A; // bcdUSB 011AH: not BCD
                d[3] = 0x01;
            }
            t.ctl_read(Setup::get_descriptor(dtype::DEVICE, 0, 18), &d, 8);
        }
        IadDescriptor => {
            let mut c = Descriptors::bulk_loopback(64, false).configuration();
            let iad = [8, 0x0B, 0, if bad { 0 } else { 2 }, 0xEF, 2, 1, 0];
            c.splice(9..9, iad);
            c[2] = c.len() as u8;
            t.ctl_read(Setup::get_descriptor(dtype::CONFIGURATION, 0, 255), &c, 8);
        }
        StringDescriptor => {
            let d: &[u8] = if bad { &[4, 3, 0x00, 0xD8] } else { &[6, 3, b'U', 0, b'S', 0] };
            t.ctl_read(Setup::get_descriptor(dtype::STRING, 1, 255), d, 8);
        }
        // ---- L
        Sync => {
            let o = TxOpts { bad_sync: bad, ..Default::default() };
            t.w.send_opts(H, &Packet::Sof { frame: 3 }, 100.0, &o);
        }
        DataRate => {
            let o = TxOpts { rate_ppm: if bad { 30_000 } else { 0 }, ..Default::default() };
            t.w.send_opts(H, &Packet::data(Pid::Data0, &[1, 2, 3, 4]), 100.0, &o);
        }
        BitStuff => {
            let o = TxOpts { skip_stuff: bad, ..Default::default() };
            t.w.send_opts(H, &Packet::data(Pid::Data0, &[0xFF]), 100.0, &o);
        }
        FsEop => {
            let o = TxOpts { se0_bits: if bad { Some(3) } else { None }, ..Default::default() };
            t.w.send_opts(H, &Packet::Sof { frame: 3 }, 100.0, &o);
        }
        HsEop => {
            t = T::new(Speed::Hs);
            let o = TxOpts { hs_eop_syms: if bad { Some(7) } else { None }, ..Default::default() };
            t.w.send_opts(H, &Packet::token(Pid::Out, 9, 1), 100.0, &o);
        }
        ByteAlign => {
            let o = TxOpts { extra_bit: bad, ..Default::default() };
            t.w.send_opts(H, &Packet::data(Pid::Data0, &[9, 9]), 100.0, &o);
        }
        IpdMin => {
            t.w.send(H, &Packet::Sof { frame: 1 }, 100.0);
            t.w.send(H, &Packet::token(Pid::Out, 9, 1), if bad { 1.0 } else { 3.0 });
        }
        IpdResponse => {
            t.tok(Pid::Out, 1, 100.0);
            t.data(H, Pid::Data0, &[1], 4.0);
            t.hshake(D, Pid::Ack, if bad { 12.0 } else { 4.0 });
        }
        IpdHostPair => {
            t = T::new(Speed::Hs);
            t.tok(Pid::Out, 1, 200.0);
            t.data(H, Pid::Data0, &[1], if bad { 50.0 } else { 100.0 });
            t.hshake(D, Pid::Ack, 24.0);
        }
        SofInterval => sof_pair(&mut t.w, 6, if bad { 900 * US } else { MS }),
        ResetLength => {
            let r = Reset { dev_chirp: None, total: if bad { 5 * MS } else { 10 * MS }, ..Reset::good() };
            do_reset(&mut t.w, &r);
        }
        DeviceChirp => {
            let r = Reset { dev_chirp: Some((120 * US, if bad { 500 * US } else { 1500 * US })), ..Reset::good() };
            do_reset(&mut t.w, &r);
        }
        HostChirpWidth => {
            let r = Reset { host_width: if bad { 30 * US } else { 50 * US }, ..Reset::good() };
            do_reset(&mut t.w, &r);
        }
        HostChirpStart => {
            let r = Reset { host_first_delay: if bad { 200 * US } else { 50 * US }, ..Reset::good() };
            do_reset(&mut t.w, &r);
        }
        HostChirpEnd => {
            let r = Reset { end_margin: if bad { 50 * US } else { 250 * US }, ..Reset::good() };
            do_reset(&mut t.w, &r);
        }
        ResetRecovery => {
            do_reset(&mut t.w, &Reset { dev_chirp: None, ..Reset::good() });
            t.w.t += if bad { MS } else { 10 * MS + 100 * US };
            t.tok(Pid::Out, 1, 0.0);
        }
        ResumeHost => {
            t.w.t = 6 * MS;
            resume(&mut t.w, H, if bad { 5 * MS } else { 20 * MS }, true);
        }
        ResumeDevice => {
            t.w.t = 6 * MS;
            resume(&mut t.w, D, if bad { 20 * MS } else { 5 * MS }, false);
        }
        WakeIdle => {
            t.w.t = if bad { 2 * MS } else { 6 * MS };
            resume(&mut t.w, D, 5 * MS, false);
        }
        ResumeRecovery => {
            t.w.t = 6 * MS;
            resume(&mut t.w, H, 20 * MS, true);
            t.w.t += if bad { 2 * MS } else { 10 * MS + 100 * US };
            t.tok(Pid::Out, 1, 0.0);
        }
        HostGaveUp => {
            t.tok(Pid::In, 1, 100.0);
            if !bad {
                t.hshake(D, Pid::Nak, 4.0);
            }
            t.w.send(H, &Packet::Sof { frame: 1 }, 10.0);
        }
    }
    t.finish()
}

fn rules_of(w: &Wire) -> Vec<Rule> {
    w.chk.rules()
}

fn fmt(v: &[Violation<Rule>]) -> String {
    v.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(" | ")
}

#[test]
fn every_rule_has_a_clean_twin_and_a_negative() {
    let mut n = 0;
    for &r in Rule::ALL {
        let clean = scenario(r, false);
        assert!(clean.chk.violations().is_empty(), "{}: the clean twin raised {}", r.id(), fmt(clean.chk.violations()));
        let bad = scenario(r, true);
        assert_eq!(rules_of(&bad), vec![r], "{}: the defective run raised {}", r.id(), fmt(bad.chk.violations()));
        n += 1;
    }
    eprintln!("negatives: {n} rules, each caught by its own ID alone");
}

#[test]
fn a_lost_ack_retry_is_not_a_toggle_error() {
    // 8.6.4: the device accepted the data but its ACK was corrupted: the host resends the same PID and the device ACKs it.
    // The only violation is the corrupted ACK itself (USB-P1); USB-X4 must not fire.
    let mut t = T::new(Speed::Fs);
    t.tok(Pid::Out, 1, 100.0);
    t.data(H, Pid::Data0, &[1, 2, 3], 4.0);
    t.w.send_fault(D, &Packet::Handshake(Pid::Ack), 4.0, Fault::BadPidCheck);
    t.out(1, Pid::Data0, &[1, 2, 3], Some(Pid::Ack));
    t.out(1, Pid::Data1, &[4], Some(Pid::Ack));
    let w = t.finish();
    assert_eq!(rules_of(&w), vec![Rule::PidCheck], "{}", fmt(w.chk.violations()));
    // and a NAKed packet is retried with the same PID without complaint
    let mut t = T::new(Speed::Fs);
    t.out(1, Pid::Data0, &[1], Some(Pid::Nak));
    t.out(1, Pid::Data0, &[1], Some(Pid::Ack));
    t.out(1, Pid::Data1, &[2], Some(Pid::Ack));
    let w = t.finish();
    assert!(w.chk.violations().is_empty(), "{}", fmt(w.chk.violations()));
}

#[test]
fn a_turnaround_inside_the_timeout_is_late_not_missing() {
    // a response 12 FS bit times after the packet (limit 7.5, timeout 16..18): USB-L8, and neither X1 nor L21
    let w = scenario(Rule::IpdResponse, true);
    assert_eq!(rules_of(&w), vec![Rule::IpdResponse]);
}

#[test]
fn nyet_belongs_to_high_speed_bulk_and_control_endpoints_only() {
    // 8.5.1, 8.5.2: NYET after OUT data on a bulk or control endpoint; 8.5.4: an interrupt endpoint answers ACK / NAK / STALL
    for (ep, want) in [(1u8, vec![]), (0, vec![]), (2, vec![Rule::HandshakeKind])] {
        let mut t = T::new(Speed::Hs);
        if ep == 0 {
            t.setup(Setup::new(0x40, 0x10, 0, 0, 4), Pid::Data0, Pid::Ack);
        }
        t.out(ep, if ep == 0 { Pid::Data1 } else { Pid::Data0 }, &[1, 2, 3, 4], Some(Pid::Nyet));
        let w = t.finish();
        assert_eq!(w.chk.rules(), want, "endpoint {ep}: {}", fmt(w.chk.violations()));
    }
}

/// Each field of Tables 9-10, 9-13 and 9-14 that the descriptor rules look at, broken one at a time in the 83-byte configuration
/// descriptor of the full-speed function (configuration 0..9, interface alt 0 9..18, endpoints 18..39, interface alt 1 39..48,
/// endpoints 48..83; interrupt endpoint 2 at 32, isochronous OUT 3 at 69).
#[test]
fn descriptor_field_defects_are_d2_or_d3() {
    let good = usb::device::Device::new(Descriptors::bulk_loopback(64, false), false).desc.configuration();
    assert_eq!(good.len(), 83);
    let run = |tweak: &dyn Fn(&mut Vec<u8>)| {
        let mut c = good.clone();
        tweak(&mut c);
        let mut t = T::new(Speed::Fs);
        t.ctl_read(Setup::get_descriptor(dtype::CONFIGURATION, 0, 255), &c, 8);
        t.finish().chk.rules()
    };
    assert_eq!(run(&|_| {}), vec![], "the unmodified descriptor is clean");
    type Tweak = Box<dyn Fn(&mut Vec<u8>)>;
    let cases: [(&str, Rule, Tweak); 9] = [
        ("bmAttributes D7 clear", Rule::ConfigTotalLength, Box::new(|c| c[7] = 0x20)),
        ("bmAttributes D0 set", Rule::ConfigTotalLength, Box::new(|c| c[7] = 0x81)),
        ("interrupt endpoint with bmAttributes bit 2", Rule::EndpointDescriptor, Box::new(|c| c[35] |= 0x04)),
        ("bmAttributes bit 6", Rule::EndpointDescriptor, Box::new(|c| c[35] |= 0x40)),
        ("full-speed interrupt bInterval 0", Rule::EndpointDescriptor, Box::new(|c| c[38] = 0)),
        ("isochronous bInterval 17", Rule::EndpointDescriptor, Box::new(|c| c[75] = 17)),
        ("wMaxPacketSize bits 12..11 at full speed", Rule::EndpointDescriptor, Box::new(|c| c[37] |= 0x08)),
        ("wMaxPacketSize bits 15..13", Rule::EndpointDescriptor, Box::new(|c| c[37] |= 0x20)),
        ("isochronous endpoints with a payload in the default alternate setting", Rule::EndpointDescriptor, Box::new(|c| c[42] = 0)),
    ];
    for (what, want, tweak) in cases {
        assert_eq!(run(&*tweak), vec![want], "{what}");
    }
}

#[test]
fn the_string_bos_and_iad_rules_judge_each_field_alone() {
    // USB-D8: UTF-16LE strings
    let s = |d: &[u8]| {
        let mut t = T::new(Speed::Fs);
        t.ctl_read(Setup::get_descriptor(dtype::STRING, 1, 255), d, 8);
        t.finish().chk.rules()
    };
    assert_eq!(s(&[6, 3, b'U', 0, b'S', 0]), vec![]);
    assert_eq!(s(&[2, 3]), vec![], "an empty string has no code unit to judge");
    assert_eq!(s(&[1]), vec![], "a single byte is no descriptor");
    assert_eq!(s(&[3, 3, 0x41]), vec![Rule::StringDescriptor], "odd bLength");
    assert_eq!(s(&[4, 2, b'U', 0]), vec![Rule::StringDescriptor], "wrong bDescriptorType");
    assert_eq!(s(&[4, 3, 0x00, 0xD8]), vec![Rule::StringDescriptor], "unpaired surrogate");
    // USB-D6: a BOS descriptor of a device that reports bcdUSB 0200H
    let dev = Descriptors::bulk_loopback(64, false).device();
    let bos = |b: &[u8]| {
        let mut t = T::new(Speed::Fs);
        t.ctl_read(Setup::get_descriptor(dtype::DEVICE, 0, 18), &dev, 8);
        t.ctl_read(Setup::get_descriptor(dtype::BOS, 0, 255), b, 8);
        t.finish().chk.rules()
    };
    assert_eq!(bos(&[5, 0x0F, 5, 0, 0]), vec![Rule::BcdUsb]);
    assert_eq!(bos(&[4, 0x0F, 4, 0]), vec![], "less than the 5 bytes of a BOS header is not judged");
    // USB-D7: the interface association descriptor of a device with the class EF / 02 / 01
    let iad = |class: [u8; 3], count: u8, len: u8| {
        let mut d = dev.clone();
        d[4..7].copy_from_slice(&class);
        let mut c = Descriptors::bulk_loopback(64, false).configuration();
        c.splice(9..9, [len, 0x0B, 0, count, 0xEF, 2, 1, 0]);
        c[2] = c.len() as u8;
        let mut t = T::new(Speed::Fs);
        t.ctl_read(Setup::get_descriptor(dtype::DEVICE, 0, 18), &d, 8);
        t.ctl_read(Setup::get_descriptor(dtype::CONFIGURATION, 0, 255), &c, 8);
        t.finish().chk.rules()
    };
    assert_eq!(iad([0xEF, 2, 1], 2, 8), vec![]);
    for class in [[0, 0, 0], [0xEE, 2, 1], [0xF0, 2, 1], [0xEF, 1, 1], [0xEF, 3, 1], [0xEF, 2, 0], [0xEF, 2, 2]] {
        assert_eq!(iad(class, 2, 8), vec![Rule::IadDescriptor], "device class {class:02x?}");
    }
    assert_eq!(iad([0xEF, 2, 1], 0, 8), vec![Rule::IadDescriptor], "bInterfaceCount 0");
}
