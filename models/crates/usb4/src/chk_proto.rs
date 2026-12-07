// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Protocol rules of the checker that need to know what a Path carries (PCIe, USB3, DP tunneling, host interface) and the time synchronization rules (Follow-Up packets and the
//! Time Sync Notification Ordered Sets the harness reports). The functions return the rules found; `chk.rs` records them (so that the mutation hook sees them).

use crate::chk::Proto;
use crate::dp;
use crate::mutation::limu;
use crate::nhi;
use crate::net::Dir;
use crate::pcie;
use crate::router::{Ps, US};
use crate::rules::Rule;
use crate::tlp::Tlp;
use crate::tmu::{self, FollowUp, Mode};
use crate::usb3;
use std::collections::BTreeMap;

type Found = Vec<(Rule, String)>;

/// Time Sync Notification Ordered Set kind (7.3.3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TsKind {
    Request,
    Response,
}

/// RespTimeout and SendTimeout (the recommended values of Tables 7-1..7-7, "defined here" as limits).
pub const RESP_TIMEOUT: Ps = US;
pub const SEND_TIMEOUT: Ps = 8 * US;

#[derive(Default)]
struct PcieSt {
    acc: Vec<u8>,
}

#[derive(Default)]
struct Usb3St {
    open: bool,
}

#[derive(Default)]
struct TmuSt {
    mode: Option<Mode>,
    followups: u32,
    req: Option<(Ps, Dir)>,
    follow_deadline: Option<Ps>,
}

#[derive(Default)]
pub struct ProtoChk {
    /// Extended Encapsulation of the PCIe Adapters is enabled (the Connection Manager wrote the bit).
    pub ee: bool,
    pcie: BTreeMap<(usize, Dir, u8), PcieSt>,
    usb3: BTreeMap<(usize, Dir, u8), Usb3St>,
    counts: BTreeMap<(usize, Dir, u8), Vec<u32>>,
    e2e_pairs: BTreeMap<(usize, Dir, u8), u8>,
    e2e_limit: BTreeMap<(usize, Dir, u8), u32>,
    e2e_used: BTreeMap<(usize, Dir, u8), u32>,
    tmu: BTreeMap<usize, TmuSt>,
    itp_last: BTreeMap<(usize, Dir, u8), u64>,
    /// ITP Tunneled Packets seen (statistics).
    pub itps: u64,
}

impl ProtoChk {
    /// The Host Interface Path `data_hop` (direction `data_dir` on `link`) is a Raw Mode ring with E2E flow control whose credit grants arrive as E2E packets of `grant_hop` in the
    /// opposite direction.
    pub fn declare_e2e(&mut self, link: usize, data_dir: Dir, data_hop: u8, grant_hop: u8) {
        self.e2e_pairs.insert((link, data_dir, data_hop), grant_hop);
        self.e2e_limit.remove(&(link, data_dir, data_hop));
        self.e2e_used.insert((link, data_dir, data_hop), 0);
    }

    /// The harness tells the time synchronization mode of a Link (what the Connection Manager configured).
    pub fn tmu_mode(&mut self, link: usize, m: Mode) {
        let s = self.tmu.entry(link).or_default();
        *s = TmuSt { mode: Some(m), ..Default::default() };
    }

    pub fn tmu_off(&mut self, link: usize) {
        self.tmu.remove(&link);
    }

    pub fn tmu_pkt(&mut self, t: Ps, link: usize, dir: Dir, p: &Tlp) -> Found {
        let mut f = vec![];
        match p.pdf {
            tmu::PDF_FOLLOW_UP => match FollowUp::parse(p) {
                Err(()) => f.push((Rule::TmuPacket, format!("link {link} {dir:?}: Follow-Up Packet of {} bytes or with a bad CRC32", p.payload.len()))),
                Ok(fu) => {
                    let st = self.tmu.entry(link).or_default();
                    st.followups += 1;
                    let k = st.followups;
                    match st.mode {
                        Some(Mode::Enhanced { dir_switch_n }) => {
                            if fu.s2u != (k >= dir_switch_n as u32) {
                                f.push((Rule::TmuS2u, format!("link {link}: Follow-Up {k} has S2U {} (DirSwitchN {dir_switch_n})", fu.s2u)));
                            }
                            if k <= dir_switch_n as u32 && fu.sleep_cycles != 0 {
                                f.push((Rule::TmuSleepCycles, format!("link {link}: SleepCyclesN {} in Inversed Bi-Directional mode", fu.sleep_cycles)));
                            }
                        }
                        Some(_) if fu.sleep_cycles != 0 => f.push((Rule::TmuSleepCycles, format!("link {link}: SleepCyclesN {}", fu.sleep_cycles))),
                        _ => {}
                    }
                    if let Some(d) = st.follow_deadline.take()
                        && t > d
                    {
                        f.push((Rule::TmuFollowUpTime, format!("link {link}: Follow-Up Packet {} ns after its Delay Response", (t - d + SEND_TIMEOUT) / 1000)));
                    }
                }
            },
            tmu::PDF_ID_STAMP => {
                if !tmu::id_stamp_ok(p) {
                    f.push((Rule::TmuPacket, format!("link {link} {dir:?}: Inter-Domain Time Stamp Packet is malformed")));
                }
            }
            _ => f.push((Rule::TmuPacket, format!("link {link} {dir:?}: HopID 3 packet with PDF {}", p.pdf))),
        }
        f
    }

    /// A Time Sync Notification Ordered Set crossed `link` in `dir` at `t`.
    pub fn tsnos(&mut self, t: Ps, link: usize, dir: Dir, kind: TsKind) -> Found {
        let mut f = vec![];
        let st = self.tmu.entry(link).or_default();
        let Some(mode) = st.mode else { return f };
        let k = st.followups;
        // who may send what
        let inversed = matches!(mode, Mode::Enhanced { dir_switch_n } if k < dir_switch_n as u32);
        let ok = match (mode, kind, dir) {
            (Mode::BiDir, TsKind::Request, Dir::Up) | (Mode::BiDir, TsKind::Response, Dir::Down) => true,
            (Mode::UniDir, TsKind::Response, Dir::Down) => true,
            (Mode::Enhanced { .. }, TsKind::Request, Dir::Down) | (Mode::Enhanced { .. }, TsKind::Response, Dir::Up) => inversed,
            (Mode::Enhanced { .. }, TsKind::Response, Dir::Down) => !inversed,
            _ => false,
        };
        if !ok {
            f.push((Rule::TmuInitiator, format!("link {link}: Delay {kind:?} sent {dir:?} in mode {mode:?}")));
        }
        match kind {
            TsKind::Request => st.req = Some((t, dir)),
            TsKind::Response => {
                if let Some((rt, _)) = st.req.take()
                    && t > rt + RESP_TIMEOUT
                {
                    f.push((Rule::TmuResponseTime, format!("link {link}: Delay Response {} ns after the Delay Request", (t - rt) / 1000)));
                }
                // the DFP sends the Follow-Up within SendTimeout after its Delay Response (Bi-Dir, Uni, Adaptive) or after receiving it (Inversed)
                st.follow_deadline = Some(t + SEND_TIMEOUT);
            }
        }
        f
    }

    /// Time passes: a Follow-Up Packet that did not come in time.
    pub fn advance(&mut self, t: Ps) -> Found {
        let mut f = vec![];
        for (l, st) in self.tmu.iter_mut() {
            if let Some(d) = st.follow_deadline
                && t > d + 50 * US
            {
                f.push((Rule::TmuFollowUpTime, format!("link {l}: no Follow-Up Packet within SendTimeout")));
                st.follow_deadline = None;
            }
        }
        f
    }

    pub fn tunneled(&mut self, _t: Ps, link: usize, dir: Dir, pr: Proto, p: &Tlp) -> Found {
        let mut f = vec![];
        let key = (link, dir, p.hop);
        match pr {
            Proto::Pcie => self.pcie_pkt(key, p, &mut f),
            Proto::Usb3 | Proto::Usb3T => self.usb3_pkt(key, pr == Proto::Usb3T, p, &mut f),
            Proto::DpAux => {
                let ok_pdf = p.pdf <= dp::AUX_PDF_ACK || p.pdf == 0xe;
                if !ok_pdf {
                    f.push((Rule::DpPdf, format!("AUX Path packet with PDF {}", p.pdf)));
                } else if p.pdf == dp::AUX_PDF_AUX && dp::aux_payload(p).is_none() {
                    f.push((Rule::DpAux, format!("AUX Packet of {} bytes with a wrong CRC32, length or reserved byte", p.payload.len())));
                } else if p.pdf == dp::AUX_PDF_HPD && dp::hpd_plug(p).is_none() {
                    f.push((Rule::DpHpd, "HPD Packet with a wrong length, ECC or reserved bits".to_string()));
                }
            }
            Proto::DpMain => {
                if !(1..=0xb).contains(&p.pdf) && p.pdf != 0xe {
                    f.push((Rule::DpPdf, format!("Main-Link Path packet with PDF {}", p.pdf)));
                } else if p.pdf == dp::ML_PDF_CLOCK_SYNC {
                    match dp::parse_clock_sync(p) {
                        None => f.push((Rule::DpClockSync, "DP Clock Sync Packet with a wrong length, CRC32 or reserved bits".to_string())),
                        Some((wc, _)) => {
                            let v = self.counts.entry(key).or_default();
                            v.push(wc);
                            if v.len() > 47 {
                                v.remove(0);
                            }
                            // the first Window Counts after a start are not stable (10.6.2.1 note): judged from the third on
                            if v.len() >= 3 && !dp::window_count_within_10ppm(&v[1..]) {
                                f.push((Rule::DpClockPpm, format!("Window Counts {:?} deviate by more than 10 ppm", &v[1..])));
                            }
                        }
                    }
                }
            }
            Proto::HostInterface => self.e2e_pkt(key, p, &mut f),
            Proto::Other => {}
        }
        f
    }

    fn pcie_pkt(&mut self, key: (usize, Dir, u8), p: &Tlp, f: &mut Found) {
        let st = self.pcie.entry(key).or_default();
        match p.pdf {
            pcie::PDF_TLP_DLLP => {
                st.acc.clear();
                st.acc.extend_from_slice(&p.payload);
                match pcie::parse(&st.acc, self.ee) {
                    Err(pcie::Bad::Count) => {
                        f.push((Rule::PcieAggregation, format!("PCIe packet with more DLLPs / TLPs than allowed (Extended Encapsulation {})", self.ee)));
                        st.acc.clear();
                    }
                    Err(e) => {
                        f.push((Rule::PcieFormat, format!("PCIe PDF 3 packet: {e:?}")));
                        st.acc.clear();
                    }
                    Ok(items) => {
                        let incomplete = items.iter().any(|i| matches!(i, pcie::Item::Tlp { complete: false, .. }));
                        if incomplete {
                            if p.payload.len() != pcie::SEG {
                                f.push((Rule::PcieSegments, format!("a PDF 3 packet of {} bytes whose TLP continues", p.payload.len())));
                                st.acc.clear();
                            }
                        } else {
                            st.acc.clear();
                        }
                    }
                }
            }
            pcie::PDF_TLP_NEXT => {
                if st.acc.is_empty() {
                    f.push((Rule::PcieSegments, "PDF 4 packet that does not continue a TLP".to_string()));
                    return;
                }
                st.acc.extend_from_slice(&p.payload);
                match pcie::parse(&st.acc, self.ee) {
                    Err(e) => {
                        f.push((Rule::PcieFormat, format!("PCIe reassembled TLP: {e:?}")));
                        st.acc.clear();
                    }
                    Ok(items) => {
                        let incomplete = items.iter().any(|i| matches!(i, pcie::Item::Tlp { complete: false, .. }));
                        if incomplete && p.payload.len() != pcie::SEG {
                            f.push((Rule::PcieSegments, format!("a PDF 4 packet of {} bytes that is not the last", p.payload.len())));
                            st.acc.clear();
                        } else if !incomplete {
                            st.acc.clear();
                        }
                    }
                }
            }
            pcie::PDF_EDB => {
                if st.acc.is_empty() {
                    f.push((Rule::PcieNullified, "EDB packet without a TLP in progress".to_string()));
                }
                st.acc.clear();
            }
            pcie::PDF_OS | pcie::PDF_EI | pcie::PDF_PERST_ACTIVE | pcie::PDF_PERST_INACTIVE | 0xe => {}
            pdf => f.push((Rule::PcieFormat, format!("PCIe Tunneled Packet with PDF {pdf}"))),
        }
    }

    fn usb3_pkt(&mut self, key: (usize, Dir, u8), gen_t: bool, p: &Tlp, f: &mut Found) {
        if !usb3::pdf_defined(p.pdf, gen_t) {
            f.push((Rule::Usb3Pdf, format!("USB3 packet with PDF {} on a Gen {} Path", p.pdf, if gen_t { "T" } else { "X" })));
            return;
        }
        let st = self.usb3.entry(key).or_default();
        match p.pdf {
            usb3::PDF_LC => {
                let ok = if gen_t { p.payload.len() == 4 || p.payload.len() == 8 } else { usb3::lc_genx_ok(p) };
                if !ok {
                    f.push((Rule::Usb3LinkCommand, format!("Link Command packet of {} bytes", p.payload.len())));
                }
            }
            usb3::PDF_DP_START => {
                if p.payload.len() > usb3::SEG {
                    f.push((Rule::Usb3Segments, format!("Start Segment of {} bytes", p.payload.len())));
                }
                st.open = p.payload.len() == usb3::SEG;
                if gen_t && p.payload.len() >= 16 {
                    Self::gent(p, f);
                }
            }
            usb3::PDF_DP_MIDDLE => {
                if !st.open || p.payload.len() != usb3::SEG {
                    f.push((Rule::Usb3Segments, format!("Middle Segment of {} bytes (open Data Packet: {})", p.payload.len(), st.open)));
                    st.open = false;
                }
            }
            usb3::PDF_DP_END => {
                if !st.open || p.payload.is_empty() || p.payload.len() > usb3::SEG {
                    f.push((Rule::Usb3Segments, format!("End Segment of {} bytes (open Data Packet: {})", p.payload.len(), st.open)));
                }
                st.open = false;
            }
            usb3::PDF_NDP | usb3::PDF_TP => {
                if p.pdf == usb3::PDF_TP
                    && let Some(itp) = usb3::itp_info(&p.payload, gen_t)
                {
                    self.itps += 1;
                    if !itp.len_ok || itp.capture == 0 {
                        self.itp_last.remove(&key);
                        f.push((Rule::ItpFormat, format!("ITP Tunneled Packet of {} bytes (Length {:02x}h wanted) with TMU Time Capture {}", p.payload.len(), usb3::itp_len(gen_t), itp.capture)));
                    } else {
                        // CTS TD 9.010 step 6: 125 us +/- 1 us between consecutive ITPs (Delta is 0 as the Host Controller sends it; a packet with a Delta is not judged)
                        let last = self.itp_last.insert(key, itp.capture);
                        if itp.delta == 0
                            && let Some(l) = last
                        {
                            let (want, tol) = (limu("U_itp", 125_000), limu("U_itp_tol", 1_000));
                            let d = itp.capture.wrapping_sub(l);
                            if d < want.saturating_sub(tol) || d > want + tol {
                                f.push((Rule::ItpInterval, format!("ITP TMU Time Capture {d} ns after the previous one (125000 +/- {tol} ns)")));
                            }
                        }
                    }
                }
                if gen_t && p.payload.len() >= 16 {
                    Self::gent(p, f);
                }
            }
            _ => {}
        }
    }

    fn gent(p: &Tlp, f: &mut Found) {
        let (crc_zero, tt_ok) = usb3::gent_hdr_ok(&p.payload[..16]);
        if !crc_zero || !tt_ok {
            f.push((Rule::Usb3GenT, format!("Gen T header packet: CRC-16 zero {crc_zero}, Transfer Type ok {tt_ok}")));
        }
    }

    fn e2e_pkt(&mut self, key: (usize, Dir, u8), p: &Tlp, f: &mut Found) {
        let (link, dir, hop) = key;
        if p.pdf == nhi::PDF_E2E {
            let Some((credits, cs)) = nhi::parse_e2e(p) else {
                f.push((Rule::E2eFormat, "E2E packet with a wrong length, ECC or reserved bits".to_string()));
                return;
            };
            if cs {
                // a Credit Sync Packet travels the data path: Credits = consumed
                if let Some(used) = self.e2e_used.get(&key)
                    && *used % nhi::E2E_MOD != credits
                {
                    f.push((Rule::E2eSync, format!("E2E Credit Sync {credits}, {used} credits consumed")));
                }
            } else {
                // a Credit Grant travelling opposite to the data path whose grant hop is `hop`
                let rev = if dir == Dir::Down { Dir::Up } else { Dir::Down };
                for (k, gh) in self.e2e_pairs.clone() {
                    if k.0 == link && k.1 == rev && gh == hop {
                        self.e2e_limit.insert(k, credits);
                    }
                }
            }
            return;
        }
        if let Some(&limit) = self.e2e_limit.get(&key) {
            let used = self.e2e_used.entry(key).or_default();
            let avail = limit.wrapping_sub(*used) % nhi::E2E_MOD;
            if avail == 0 || avail >= nhi::E2E_MOD / 2 {
                f.push((Rule::E2eCredit, format!("packet with {limit} credits granted and {used} consumed")));
            }
            *used += 1;
        } else if let Some(u) = self.e2e_used.get_mut(&key) {
            *u += 1;
        }
    }
}
