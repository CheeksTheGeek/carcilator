// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A negative test for every rule of `pcie_flit::check::Rule`. [`scenario`] has an exhaustive `match`, so a rule without a scenario
//! does not compile; each scenario injects one defect and the run counts only if the rule's own ID is among the violations (never a
//! timeout, never "some other rule"). Scenarios that necessarily trip more than one rule say so in `ALSO`.

use pcie_flit::check::*;
use pcie_flit::dlp::*;
use pcie_flit::fc::Adv;
use pcie_flit::node::typical_adv;
use pcie_flit::ohc::*;
use pcie_flit::stream::{FLIT_TL_BYTES, TlpPacker};
use pcie_flit::tlp::*;

// ---- stream builder --------------------------------------------------------------------------------------------------------

struct Gen {
    c: Checker,
    t: u64,
    prior: [bool; 2],
    next_seq: [u16; 2],
    hs_i: [usize; 2],
}

fn tl_of(tlps: &[FmTlp]) -> [u8; FLIT_TL_BYTES] {
    let mut p = TlpPacker::new();
    for t in tlps {
        p.push(t).unwrap();
    }
    p.next_flit().bytes
}

fn dlp(usage: FlitUsage, prior: bool, special: bool, replay: ReplayCmd, seq: u16, dllp: [u8; 4]) -> Dlp {
    Dlp { usage, prior_payload: prior, dllp_special: special, replay, seq, dllp }
}

impl Gen {
    fn new(cfg: CheckerConfig) -> Gen {
        Gen { c: Checker::new(cfg), t: 1000, prior: [false; 2], next_seq: [1, 1], hs_i: [0; 2] }
    }

    /// Send a flit exactly as given.
    fn raw(&mut self, d: usize, f: Flit) {
        self.t += 2;
        self.c.flit(d, self.t, &f);
        self.prior[d] = f.dlp.usage == FlitUsage::Payload;
    }

    /// Send a flit with the Prior Flit was Payload bit filled in.
    fn send(&mut self, d: usize, mut f: Flit) {
        f.dlp.prior_payload = self.prior[d];
        self.raw(d, f);
    }

    fn idle(&mut self, d: usize) {
        self.raw(d, Flit { tl: [0; 236], dlp: Dlp::idle() });
        self.prior[d] = false;
    }

    fn nop(&mut self, d: usize, replay: ReplayCmd, seq: u16, dllp: Option<Dllp>) {
        let (special, b) = (false, dllp.unwrap_or(Dllp::Nop2).encode());
        self.send(d, Flit { tl: [0; 236], dlp: dlp(FlitUsage::IdleOrNop, false, special, replay, seq, b) });
    }

    fn payload(&mut self, d: usize, replay: ReplayCmd, seq: u16, tl: [u8; 236], dllp: Option<Dllp>) {
        let b = dllp.unwrap_or(Dllp::Nop2).encode();
        self.send(d, Flit { tl, dlp: dlp(FlitUsage::Payload, false, false, replay, seq, b) });
    }

    /// Send TLPs as new payload flits with implicit sequence numbers (Replay Command Ack).
    fn tlps(&mut self, d: usize, tlps: &[FmTlp]) {
        let mut p = TlpPacker::new();
        for t in tlps {
            p.push(t).unwrap();
        }
        while !p.idle() {
            let f = p.next_flit();
            let seq = self.next_seq[d];
            // implicit numbering: the Explicit NOP flits of the handshake left the receiver's counter at 1023
            self.payload(d, ReplayCmd::Ack, 1023, f.bytes, None);
            self.next_seq[d] = if seq == 1023 { 1 } else { seq + 1 };
        }
    }

    /// IDLE flits then the Sequence Number Handshake of both directions, with the InitFC1 / InitFC2 DLLPs of VC0 inside.
    fn bring_up(&mut self, adv: &pcie_flit::fc::VcAdv, with_init: bool) {
        for _ in 0..2 {
            self.idle(0);
            self.idle(1);
        }
        for i in 0..12usize {
            for d in 0..2 {
                let slot = i % 6;
                let (class, shared) = (FcClass::from_idx(slot % 3), slot >= 3);
                let (h, dd) = if shared { adv.shared[class.idx()] } else { adv.ded[class.idx()] };
                let (hs, hv) = h.wire();
                let (ds, dv) = dd.wire();
                let kind = if i < 6 { FcKind::Init1 } else { FcKind::Init2 };
                let dl = with_init.then_some(Dllp::Fc { kind, class, shared, vc: 0, f: FcFields { hdr_scale: hs, hdr_fc: hv as u8, data_scale: ds, data_fc: dv } });
                if i % 4 < 3 {
                    self.nop(d, ReplayCmd::Explicit, 1023, dl);
                } else {
                    self.nop(d, ReplayCmd::Ack, 1023, dl);
                }
            }
        }
    }

    /// A ready link: handshake done, InitFC exchanged, the checker has seen no violation.
    fn ready(cfg: CheckerConfig) -> Gen {
        let mut g = Gen::new(cfg);
        g.bring_up(&typical_adv(), true);
        assert!(g.c.violations.is_empty(), "setup must be clean: {:?}", g.c.violations);
        g
    }

    fn wait(&mut self, ns: u64) {
        self.t += ns;
    }
}

fn read(tag: u16) -> FmTlp {
    FmTlp::mem_read(1, tag, 0x1000, 4, 0xf, 0xf)
}
fn write(tag: u16, bytes: usize) -> FmTlp {
    FmTlp::mem_write(1, tag, 0x2000, &vec![tag as u8; bytes], 0xf, 0xf)
}

fn l0p_dllp(cmd: L0pCmd, priority: bool, resp: u8, width: u8) -> Dllp {
    Dllp::L0p { cmd, priority, resp, width }
}
fn code(lanes: u8) -> u8 {
    l0p_width_code(lanes).unwrap()
}

/// The partner sends three Naks and goes back to Acks; the sender then sends a non-explicit NOP flit, so the next Explicit flit
/// starts an Explicit run and a replay may begin on it.
fn replay_nak(g: &mut Gen) {
    for _ in 0..3 {
        g.nop(1, ReplayCmd::NakStandard, 1023, None);
    }
    g.nop(0, ReplayCmd::Ack, 1023, None);
}

fn loose(f: impl FnOnce(&mut Checker)) -> Checker {
    let mut c = Checker::new(CheckerConfig::default());
    f(&mut c);
    c
}

fn init1(adv: pcie_flit::fc::VcAdv, mutate: impl Fn(usize, &mut (Adv, Adv))) -> Vec<Dllp> {
    (0..6)
        .map(|slot| {
            let (class, shared) = (FcClass::from_idx(slot % 3), slot >= 3);
            let mut a = if shared { adv.shared[class.idx()] } else { adv.ded[class.idx()] };
            mutate(slot, &mut a);
            let (hs, hv) = a.0.wire();
            let (ds, dv) = a.1.wire();
            Dllp::Fc { kind: FcKind::Init1, class, shared, vc: 0, f: FcFields { hdr_scale: hs, hdr_fc: hv as u8, data_scale: ds, data_fc: dv } }
        })
        .collect()
}

fn feed_init1(g: &mut Gen, d: usize, ds: &[Dllp]) {
    for x in ds {
        // keep the Sequence Number Handshake rhythm: three Explicit flits, then one Ack
        let i = g.hs_i[d];
        g.hs_i[d] += 1;
        g.nop(d, if i % 4 < 3 { ReplayCmd::Explicit } else { ReplayCmd::Ack }, 1023, Some(*x));
    }
}

fn update(class: FcClass, shared: bool, hs: u8, hf: u8, dsc: u8, df: u16) -> Dllp {
    Dllp::Fc { kind: FcKind::Update, class, shared, vc: 0, f: FcFields { hdr_scale: hs, hdr_fc: hf, data_scale: dsc, data_fc: df } }
}

// ---- the scenarios -----------------------------------------------------------------------------------------------------------

/// Run the defect of `r`. Returns the checker.
fn scenario(r: Rule) -> Checker {
    use Rule::*;
    match r {
        // ===== Transaction Layer
        ReservedType => loose(|c| {
            let mut t = FmTlp::new(6, Base::Raw(vec![0; 12]));
            t.len_field = 1;
            t.payload = vec![0; 4];
            c.tlp(None, &t);
        }),
        PayloadLength => loose(|c| {
            let mut t = write(1, 8);
            t.len_field = 3;
            c.tlp(None, &t);
        }),
        NopReservedFields => {
            let mut g = Gen::ready(CheckerConfig::default());
            let mut tl = tl_of(&[read(1)]);
            tl[12 + 1] = 0x5a; // a NOP DW with a non-zero reserved byte
            g.payload(0, ReplayCmd::Explicit, 1, tl, None);
            g.c
        }
        IoNeedsOhcA2 => loose(|c| {
            let mut t = FmTlp::io_request(1, 1, 0xcf8, None, 0xf);
            t.ohc_a = None;
            c.tlp(None, &t);
        }),
        CfgNeedsOhcA3 => loose(|c| {
            let mut t = FmTlp::cfg_request(1, 1, 0x100, 0, false, None, 0xf, Some(0));
            t.ohc_a = None;
            c.tlp(None, &t);
        }),
        CplNeedsOhcA5 => loose(|c| {
            // the Completer meant to report UR but the header has no OHC-A5
            let mut t = FmTlp::completion(2, 1, 1, 0, 0, 0, &[]);
            t.ohc_a = None;
            c.completion_intent(None, &t, 1, 0);
        }),
        IoCfgShape => loose(|c| {
            let mut t = FmTlp::io_request(1, 1, 0xcf8, None, 0xf);
            t.tc = 3;
            c.tlp(None, &t);
        }),
        BeFirstZero => loose(|c| c.tlp(None, &FmTlp::mem_read(1, 1, 0x100, 4, 0, 0xf))),
        BeLastLen1 => loose(|c| c.tlp(None, &FmTlp::mem_read(1, 1, 0x100, 1, 0xf, 0x3))),
        BeLastZero => loose(|c| c.tlp(None, &FmTlp::mem_read(1, 1, 0x100, 4, 0xf, 0))),
        BeNotContiguous => loose(|c| c.tlp(None, &FmTlp::mem_read(1, 1, 0x100, 4, 0xa, 0xf))),
        OhcBHvReserved => loose(|c| {
            let mut t = read(1);
            t.ohc_b = Some(OhcB { hv: 2, ..Default::default() });
            c.tlp(None, &t);
        }),
        OhcBReservedBits => loose(|c| {
            let mut t = read(1);
            t.ohc_b = Some(OhcB { hv: 0, ph: 1, ..Default::default() });
            c.tlp(None, &t);
        }),
        OhcBWrongType => loose(|c| {
            let mut t = FmTlp::io_request(1, 1, 0xcf8, None, 0xf);
            t.ohc_b = Some(OhcB { hv: 3, ..Default::default() });
            c.tlp(None, &t);
        }),
        IdeNeedsMacTrailer => loose(|c| {
            let mut t = write(1, 8);
            t.ohc_c = Some(OhcC { sub_stream: 3, rsv: true, ..Default::default() });
            c.tlp(None, &t);
        }),
        OhcCReservedNonIde => loose(|c| {
            let mut t = write(1, 8);
            t.ohc_c = Some(OhcC { sub_stream: SUBSTREAM_NON_IDE, stream_id: 5, ..Default::default() });
            c.tlp(None, &t);
        }),
        IdeCplRsv => loose(|c| {
            let mut t = FmTlp::completion(2, 1, 1, 0, 0, 4, &[0; 16]);
            t.ohc_c = Some(OhcC { sub_stream: 2, rsv: true, ..Default::default() });
            t.ts = 5;
            t.trailer = vec![0; 12];
            c.tlp(None, &t);
        }),
        IdeReqNeedsSegment => loose(|c| {
            let mut t = write(1, 8);
            t.ohc_c = Some(OhcC { sub_stream: 2, rsv: false, ..Default::default() });
            t.ts = 5;
            t.trailer = vec![0; 12];
            c.tlp(None, &t);
        }),
        PasidReservedWhenInvalid => loose(|c| {
            let mut t = read(1);
            t.ohc_a = Some(OhcA::A1(OhcA1 { pv: false, er: true, first_be: 0xf, last_be: 0xf, ..Default::default() }));
            c.tlp(None, &t);
        }),
        NwOnlyTranslation => loose(|c| {
            let mut t = read(1);
            t.ohc_a = Some(OhcA::A1(OhcA1 { nw: true, first_be: 0xf, last_be: 0xf, ..Default::default() }));
            c.tlp(None, &t);
        }),
        DsvClearSegment => loose(|c| {
            let mut t = FmTlp::cfg_request(1, 1, 0x100, 0, false, None, 0xf, Some(0));
            t.ohc_a = Some(OhcA::A3(OhcA3 { dest_seg: 5, dsv: false, last_be: 0, first_be: 0xf }));
            c.tlp(None, &t);
        }),
        RootPortCfgDsv => {
            let mut c = Checker::new(CheckerConfig { root_port: [true, false], ..Default::default() });
            c.tlp(Some(0), &FmTlp::cfg_request(1, 1, 0x100, 0, false, None, 0xf, None));
            c
        }
        OhcEOrder => loose(|c| {
            let mut t = read(1);
            let e = OhcE { present: true, e: 3, bytes: [0; 3], reserved_code: false };
            t.ohc_e = vec![OhcE::NONE, e, e, e];
            c.tlp(None, &t);
        }),
        OhcENotSmallest => loose(|c| {
            let mut t = read(1);
            t.ohc_e = vec![OhcE { present: true, e: 3, bytes: [0; 3], reserved_code: false }, OhcE::NONE];
            c.tlp(None, &t);
        }),
        OhcEReservedCode => loose(|c| {
            let mut t = read(1);
            t.ohc_e = vec![OhcE { reserved_code: true, ..OhcE::NONE }];
            c.tlp(None, &t);
        }),
        EcrcMismatch => loose(|c| {
            let mut t = read(1).with_ecrc();
            t.trailer[0] ^= 1;
            c.tlp(None, &t);
        }),
        IntxTc0 => loose(|c| {
            let mut t = FmTlp::message(0x0008, 0x20, 4, &[], 0, 0);
            t.tc = 3;
            c.tlp(None, &t);
        }),
        MalformedTlpBytes => loose(|c| c.tlp_bytes(None, &[0x8d, 0x80, 0, 0])),
        // ===== placement
        TooManyTlpsInHalf => {
            let mut g = Gen::ready(CheckerConfig::default());
            let mut tl = [0u8; FLIT_TL_BYTES];
            let t = FmTlp::mem_read(1, 1, 0, 1, 0xf, 0).encode().unwrap();
            for i in 0..9 {
                tl[12 * i..12 * i + 12].copy_from_slice(&t);
            }
            g.payload(0, ReplayCmd::Explicit, 1, tl, None);
            g.c
        }
        NopRunShort => {
            let mut g = Gen::ready(CheckerConfig::default());
            let mut tl = [0u8; FLIT_TL_BYTES];
            tl[4..16].copy_from_slice(&FmTlp::mem_read(1, 1, 0, 1, 0xf, 0).encode().unwrap());
            g.payload(0, ReplayCmd::Explicit, 1, tl, None);
            g.c
        }
        SuffixAfterNop => {
            let mut g = Gen::ready(CheckerConfig::default());
            let mut tl = [0u8; FLIT_TL_BYTES];
            tl[16] = 130;
            g.payload(0, ReplayCmd::Explicit, 1, tl, None);
            g.c
        }
        TlpAfterStatus => {
            let mut g = Gen::ready(CheckerConfig::default());
            // a short TLP ends at byte 12, a long one starts at 16 and runs past the flit end; the flit says the last ending TLP
            // was nullified
            let tl = tl_of(&[FmTlp::mem_read(1, 1, 0, 1, 0xf, 0), write(2, 400)]);
            let marker = FlitMarker { status: FlitStatus::Nullified, ptm: false }.to_u32().to_be_bytes();
            g.send(0, Flit { tl, dlp: dlp(FlitUsage::Payload, false, true, ReplayCmd::Explicit, 1, marker) });
            g.c
        }
        // ===== Data Link Layer
        IdleFlitContent => {
            let mut g = Gen::new(CheckerConfig::default());
            g.raw(0, Flit { tl: [0; 236], dlp: dlp(FlitUsage::IdleOrNop, false, false, ReplayCmd::Explicit, 0, [1, 0, 0, 0]) });
            g.c
        }
        NopFlitTlBytes => {
            let mut g = Gen::ready(CheckerConfig::default());
            g.send(0, Flit { tl: tl_of(&[read(1)]), dlp: dlp(FlitUsage::IdleOrNop, false, false, ReplayCmd::Ack, 1023, [0; 4]) });
            g.c
        }
        PayloadFlitNeedsTlp => {
            let mut g = Gen::ready(CheckerConfig::default());
            g.payload(0, ReplayCmd::Explicit, 1, [0; 236], None);
            g.c
        }
        PayloadSeqZero => {
            let mut g = Gen::ready(CheckerConfig::default());
            g.payload(0, ReplayCmd::Explicit, 0, tl_of(&[read(1)]), None);
            g.c
        }
        NopExplicitSeq => {
            let mut g = Gen::ready(CheckerConfig::default());
            g.nop(0, ReplayCmd::Explicit, 5, None);
            g.c
        }
        ReservedFlitUsage => {
            let mut g = Gen::ready(CheckerConfig::default());
            g.raw(0, Flit { tl: [0; 236], dlp: dlp(FlitUsage::Reserved(2), false, false, ReplayCmd::Explicit, 1, [0; 4]) });
            g.c
        }
        ReservedFlitStatus => {
            let mut g = Gen::ready(CheckerConfig::default());
            let m = 0xe000_0000u32.to_be_bytes();
            g.send(0, Flit { tl: tl_of(&[read(1)]), dlp: dlp(FlitUsage::Payload, false, true, ReplayCmd::Explicit, 1, m) });
            g.c
        }
        PriorPayloadBit => {
            let mut g = Gen::ready(CheckerConfig::default());
            g.raw(0, Flit { tl: [0; 236], dlp: dlp(FlitUsage::IdleOrNop, true, false, ReplayCmd::Explicit, 1023, [0; 4]) });
            g.c
        }
        SeqGap => {
            let mut g = Gen::ready(CheckerConfig::default());
            g.payload(0, ReplayCmd::Explicit, 5, tl_of(&[read(1)]), None);
            g.c
        }
        ReplayStart => {
            let mut g = Gen::ready(CheckerConfig::default());
            for i in 1..=3 {
                g.tlps(0, &[read(i)]);
            }
            // the partner Naks, then the replay starts right after an Explicit flit: CONSECUTIVE_TX_EXPLICIT_SEQ_NUM_FLITS was not 0
            for _ in 0..3 {
                g.nop(1, ReplayCmd::NakStandard, 1023, None);
            }
            g.nop(0, ReplayCmd::Explicit, 3, None);
            g.payload(0, ReplayCmd::Explicit, 1, tl_of(&[read(1)]), None);
            g.c
        }
        HandshakeRhythm => {
            let mut g = Gen::new(CheckerConfig::default());
            g.idle(0);
            for _ in 0..4 {
                g.nop(0, ReplayCmd::Explicit, 1023, None);
            }
            g.c
        }
        ExplicitRunLength => {
            let mut g = Gen::ready(CheckerConfig::default());
            g.nop(0, ReplayCmd::Explicit, 1023, None);
            g.nop(0, ReplayCmd::Explicit, 1023, None);
            g.nop(0, ReplayCmd::Ack, 1023, None);
            g.c
        }
        NakRunLength => {
            let mut g = Gen::ready(CheckerConfig::default());
            g.nop(0, ReplayCmd::NakStandard, 1023, None);
            g.nop(0, ReplayCmd::Ack, 1023, None);
            g.c
        }
        AckBeyondSent => {
            let mut g = Gen::ready(CheckerConfig::default());
            g.nop(1, ReplayCmd::Ack, 500, None);
            g.c
        }
        TlpBeforeFcInit => {
            let mut g = Gen::new(CheckerConfig::default());
            g.bring_up(&typical_adv(), false);
            g.payload(0, ReplayCmd::Explicit, 1, tl_of(&[read(1)]), None);
            g.c
        }
        IdleAfterNonIdle => {
            let mut g = Gen::ready(CheckerConfig::default());
            g.raw(0, Flit { tl: [0; 236], dlp: Dlp::idle() });
            g.c
        }
        NewFlitDuringReplay => {
            let mut g = Gen::ready(CheckerConfig::default());
            for i in 1..=2 {
                g.tlps(0, &[read(i)]);
            }
            replay_nak(&mut g);
            g.payload(0, ReplayCmd::Explicit, 1, tl_of(&[read(1)]), None);
            // the replay of flit 2 is still to come, yet a new flit 3 is sent
            g.payload(0, ReplayCmd::Explicit, 3, tl_of(&[read(9)]), None);
            g.c
        }
        ReplayOrder => {
            let mut g = Gen::ready(CheckerConfig::default());
            for i in 1..=3 {
                g.tlps(0, &[read(i)]);
            }
            replay_nak(&mut g);
            g.payload(0, ReplayCmd::Explicit, 1, tl_of(&[read(1)]), None);
            g.payload(0, ReplayCmd::Explicit, 3, tl_of(&[read(3)]), None); // flit 2 skipped
            g.c
        }
        ReplayTlBytes => {
            let mut g = Gen::ready(CheckerConfig::default());
            for i in 1..=2 {
                g.tlps(0, &[read(i)]);
            }
            replay_nak(&mut g);
            let mut other = tl_of(&[read(1)]);
            other[8] ^= 0x55;
            g.payload(0, ReplayCmd::Explicit, 1, other, None);
            g.c
        }
        ReplayStatus => {
            let mut g = Gen::ready(CheckerConfig::default());
            for i in 1..=2 {
                g.tlps(0, &[read(i)]);
            }
            replay_nak(&mut g);
            let marker = FlitMarker { status: FlitStatus::Poisoned, ptm: false }.to_u32().to_be_bytes();
            g.send(0, Flit { tl: tl_of(&[read(1)]), dlp: dlp(FlitUsage::Payload, false, true, ReplayCmd::Explicit, 1, marker) });
            g.c
        }
        MaxUnacked => {
            let mut g = Gen::ready(CheckerConfig { max_unacknowledged_flits: 4, ..Default::default() });
            for i in 0..6 {
                g.tlps(0, &[read(i)]);
            }
            g.c
        }
        ReservedDllpType => {
            let mut g = Gen::ready(CheckerConfig::default());
            g.nop(0, ReplayCmd::Ack, 1023, Some(Dllp::Unknown(0x77)));
            g.c
        }
        // ===== flow control
        InitFcOrder => {
            let mut g = Gen::new(CheckerConfig::default());
            let d = init1(typical_adv(), |_, _| {});
            g.idle(0);
            feed_init1(&mut g, 0, &[d[0], d[2]]);
            g.c
        }
        InitFcInterval => {
            let mut g = Gen::new(CheckerConfig::default());
            let d = init1(typical_adv(), |_, _| {});
            g.idle(0);
            feed_init1(&mut g, 0, &d);
            g.wait(40_000);
            feed_init1(&mut g, 0, &d);
            g.c
        }
        AdvEncoding => {
            let mut g = Gen::new(CheckerConfig::default());
            let d = init1(typical_adv(), |s, a| {
                if s == 3 {
                    *a = (Adv::Merged, Adv::Merged);
                }
            });
            g.idle(0);
            feed_init1(&mut g, 0, &d);
            g.c
        }
        ZeroSharedVc0 => {
            let mut g = Gen::new(CheckerConfig::default());
            let d = init1(typical_adv(), |s, a| {
                if s == 3 {
                    a.0 = Adv::Zero;
                }
            });
            g.idle(0);
            feed_init1(&mut g, 0, &d);
            g.c
        }
        UpdateInfiniteNonZero => {
            let mut g = Gen::ready(CheckerConfig::default());
            g.nop(0, ReplayCmd::Ack, 1023, Some(update(FcClass::Cpl, false, 0, 5, 0, 0)));
            g.c
        }
        UpdateScaleMismatch => {
            let mut g = Gen::ready(CheckerConfig::default());
            g.nop(0, ReplayCmd::Ack, 1023, Some(update(FcClass::P, false, 2, 4, 1, 16)));
            g.c
        }
        CreditLimitRegress => {
            let mut g = Gen::ready(CheckerConfig::default());
            g.nop(0, ReplayCmd::Ack, 1023, Some(update(FcClass::P, false, 1, 100, 1, 64)));
            g.nop(0, ReplayCmd::Ack, 1023, Some(update(FcClass::P, false, 1, 50, 1, 64)));
            g.c
        }
        UpdateInterval => {
            let mut g = Gen::ready(CheckerConfig::default());
            g.nop(0, ReplayCmd::Ack, 1023, Some(update(FcClass::P, false, 1, 4, 1, 64)));
            g.wait(11_000);
            g.nop(0, ReplayCmd::Ack, 1023, Some(update(FcClass::P, false, 1, 4, 1, 64)));
            g.c
        }
        TxGateShared => {
            let mut g = Gen::ready(CheckerConfig::default());
            // 60 small posted writes without an UpdateFC: 48 shared PH credits (granularity 4) are gone after 48
            let t: Vec<FmTlp> = (0..60).map(|i| write(i, 16)).collect();
            g.tlps(0, &t);
            g.c
        }
        TxGateDedicated => {
            let mut g = Gen::ready(CheckerConfig::default());
            // dedicated PH credits are 2: the third TLP that claims dedicated credits breaks the gate
            let t: Vec<FmTlp> = (0..4)
                .map(|i| {
                    let mut w = write(i, 16);
                    w.prefixes.push(LocalPrefix::FlitMode { dedicated: true });
                    w
                })
                .collect();
            g.tlps(0, &t);
            g.c
        }
        // ===== L0p
        L0pResponseLate => {
            let mut g = Gen::ready(CheckerConfig::default());
            g.nop(0, ReplayCmd::Ack, 1023, Some(l0p_dllp(L0pCmd::Request, false, 0, code(4))));
            g.wait(1500);
            g.nop(1, ReplayCmd::Ack, 1023, Some(l0p_dllp(L0pCmd::Ack, false, code(4), 0)));
            g.c
        }
        L0pEarlyRerequest => {
            let mut g = Gen::ready(CheckerConfig::default());
            g.nop(0, ReplayCmd::Ack, 1023, Some(l0p_dllp(L0pCmd::Request, false, 0, code(4))));
            g.wait(500);
            g.nop(0, ReplayCmd::Ack, 1023, Some(l0p_dllp(L0pCmd::Request, false, 0, code(2))));
            g.c
        }
        L0pSpacing => {
            let mut g = Gen::ready(CheckerConfig::default());
            g.nop(0, ReplayCmd::Ack, 1023, Some(l0p_dllp(L0pCmd::Request, false, 0, code(8))));
            g.nop(1, ReplayCmd::Ack, 1023, Some(l0p_dllp(L0pCmd::Ack, false, code(8), 0)));
            g.wait(300);
            g.nop(0, ReplayCmd::Ack, 1023, Some(l0p_dllp(L0pCmd::Request, false, 0, code(4))));
            g.c
        }
        L0pDownsizeHwDisable => {
            let mut g = Gen::ready(CheckerConfig { hw_autonomous_width_disable: [true, false], ..Default::default() });
            g.nop(0, ReplayCmd::Ack, 1023, Some(l0p_dllp(L0pCmd::Request, false, 0, code(4))));
            g.c
        }
        L0pNakPriority => {
            let mut g = Gen::ready(CheckerConfig::default());
            g.nop(0, ReplayCmd::Ack, 1023, Some(l0p_dllp(L0pCmd::Request, true, 0, code(4))));
            g.nop(1, ReplayCmd::Ack, 1023, Some(l0p_dllp(L0pCmd::Nak, false, code(4), 0)));
            g.c
        }
        L0pNakNotDownsize => {
            let mut g = Gen::ready(CheckerConfig::default());
            g.nop(0, ReplayCmd::Ack, 1023, Some(l0p_dllp(L0pCmd::Request, false, 0, code(8))));
            g.nop(1, ReplayCmd::Ack, 1023, Some(l0p_dllp(L0pCmd::Ack, false, code(8), 0)));
            g.wait(3000);
            g.nop(0, ReplayCmd::Ack, 1023, Some(l0p_dllp(L0pCmd::Request, false, 0, code(16))));
            g.nop(1, ReplayCmd::Ack, 1023, Some(l0p_dllp(L0pCmd::Nak, false, code(16), 0)));
            g.c
        }
        L0pArbitration => {
            let mut g = Gen::ready(CheckerConfig::default());
            g.nop(0, ReplayCmd::Ack, 1023, Some(l0p_dllp(L0pCmd::Request, false, 0, code(8))));
            g.nop(1, ReplayCmd::Ack, 1023, Some(l0p_dllp(L0pCmd::Request, false, 0, code(4))));
            // B lost (the higher width wins) and must Ack A's request: it Naks instead
            g.nop(1, ReplayCmd::Ack, 1023, Some(l0p_dllp(L0pCmd::Nak, false, code(8), 0)));
            g.c
        }
        L0pRespPayload => {
            let mut g = Gen::ready(CheckerConfig::default());
            g.nop(0, ReplayCmd::Ack, 1023, Some(l0p_dllp(L0pCmd::Request, false, 0, code(4))));
            g.nop(1, ReplayCmd::Ack, 1023, Some(l0p_dllp(L0pCmd::Ack, false, code(2), 0)));
            g.c
        }
        L0pWidthIllegal => {
            let mut g = Gen::ready(CheckerConfig::default());
            g.nop(0, ReplayCmd::Ack, 1023, Some(l0p_dllp(L0pCmd::Request, false, 0, 3)));
            g.c
        }
        L0pResponseWithoutRequest => {
            let mut g = Gen::ready(CheckerConfig::default());
            g.nop(1, ReplayCmd::Ack, 1023, Some(l0p_dllp(L0pCmd::Ack, false, code(4), 0)));
            g.c
        }
        L0pReservedEncoding => {
            let mut g = Gen::ready(CheckerConfig::default());
            g.nop(0, ReplayCmd::Ack, 1023, Some(Dllp::LinkMgmtIgnored));
            g.c
        }
        L0pNotNegotiated => {
            let mut g = Gen::ready(CheckerConfig { l0p_enabled: false, ..Default::default() });
            g.nop(0, ReplayCmd::Ack, 1023, Some(l0p_dllp(L0pCmd::Request, false, 0, code(4))));
            g.c
        }
        // ===== negotiation
        FeatureInterval => {
            let mut g = Gen::new(CheckerConfig::default());
            g.idle(0);
            g.nop(0, ReplayCmd::Explicit, 1023, Some(Dllp::Feature { ack: false, supported: 1 }));
            g.wait(40_000);
            g.nop(0, ReplayCmd::Explicit, 1023, Some(Dllp::Feature { ack: false, supported: 1 }));
            g.c
        }
        ScaledFcClearInFm => {
            let mut g = Gen::new(CheckerConfig::default());
            g.idle(0);
            g.nop(0, ReplayCmd::Explicit, 1023, Some(Dllp::Feature { ack: false, supported: 2 }));
            g.c
        }
        FeatureAckPremature => {
            let mut g = Gen::new(CheckerConfig::default());
            g.idle(0);
            g.nop(0, ReplayCmd::Explicit, 1023, Some(Dllp::Feature { ack: true, supported: 1 }));
            g.c
        }
        FeatureSupportedChanged => {
            let mut g = Gen::new(CheckerConfig::default());
            g.idle(0);
            g.nop(0, ReplayCmd::Explicit, 1023, Some(Dllp::Feature { ack: false, supported: 1 }));
            g.nop(0, ReplayCmd::Explicit, 1023, Some(Dllp::Feature { ack: false, supported: 3 }));
            g.c
        }
    }
}

/// Rules that these scenarios necessarily trip as well (documented defects of the construction, not of the checker).
fn also(r: Rule) -> &'static [Rule] {
    use Rule::*;
    match r {
        PayloadSeqZero => &[SeqGap],
        ReplayStart => &[],
        ReservedFlitStatus => &[],
        _ => &[],
    }
}

#[test]
fn every_rule_has_a_negative_scenario_that_reports_its_own_id() {
    let mut missing = Vec::new();
    for &r in Rule::ALL {
        let c = scenario(r);
        let n = c.count(r);
        if n == 0 {
            missing.push((r.id(), c.rules_hit().iter().map(|x| x.id()).collect::<Vec<_>>()));
            continue;
        }
        let extras: Vec<&str> = c.rules_hit().into_iter().filter(|&x| x != r && !also(r).contains(&x)).map(|x| x.id()).collect();
        assert!(extras.is_empty(), "{} {:?} also reported {:?}: {:?}", r.id(), r, extras, c.violations);
    }
    assert!(missing.is_empty(), "scenarios that did not report their own rule: {missing:?}");
    // every Base revision: the rule of the scenario is reported where it exists and not where it does not (Flit Mode is 6.0; the byte
    // enable, ECRC and INTx rules have the same text in the non-Flit TLP, 1.0)
    let (mut on, mut off) = (0, 0);
    for &r in Rule::ALL {
        let c = scenario(r);
        for rev in pcie_rev::SpecRev::ALL {
            let want = pcie_rev::oracle::applies(r.id(), rev);
            assert_eq!(c.count_at(r, rev) > 0, want, "{} at spec_rev {rev}", r.id());
            assert_eq!(c.rules_hit_at(rev).contains(&r), want, "{} at spec_rev {rev}", r.id());
            if want { on += 1 } else { off += 1 }
        }
    }
    assert!(on > 0 && off > 0);
    eprintln!("spec_rev sweep: {on} reported, {off} correctly off");
    eprintln!("negatives: {} rules, every one reported by its own scenario", Rule::ALL.len());
}

#[test]
fn rule_table_is_sane() {
    let mut ids: Vec<&str> = Rule::ALL.iter().map(|r| r.id()).collect();
    let n = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), n, "duplicate rule ids");
    for r in Rule::ALL {
        assert!(!r.cite().is_empty() && !r.text().is_empty());
        assert!(r.cite().contains("p.") || r.cite().starts_with("defined here") || r.cite().contains("pp."), "{} lacks a page citation: {}", r.id(), r.cite());
    }
}
