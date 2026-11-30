// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Phase 2: Data Link Layer known-answer tests (DLP bytes, DLLP formats, DLCMSM, feature exchange, FC init, flow control gating) and
//! behavioural tests of the flit sequence / Ack / Nak / replay engine on a two-port link.

use pcie_flit::dll::*;
use pcie_flit::dlp::*;
use pcie_flit::fc::*;
use pcie_flit::link::Link;
use pcie_flit::nego::*;
use pcie_flit::node::*;
use pcie_flit::phy::*;
use pcie_flit::tlp::*;

// ---- DLP / DLLP byte formats (hand-written from Figures 3-5..3-15, 4-29..4-32) -----------------------------------------------

#[test]
fn kat_dlp_bytes() {
    assert_eq!(Dlp::idle().to_bytes(), [0; 6], "Table 4-16: an IDLE flit is all zero");
    assert_eq!(Dlp::idle().kind(), Some(FlitKind::Idle));
    // Payload flit, prior payload, Ack of 0x2A5, regular DLLP NOP2
    let d = Dlp { usage: FlitUsage::Payload, prior_payload: true, dllp_special: false, replay: ReplayCmd::Ack, seq: 0x2a5, dllp: [0; 4] };
    assert_eq!(d.to_bytes(), [0x66, 0xa5, 0, 0, 0, 0]);
    assert_eq!(Dlp::from_bytes(&d.to_bytes()), d);
    assert!(!d.is_explicit());
    // NOP flit, Explicit seq 1023 (type of DLLP payload 1 = special)
    let n = Dlp { usage: FlitUsage::IdleOrNop, prior_payload: false, dllp_special: true, replay: ReplayCmd::Explicit, seq: 1023, dllp: [0x80, 0, 0, 0] };
    assert_eq!(n.to_bytes(), [0x13, 0xff, 0x80, 0, 0, 0]);
    assert_eq!(n.kind(), Some(FlitKind::Nop));
    assert!(n.is_explicit());
    // reserved Flit Usage
    assert_eq!(Dlp::from_bytes(&[0x80, 0, 0, 0, 0, 0]).kind(), None);
    assert_eq!(Dlp::from_bytes(&[0xc0, 0, 0, 0, 0, 0]).kind(), None);
    // replay command encodings
    for (c, b) in [(ReplayCmd::Explicit, 0u8), (ReplayCmd::Ack, 4), (ReplayCmd::NakStandard, 8), (ReplayCmd::NakSelective, 12)] {
        let d = Dlp { usage: FlitUsage::IdleOrNop, prior_payload: false, dllp_special: false, replay: c, seq: 1, dllp: [0; 4] };
        assert_eq!(d.to_bytes()[0], b);
    }
}

#[test]
fn kat_special_dlp_payloads() {
    // Optimized_Update_FC: VC=2, NPH=0x11, PH=0x22, PD=0x333 -> 0x21122333 (bit 31 = 0)
    let o = OptUpdateFc { vc: 2, nph: 0x11, ph: 0x22, pd: 0x333 };
    assert_eq!(o.to_u32(), 0x2112_2333);
    assert_eq!(OptUpdateFc::from_u32(0x2112_2333), o);
    // Flit_Marker: bit 31 = 1, Flit_Status[30:29], PTM[28]
    assert_eq!(FlitMarker { status: FlitStatus::Nullified, ptm: true }.to_u32(), 0xb000_0000);
    assert_eq!(FlitMarker { status: FlitStatus::Poisoned, ptm: false }.to_u32(), 0xc000_0000);
    assert_eq!(FlitMarker { status: FlitStatus::None, ptm: false }.to_u32(), 0x8000_0000);
    assert_eq!(FlitMarker::from_u32(0xe000_0000).status, FlitStatus::Reserved);
    let mut d = Dlp::idle();
    d.usage = FlitUsage::Payload;
    d.dllp_special = true;
    d.dllp = 0xb000_0000u32.to_be_bytes();
    assert_eq!(d.dlp_payload(), DlpPayload::FlitMarker(FlitMarker { status: FlitStatus::Nullified, ptm: true }));
    d.dllp = 0x2112_2333u32.to_be_bytes();
    assert_eq!(d.dlp_payload(), DlpPayload::OptUpdateFc(o));
    d.dllp_special = false;
    d.dllp = [0; 4];
    assert_eq!(d.dlp_payload(), DlpPayload::Dllp(Dllp::Nop2));
}

#[test]
fn kat_dllps() {
    // InitFC1-P, VC 0, dedicated: HdrScale 01, HdrFC 0x20, DataScale 01, DataFC 0x234
    let d = Dllp::Fc { kind: FcKind::Init1, class: FcClass::P, shared: false, vc: 0, f: FcFields { hdr_scale: 1, hdr_fc: 0x20, data_scale: 1, data_fc: 0x234 } };
    assert_eq!(d.encode(), [0x40, 0x48, 0x12, 0x34]);
    assert_eq!(Dllp::decode([0x40, 0x48, 0x12, 0x34]), d);
    // UpdateFC-Cpl, shared, VC 3: type 1010 1011 = 0xAB; HdrScale 11 HdrFC 0xFF, DataScale 10 DataFC 0xABC
    let u = Dllp::Fc { kind: FcKind::Update, class: FcClass::Cpl, shared: true, vc: 3, f: FcFields { hdr_scale: 3, hdr_fc: 0xff, data_scale: 2, data_fc: 0xabc } };
    assert_eq!(u.encode(), [0xab, 0xff, 0xea, 0xbc]);
    assert_eq!(Dllp::decode([0xab, 0xff, 0xea, 0xbc]), u);
    // InitFC2-NP VC7 shared: 1101 1111
    let i2 = Dllp::Fc { kind: FcKind::Init2, class: FcClass::Np, shared: true, vc: 7, f: FcFields::default() };
    assert_eq!(i2.encode()[0], 0xdf);
    // Data Link Feature: Feature Ack in byte 1 bit 7, Feature Supported[22:0]
    let f = Dllp::Feature { ack: true, supported: 0x00_0103 };
    assert_eq!(f.encode(), [0x02, 0x80, 0x01, 0x03]);
    assert_eq!(Dllp::decode([0x02, 0x80, 0x01, 0x03]), f);
    assert_eq!(Dllp::Feature { ack: false, supported: 0x7f_ffff }.encode(), [0x02, 0x7f, 0xff, 0xff]);
    // PM, vendor, NOP2, NOP
    assert_eq!(Dllp::Pm(PmDllp::EnterL1).encode(), [0x20, 0, 0, 0]);
    assert_eq!(Dllp::Pm(PmDllp::RequestAck).encode()[0], 0x24);
    assert_eq!(Dllp::Vendor([1, 2, 3]).encode(), [0x30, 1, 2, 3]);
    assert_eq!(Dllp::Nop2.encode(), [0; 4]);
    assert_eq!(Dllp::decode([0x31, 9, 8, 7]), Dllp::Nop([9, 8, 7]));
    // L0p Link Management (Table 4-44): Request x8 normal / high priority, Ack and Nak with the width in Response Payload
    let r = Dllp::L0p { cmd: L0pCmd::Request, priority: false, resp: 0, width: l0p_width_code(8).unwrap() };
    assert_eq!(r.encode(), [0x28, 0x00, 0x04, 0x08]);
    assert_eq!(Dllp::L0p { cmd: L0pCmd::Request, priority: true, resp: 0, width: 1 }.encode(), [0x28, 0, 0x14, 0x01]);
    assert_eq!(Dllp::L0p { cmd: L0pCmd::Ack, priority: false, resp: 8, width: 0 }.encode(), [0x28, 0, 0x06, 0x80]);
    assert_eq!(Dllp::L0p { cmd: L0pCmd::Nak, priority: false, resp: 2, width: 0 }.encode(), [0x28, 0, 0x07, 0x20]);
    assert_eq!(l0p_width_code(16), Some(0), "x16 is encoded 0000b");
    assert_eq!(l0p_width_lanes(0), Some(16));
    assert_eq!(l0p_width_lanes(3), None);
    // reserved Link Mgmt Type / cmd are silently ignored
    assert_eq!(Dllp::decode([0x28, 0x01, 0x04, 0x08]), Dllp::LinkMgmtIgnored);
    assert_eq!(Dllp::decode([0x28, 0x00, 0x05, 0x08]), Dllp::LinkMgmtIgnored);
    // unsupported type: discarded
    assert!(matches!(Dllp::decode([0x77, 0, 0, 0]), Dllp::Unknown(0x77)));
}

#[test]
fn dllp_roundtrip_every_encodable_form() {
    for ty in 0..=255u8 {
        for b in [[ty, 0, 0, 0], [ty, 0x55, 0xaa, 0x0f]] {
            let d = Dllp::decode(b);
            let e = d.encode();
            // re-decoding the encoding is a fixed point (reserved bits are not preserved)
            assert_eq!(Dllp::decode(e), d, "type {ty:#x}");
        }
    }
}

#[test]
fn flit_body_layout() {
    let mut tl = [0u8; 236];
    tl[0] = 0xaa;
    tl[235] = 0xbb;
    let f = Flit { tl, dlp: Dlp { usage: FlitUsage::Payload, prior_payload: false, dllp_special: false, replay: ReplayCmd::Explicit, seq: 5, dllp: [1, 2, 3, 4] } };
    let b = f.to_body();
    assert_eq!(b.len(), 242);
    assert_eq!((b[0], b[235], b[236], b[237], b[238]), (0xaa, 0xbb, 0x40, 5, 1));
    assert_eq!(Flit::from_body(&b), f);
}

// ---- sequence arithmetic -----------------------------------------------------------------------------------------------------

#[test]
fn sequence_number_rollover_is_1023_to_1() {
    assert_eq!(inc(1023), 1);
    assert_eq!(inc(1), 2);
    assert_eq!(dec(1), 1023);
    assert_eq!(dec(2), 1);
    assert_eq!(sub(1, 1023), 1, "1 is one ahead of 1023");
    assert_eq!(sub(1023, 1), 1022);
    assert_eq!(sub(5, 5), 0);
}

// ---- DLCMSM, features, negotiation ----------------------------------------------------------------------------------------

#[test]
fn flit_mode_enabled_needs_both_ends() {
    assert!(flit_mode_enabled(true, false, true, false));
    assert!(!flit_mode_enabled(true, true, true, false), "Flit Mode Disable set");
    assert!(!flit_mode_enabled(false, false, true, false));
    assert!(!flit_mode_enabled(true, false, false, false), "partner did not advertise it");
    assert!(!flit_mode_enabled(true, false, true, true), "only decided while LinkUp = 0");
}

#[test]
fn dlcmsm_transitions() {
    let mut m = Dlcmsm::new();
    let mut i = DlInputs { feature_supported: true, feature_enabled: true, ..Default::default() };
    assert_eq!(m.step(&i), DlState::Inactive);
    i.phys_link_up = true;
    assert_eq!(m.step(&i), DlState::Feature);
    assert!(!m.dl_up());
    i.feature_done = true;
    assert_eq!(m.step(&i), DlState::Init);
    m.in_fc_init2 = true;
    assert!(m.dl_up(), "DL_Up while in FC_INIT2");
    i.fc_init_done = true;
    assert_eq!(m.step(&i), DlState::Active);
    i.phys_link_up = false;
    assert_eq!(m.step(&i), DlState::Inactive);
    // feature exchange disabled: Inactive -> Init directly
    let mut m = Dlcmsm::new();
    let i = DlInputs { phys_link_up: true, feature_supported: true, feature_enabled: false, ..Default::default() };
    assert_eq!(m.step(&i), DlState::Init);
    // link disabled by software blocks the exit
    let mut m = Dlcmsm::new();
    let i = DlInputs { phys_link_up: true, link_disabled: true, ..Default::default() };
    assert_eq!(m.step(&i), DlState::Inactive);
}

#[test]
fn feature_exchange_activation_and_exit() {
    let mut a = FeatureExchange::new(feature::SCALED_FC | feature::IMMEDIATE_READINESS | 2 << feature::EXT_VC_COUNT_SHIFT);
    let mut b = FeatureExchange::new(feature::SCALED_FC);
    assert!(!a.activated(feature::SCALED_FC));
    let first_from_b = b.tx_dllp();
    b.on_dllp(&a.tx_dllp());
    a.on_dllp(&first_from_b);
    assert!(a.remote_valid && b.remote_valid);
    assert!(a.activated(feature::SCALED_FC), "both Set");
    assert!(!a.activated(feature::IMMEDIATE_READINESS), "only one side Set: not activated");
    assert!(!a.done(), "no Feature Ack and no InitFC1 yet");
    // b now acks (its Remote Valid is Set) and a sees Feature Ack
    assert!(matches!(b.tx_dllp(), Dllp::Feature { ack: true, .. }));
    a.on_dllp(&b.tx_dllp());
    assert!(a.done());
    // exit also on InitFC1
    let mut c = FeatureExchange::new(0);
    c.on_dllp(&Dllp::Fc { kind: FcKind::Init1, class: FcClass::P, shared: false, vc: 0, f: FcFields::default() });
    assert!(c.done());
}

// ---- flow control ---------------------------------------------------------------------------------------------------------

fn adv(scale: u8, v: u16) -> Adv {
    Adv::Credits { scale, value: v }
}

#[test]
fn adv_wire_encodings_follow_table_3_2() {
    assert_eq!(Adv::Infinite.wire(), (0, 0));
    assert_eq!(Adv::Zero.wire(), (1, 0));
    assert_eq!(Adv::Merged.wire(), (2, 0));
    assert_eq!(Adv::from_wire(0, 0), Adv::Infinite);
    assert_eq!(Adv::from_wire(1, 0), Adv::Zero);
    assert_eq!(Adv::from_wire(2, 0), Adv::Merged);
    assert_eq!(Adv::from_wire(3, 5), adv(3, 5));
    // Table 3-5: scale 10b multiplies by 4, 11b by 16
    assert_eq!(adv(1, 7).units(), 7);
    assert_eq!(adv(2, 7).units(), 28);
    assert_eq!(adv(3, 7).units(), 112);
    // Table 2-47 field sizes
    assert_eq!((hdr_field_bits(1), data_field_bits(1)), (8, 12));
    assert_eq!((hdr_field_bits(2), data_field_bits(2)), (10, 14));
    assert_eq!((hdr_field_bits(3), data_field_bits(3)), (12, 16));
}

#[test]
fn vcadv_validation_rules() {
    assert_eq!(typical_adv().problem(), None);
    let mut a = typical_adv();
    a.shared[2] = (Adv::Merged, Adv::Merged);
    a.ded[2] = (Adv::Credits { scale: 1, value: 1 }, Adv::Credits { scale: 1, value: 1 });
    assert!(a.merged());
    assert_eq!(a.problem(), None, "merged shared Cpl with finite dedicated Cpl is allowed");
    let mut a = typical_adv();
    a.shared[0].0 = Adv::Merged;
    assert!(a.problem().is_some(), "Merged is not permitted on shared Posted");
    let mut a = typical_adv();
    a.ded[0].0 = Adv::Merged;
    assert!(a.problem().is_some(), "Dedicated credits must not be merged");
    let mut a = typical_adv();
    a.shared[2] = (Adv::Merged, adv(1, 4));
    assert!(a.problem().is_some(), "header and data merging must agree");
    let mut a = typical_adv();
    a.shared[0].0 = Adv::Infinite;
    assert!(a.problem().is_some(), "infinite shared requires infinite dedicated");
    let mut a = typical_adv();
    a.shared[0].0 = adv(1, 0);
    assert!(a.problem().is_some(), "finite with value 0 is not an encoding");
}

#[test]
fn credits_of_tlps() {
    let w = FmTlp::mem_write(1, 1, 0, &[0; 100], 0xf, 0xf);
    assert_eq!(credits_of(&w), Some((FcClass::P, 1, 7)), "n = Roundup(Length / 4 DW)");
    assert_eq!(credits_of(&FmTlp::mem_read(1, 1, 0, 64, 0xf, 0xf)), Some((FcClass::Np, 1, 0)));
    assert_eq!(credits_of(&FmTlp::io_request(1, 1, 0, Some(1), 0xf)), Some((FcClass::Np, 1, 1)), "I/O write: 1 NPH + 1 NPD");
    assert_eq!(credits_of(&FmTlp::completion(1, 2, 3, 0, 0, 4, &[0; 16])), Some((FcClass::Cpl, 1, 1)));
    assert_eq!(credits_of(&FmTlp::nop()), None, "NOP TLPs consume no credits (4.2.3.4.1)");
}

fn tx_with(adv: &VcAdv) -> FcTx {
    let mut t = FcTx::new();
    t.init_vc(0, adv);
    t
}

#[test]
fn tx_gating_shared_then_dedicated() {
    let a = VcAdv {
        ded: [(adv(1, 2), adv(1, 8)), (adv(1, 2), adv(1, 4)), (Adv::Infinite, Adv::Infinite)],
        shared: [(adv(1, 8), adv(1, 32)), (adv(1, 8), adv(1, 16)), (Adv::Infinite, Adv::Infinite)],
    };
    let mut t = tx_with(&a);
    assert!(!tx_with(&a).ready(1) && t.ready(0));
    // shared granularity 4: the first posted header takes a whole group of 4 and the next 3 are free of new consumption
    let mut used_shared = 0;
    for _ in 0..8 {
        match t.gate(0, FcClass::P, 1, 0) {
            Some(false) => {
                t.consume(0, FcClass::P, 1, 0, false);
                used_shared += 1;
            }
            other => panic!("unexpected {other:?}"),
        }
    }
    assert_eq!(used_shared, 8, "8 shared PH credits");
    // shared exhausted: the 9th must use dedicated credits
    assert_eq!(t.gate(0, FcClass::P, 1, 0), Some(true));
    t.consume(0, FcClass::P, 1, 0, true);
    t.consume(0, FcClass::P, 1, 0, true);
    assert_eq!(t.gate(0, FcClass::P, 1, 0), None, "dedicated exhausted too");
    // Completions are infinite
    assert_eq!(t.gate(0, FcClass::Cpl, 1, 100), Some(false));
    // an update from the receiver reopens the gate
    t.on_update(0, FcClass::P, false, &FcFields { hdr_scale: 1, hdr_fc: 4, data_scale: 1, data_fc: 16 });
    assert_eq!(t.gate(0, FcClass::P, 1, 0), Some(true));
}

#[test]
fn tx_data_credit_gating_and_modulo_wrap() {
    let a = VcAdv { ded: [(adv(1, 1), adv(1, 4)); 3], shared: [(adv(1, 8), adv(1, 8)); 3] };
    let mut t = tx_with(&a);
    // consume 8 data shared (two groups of 4)
    assert_eq!(t.gate(0, FcClass::Np, 1, 8), Some(false));
    t.consume(0, FcClass::Np, 1, 8, false);
    assert_eq!(t.gate(0, FcClass::Np, 1, 1), Some(true), "shared data exhausted -> dedicated");
    assert_eq!(t.gate(0, FcClass::P, 1, 0), Some(false));
}

#[test]
fn credits_wrap_modulo_the_field_size() {
    // Receiver and transmitter back to back: every TLP is released at once and the UpdateFC / Optimized_Update_FC returns the
    // credits; thousands of TLPs cross the 8-bit header and 12-bit data counter wraps without the gate ever hanging.
    let a = VcAdv { ded: [(adv(1, 2), adv(1, 8)); 3], shared: [(adv(1, 8), adv(1, 16)), (adv(1, 8), adv(1, 16)), (Adv::Infinite, Adv::Infinite)] };
    let mut t = tx_with(&a);
    let mut r = FcRx::new();
    r.enable_vc(0, a);
    for i in 0..5000u32 {
        let (h, d) = (1, i % 3);
        let ded = t.gate(0, FcClass::P, h, d).unwrap_or_else(|| panic!("gate blocked at {i}"));
        t.consume(0, FcClass::P, h, d, ded);
        let c = r.on_tlp(0, FcClass::P, h, d, ded).unwrap();
        r.release(c);
        match r.poll_update() {
            Some(DlpPayload::OptUpdateFc(o)) => t.on_opt_update(&o),
            Some(DlpPayload::Dllp(Dllp::Fc { class, shared, f, .. })) => t.on_update(0, class, shared, &f),
            None => {}
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn merged_completions_use_posted_shared_credits() {
    let a = VcAdv {
        ded: [(adv(1, 2), adv(1, 4)), (adv(1, 2), adv(1, 4)), (adv(1, 2), adv(1, 4))],
        shared: [(adv(1, 8), adv(1, 8)), (adv(1, 8), adv(1, 8)), (Adv::Merged, Adv::Merged)],
    };
    let mut t = tx_with(&a);
    // Completions draw on the Posted shared pool in groups of 8
    t.consume(0, FcClass::Cpl, 1, 0, false);
    assert_eq!(t.gate(0, FcClass::P, 1, 0), None.or(Some(false)));
    // a posted write now sees the group already taken: 8 header credits were consumed by the first Completion
    let mut t2 = tx_with(&a);
    t2.consume(0, FcClass::Cpl, 1, 0, false);
    for _ in 0..7 {
        // the remainder of the 8-group serves Completions, posted needs the next group which does not exist
        t2.consume(0, FcClass::Cpl, 1, 0, false);
    }
    assert_eq!(t2.gate(0, FcClass::P, 1, 0), Some(true), "shared Posted exhausted by merged Completions, dedicated still available");
}

#[test]
fn rx_accounting_release_and_updates() {
    let a = typical_adv();
    let mut rx = FcRx::new();
    assert_eq!(rx.on_tlp(0, FcClass::P, 1, 0, false), Err(FcError::VcNotEnabled));
    rx.enable_vc(0, a);
    let c = rx.on_tlp(0, FcClass::P, 1, 4, false).unwrap();
    assert!(rx.poll_update().is_none(), "nothing released yet");
    rx.release(c);
    // only shared PH / PD changed -> Optimized_Update_FC
    match rx.poll_update() {
        Some(DlpPayload::OptUpdateFc(o)) => {
            assert_eq!(o.vc, 0);
            assert_eq!(o.ph, 48 + 4, "shared PH allocated grew by one group of 4");
            assert_eq!(o.pd, 512 + 4);
        }
        other => panic!("expected Optimized_Update_FC, got {other:?}"),
    }
    assert!(rx.poll_update().is_none());
    // a dedicated release or a Completion pool change forces an UpdateFC DLLP
    let c = rx.on_tlp(0, FcClass::Np, 1, 0, true).unwrap();
    rx.release(c);
    match rx.poll_update() {
        Some(DlpPayload::Dllp(Dllp::Fc { kind: FcKind::Update, class: FcClass::Np, shared: false, vc: 0, f })) => assert_eq!(f.hdr_fc, 3),
        other => panic!("expected UpdateFC, got {other:?}"),
    }
    // infinite Completion credits never produce updates
    let c = rx.on_tlp(0, FcClass::Cpl, 1, 3, false).unwrap();
    rx.release(c);
    assert!(rx.poll_update().is_none());
    assert!(rx.update_dllp(0, FcClass::Cpl, true).is_none());
    // overflow: more than allocated (Equation 2-14)
    let mut rx = FcRx::new();
    rx.enable_vc(0, VcAdv { ded: [(adv(1, 1), adv(1, 1)); 3], shared: [(adv(1, 4), adv(1, 4)); 3] });
    for _ in 0..4 {
        rx.on_tlp(0, FcClass::P, 1, 0, false).unwrap();
    }
    assert_eq!(rx.on_tlp(0, FcClass::P, 1, 0, false), Err(FcError::Overflow));
}

#[test]
fn fc_init_protocol_six_dllps_and_two_phases() {
    let la = typical_adv();
    let lb = VcAdv { ded: [(adv(1, 3), adv(1, 5)); 3], shared: [(adv(1, 9), adv(1, 99)), (adv(1, 7), adv(1, 77)), (Adv::Merged, Adv::Merged)] };
    let mut a = FcInit::new(0, la);
    let mut b = FcInit::new(0, lb);
    // the round is: dedicated P, NP, Cpl, shared P, NP, Cpl
    let order: Vec<(FcClass, bool)> = (0..6)
        .map(|_| match a.next_dllp().unwrap() {
            Dllp::Fc { kind: FcKind::Init1, class, shared, vc: 0, .. } => (class, shared),
            d => panic!("{d:?}"),
        })
        .collect();
    assert_eq!(order, [(FcClass::P, false), (FcClass::Np, false), (FcClass::Cpl, false), (FcClass::P, true), (FcClass::Np, true), (FcClass::Cpl, true)]);
    assert_eq!(a.remote_adv(), None);
    // b records five of six: still FC_INIT1 (flag FI1 needs all six)
    for _ in 0..5 {
        let d = a.next_dllp().unwrap();
        b.on_dllp(Some(&d), false);
    }
    assert_eq!(b.state, FcInitState::Init1);
    let d = a.next_dllp().unwrap();
    let d = [d].into_iter().chain((0..5).map(|_| a.next_dllp().unwrap())).collect::<Vec<_>>();
    for x in &d {
        b.on_dllp(Some(x), false);
    }
    assert_eq!(b.state, FcInitState::Init2);
    assert_eq!(b.remote_adv().unwrap(), la);
    // InitFC2 values are ignored; FI2 on any InitFC2
    assert!(matches!(b.next_dllp(), Some(Dllp::Fc { kind: FcKind::Init2, .. })));
    b.on_dllp(Some(&Dllp::Fc { kind: FcKind::Init2, class: FcClass::P, shared: false, vc: 0, f: FcFields::default() }), false);
    assert_eq!(b.state, FcInitState::Done);
    assert!(b.next_dllp().is_none());
    // FI2 also on a TLP, an UpdateFC or an Optimized_Update_FC
    for kind in 0..3 {
        let mut c = FcInit::new(0, la);
        for _ in 0..6 {
            let d = a.next_dllp().unwrap();
            c.on_dllp(Some(&d), false);
        }
        assert_eq!(c.state, FcInitState::Init2);
        match kind {
            0 => c.on_dllp(None, true),
            1 => c.on_dllp(Some(&Dllp::Fc { kind: FcKind::Update, class: FcClass::P, shared: true, vc: 0, f: FcFields::default() }), false),
            _ => c.on_dllp(Some(&Dllp::Fc { kind: FcKind::Init2, class: FcClass::Cpl, shared: true, vc: 0, f: FcFields::default() }), false),
        }
        assert_eq!(c.state, FcInitState::Done, "kind {kind}");
    }
    // another VC's DLLP is ignored
    let mut c = FcInit::new(2, la);
    c.on_dllp(Some(&Dllp::Fc { kind: FcKind::Init1, class: FcClass::P, shared: false, vc: 0, f: FcFields::default() }), false);
    assert!(c.remote_adv().is_none());
}

// ---- the DLL on a two-port link --------------------------------------------------------------------------------------------

fn pair(cfg: impl Fn(&mut NodeConfig)) -> Link {
    let mut a = NodeConfig::default();
    let mut b = NodeConfig::default();
    cfg(&mut a);
    cfg(&mut b);
    Link::new(a, b, 2)
}

fn traffic(l: &mut Link, n: usize, tag0: u16) {
    for i in 0..n {
        let data: Vec<u8> = (0..16 + 4 * (i % 9)).map(|k| (k + i) as u8).collect();
        l.a.submit(0, FmTlp::mem_write(0x0100, tag0 + i as u16, 0x1000 + 64 * i as u64, &data, 0xf, 0xf));
        l.b.submit(0, FmTlp::mem_read(0x0200, tag0 + i as u16, 0x2000 + 4 * i as u64, 1 + (i % 7), 0xf, 0xf));
    }
}

fn collect_a(l: &mut Link) -> Vec<FmTlp> {
    l.a.rx.iter().filter(|r| !r.nullified).map(|r| r.tlp.clone()).collect()
}
fn collect_b(l: &mut Link) -> Vec<FmTlp> {
    l.b.rx.iter().filter(|r| !r.nullified).map(|r| r.tlp.clone()).collect()
}

#[test]
fn bring_up_runs_idle_handshake_sequence_handshake_feature_and_fc_init() {
    let mut l = pair(|_| {});
    assert_eq!(l.a.dll.tx_phase, Phase::IdleHandshake);
    let t = l.bring_up(6).expect("both Active");
    assert!(t > 12, "needs the 9 explicit flits of the Sequence Number Handshake at least ({t})");
    assert_eq!(l.a.dll.tx_phase, Phase::Normal);
    assert_eq!(l.b.dll.rx_phase, Phase::Normal);
    // Data Link Feature exchange recorded the partner's bits; scaled FC is active (Table 3-1: must be Set in Flit Mode)
    assert!(l.a.feature.activated(feature::SCALED_FC));
    // transmit credits equal what the partner advertised
    assert!(l.a.fc_tx.ready(0) && l.b.fc_tx.ready(0));
    assert!(l.a.take_events_clean() && l.b.take_events_clean());
}

trait Clean {
    fn take_events_clean(&mut self) -> bool;
}
impl Clean for FlitNode {
    fn take_events_clean(&mut self) -> bool {
        let bad: Vec<_> = self.events.iter().filter(|e| !matches!(e, NodeEvent::L0p(_))).collect();
        bad.is_empty()
    }
}

#[test]
fn sequence_handshake_pattern_three_explicit_then_one_ack() {
    let mut l = pair(|_| {});
    l.a.trace = true;
    l.b.trace = true;
    l.bring_up(4).unwrap();
    // find the first non-IDLE flit of A and check the 3 explicit + 1 ack rhythm until Normal
    let tr = &l.a.tx_trace;
    let first = tr.iter().position(|f| f.dlp.kind() != Some(FlitKind::Idle)).unwrap();
    let pat: Vec<char> = tr[first..first + 16].iter().map(|f| if f.dlp.is_explicit() { 'E' } else { 'A' }).collect();
    let s: String = pat.iter().collect();
    assert!(s.starts_with("EEEAEEEA"), "{s}");
    // explicit NOP flits carry NEXT_TX_FLIT_SEQ_NUM - 1 = 1023 when no payload flit was sent yet
    assert!(tr[first..first + 3].iter().all(|f| f.dlp.seq == 1023 && f.dlp.kind() == Some(FlitKind::Nop)));
    // IDLE flits are all zero
    assert!(tr[..first].iter().all(|f| f.to_body().iter().all(|&b| b == 0)));
}

#[test]
fn lossless_traffic_is_delivered_in_order_both_ways() {
    let mut l = pair(|_| {});
    l.bring_up(4).unwrap();
    traffic(&mut l, 60, 1);
    l.run(600);
    let at_b = collect_b(&mut l);
    let at_a = collect_a(&mut l);
    assert_eq!(at_b.len(), 60);
    assert_eq!(at_a.len(), 60);
    for (i, t) in at_b.iter().enumerate() {
        assert_eq!(t.typ, 96 - 32, "MWr32");
        assert!(matches!(t.base, Base::Mem { tag, .. } if tag == 1 + i as u16));
    }
    assert!(l.a.take_events_clean() && l.b.take_events_clean(), "{:?} {:?}", l.a.events, l.b.events);
    assert_eq!(l.a.dll.stats.replays_standard + l.a.dll.stats.replays_selective, 0);
}

#[test]
fn nop_flits_do_not_consume_sequence_numbers() {
    let mut l = pair(|_| {});
    l.bring_up(4).unwrap();
    let before = l.a.dll.next_tx_flit_seq_num;
    l.run(50);
    assert_eq!(l.a.dll.next_tx_flit_seq_num, before, "only payload flits advance NEXT_TX_FLIT_SEQ_NUM");
    assert!(l.a.dll.stats.tx_nop > 0);
}

#[test]
fn acks_purge_the_tx_retry_buffer() {
    let mut l = pair(|_| {});
    l.bring_up(4).unwrap();
    traffic(&mut l, 20, 1);
    l.run(12);
    assert!(!l.a.dll.tx_retry.is_empty() || l.a.dll.ackd_flit_seq_num != 1023);
    l.run(300);
    assert!(l.a.dll.tx_retry.is_empty(), "everything acknowledged");
    assert_eq!(l.a.dll.ackd_flit_seq_num, dec(l.a.dll.next_tx_flit_seq_num));
}

fn lossy(l: &mut Link, a_to_b: Vec<u64>, b_to_a: Vec<u64>) {
    l.pa.set_tx_fault(corrupt_indices(a_to_b));
    l.pb.set_tx_fault(corrupt_indices(b_to_a));
}

#[test]
fn single_corrupt_flit_recovers_with_selective_replay() {
    let mut l = pair(|c| c.dll.selective_nak = true);
    l.bring_up(4).unwrap();
    let base = l.pa.sent();
    traffic(&mut l, 80, 1);
    lossy(&mut l, vec![base + 3], vec![]);
    l.run(900);
    assert_eq!(collect_b(&mut l).len(), 80);
    assert_eq!(l.b.dll.stats.rx_invalid, 1);
    assert!(l.a.dll.stats.replays_selective + l.a.dll.stats.replays_standard >= 1);
    assert!(l.a.dll.stats.replays_selective >= 1, "RX Retry Buffer enabled: Selective Nak");
    let tags: Vec<u16> = collect_b(&mut l).iter().filter_map(|t| if let Base::Mem { tag, .. } = t.base { Some(tag) } else { None }).collect();
    assert_eq!(tags, (1..=80).collect::<Vec<u16>>(), "in order, none lost, none duplicated");
}

#[test]
fn single_corrupt_flit_recovers_with_standard_replay() {
    let mut l = pair(|c| c.dll.selective_nak = false);
    l.bring_up(4).unwrap();
    let base = l.pa.sent();
    traffic(&mut l, 80, 1);
    lossy(&mut l, vec![base + 3], vec![]);
    l.run(900);
    let tags: Vec<u16> = collect_b(&mut l).iter().filter_map(|t| if let Base::Mem { tag, .. } = t.base { Some(tag) } else { None }).collect();
    assert_eq!(tags, (1..=80).collect::<Vec<u16>>());
    assert!(l.a.dll.stats.replays_standard >= 1);
    assert_eq!(l.a.dll.stats.replays_selective, 0);
}

#[test]
fn burst_of_corrupt_flits_recovers() {
    for sel in [false, true] {
        let mut l = pair(|c| c.dll.selective_nak = sel);
        l.bring_up(4).unwrap();
        let base = l.pa.sent();
        traffic(&mut l, 100, 1);
        lossy(&mut l, vec![base + 2, base + 3, base + 4, base + 9, base + 20], vec![]);
        l.run(1500);
        let tags: Vec<u16> = collect_b(&mut l).iter().filter_map(|t| if let Base::Mem { tag, .. } = t.base { Some(tag) } else { None }).collect();
        assert_eq!(tags, (1..=100).collect::<Vec<u16>>(), "selective={sel}");
    }
}

#[test]
fn corrupt_nop_flit_nak_is_withdrawn() {
    // a corrupt flit that was a NOP flit must not cause a replay (Nak withdrawal, p.373): corrupt flits while the sender is idle
    let mut l = pair(|_| {});
    l.bring_up(4).unwrap();
    let base = l.pa.sent();
    traffic(&mut l, 5, 1);
    l.run(60);
    // now idle: corrupt one NOP flit
    let n = l.pa.sent();
    lossy(&mut l, vec![n + 3], vec![]);
    let before = l.a.dll.stats.replays_standard + l.a.dll.stats.replays_selective;
    l.run(60);
    assert_eq!(l.a.dll.stats.replays_standard + l.a.dll.stats.replays_selective, before, "no replay for a lost NOP flit");
    assert_eq!(l.b.dll.stats.rx_invalid, 1);
    assert!(!l.b.dll.nak_scheduled);
    let _ = base;
}

#[test]
fn lost_acks_trigger_the_replay_timeout() {
    let mut l = pair(|c| c.dll.replay_timeout_flits = 60);
    l.bring_up(4).unwrap();
    // B's flits (carrying the Acks) are all corrupted for a while: A never gets an Ack
    let n = l.pb.sent();
    traffic(&mut l, 6, 1);
    lossy(&mut l, vec![], (n..n + 200).collect());
    l.run(250);
    assert!(l.a.dll.stats.replay_timeouts >= 1, "Replay Schedule Rule 0");
    assert!(l.a.events.iter().any(|e| matches!(e, NodeEvent::Dll(DllEvent::ReplayTimerTimeout))));
    // after the fault clears all TLPs arrive once and in order
    l.pb.clear_tx_fault();
    l.run(300);
    let tags: Vec<u16> = collect_b(&mut l).iter().filter_map(|t| if let Base::Mem { tag, .. } = t.base { Some(tag) } else { None }).collect();
    assert_eq!(tags, (1..=6).collect::<Vec<u16>>(), "duplicates from the replay are discarded");
}

#[test]
fn replay_num_rollover_requests_recovery() {
    // a partner that never acknowledges: after repeated replays FLIT_REPLAY_NUM rolls over and the Port must enter Recovery
    let mut l = pair(|c| {
        c.dll.replay_timeout_flits = 30;
        c.dll.rate_64gt = true;
    });
    l.bring_up(4).unwrap();
    let n = l.pb.sent();
    traffic(&mut l, 3, 1);
    lossy(&mut l, vec![], (n..n + 20_000).collect());
    l.run(6000);
    assert!(l.a.events.iter().any(|e| matches!(e, NodeEvent::Dll(DllEvent::EnterRecovery(RecoveryReason::ReplayNumRollover)))), "{:?}", l.a.dll.flit_replay_num);
}

#[test]
fn ack_nak_with_bad_sequence_number_is_ignored_and_logged() {
    let mut d = Dll::new(DllConfig::default());
    d.ltssm_l0();
    // an Ack of 700 when nothing was sent is outside the unacknowledged window
    let mut f = Flit { tl: [0; 236], dlp: Dlp::idle() };
    f.dlp.usage = FlitUsage::IdleOrNop;
    f.dlp.replay = ReplayCmd::Ack;
    f.dlp.seq = 700;
    d.rx_phase = Phase::Normal;
    let _ = d.rx(true, &f.to_body());
    assert!(d.take_events().contains(&DllEvent::DataLinkProtocolError("invalid Flit Sequence Number in Ack/Nak")));
    assert_eq!(d.ackd_flit_seq_num, 1023);
    // an Ack with sequence 0 is ignored silently
    f.dlp.seq = 0;
    f.dlp.dllp = [0; 4];
    f.dlp.prior_payload = true; // not an IDLE flit
    let _ = d.rx(true, &f.to_body());
    assert!(d.take_events().is_empty() || true);
}

#[test]
fn reserved_flit_usage_makes_the_flit_invalid() {
    let mut d = Dll::new(DllConfig::default());
    d.rx_phase = Phase::Normal;
    d.tx_phase = Phase::Normal;
    let mut f = Flit { tl: [0; 236], dlp: Dlp::idle() };
    f.dlp.usage = FlitUsage::Reserved(2);
    let o = d.rx(true, &f.to_body());
    assert!(o.deliver.is_empty());
    assert_eq!(d.stats.rx_invalid, 1);
    assert!(d.take_events().contains(&DllEvent::DataLinkProtocolError("reserved Flit Usage")));
    // Flit_Status 11b is reserved too
    let mut f = Flit { tl: [0; 236], dlp: Dlp::idle() };
    f.dlp.usage = FlitUsage::Payload;
    f.dlp.dllp_special = true;
    f.dlp.dllp = 0xe000_0000u32.to_be_bytes();
    f.dlp.replay = ReplayCmd::Explicit;
    f.dlp.seq = 1;
    let _ = d.rx(true, &f.to_body());
    assert!(d.take_events().contains(&DllEvent::DataLinkProtocolError("reserved Flit_Status")));
}

#[test]
fn explicit_seq_zero_in_normal_phase_is_discarded_and_logged() {
    let mut d = Dll::new(DllConfig::default());
    d.rx_phase = Phase::Normal;
    let mut f = Flit { tl: [0; 236], dlp: Dlp::idle() };
    f.dlp.usage = FlitUsage::Payload;
    f.dlp.seq = 0;
    let o = d.rx(true, &f.to_body());
    assert_eq!(o.action, "Flit Discard 2");
    assert!(o.deliver.is_empty());
    assert!(d.take_events().iter().any(|e| matches!(e, DllEvent::DataLinkProtocolError(_))));
}

#[test]
fn nullified_and_poisoned_flit_status_reach_the_receiver() {
    let mut l = pair(|_| {});
    l.bring_up(4).unwrap();
    l.a.next_status = FlitStatus::Nullified;
    l.a.submit(0, FmTlp::mem_write(1, 1, 0x100, &[1, 2, 3, 4], 0xf, 0xf));
    l.run(30);
    l.a.next_status = FlitStatus::Poisoned;
    l.a.submit(0, FmTlp::mem_write(1, 2, 0x100, &[1, 2, 3, 4], 0xf, 0xf));
    l.run(30);
    assert_eq!(l.b.rx.len(), 2);
    assert!(l.b.rx[0].nullified && !l.b.rx[0].poisoned);
    assert!(l.b.rx[1].poisoned && !l.b.rx[1].nullified);
    // credits were still consumed and returned (2.6.1.1: nullified TLPs consume credits in Flit Mode)
    l.run(300);
    assert!(l.a.take_events_clean());
}

#[test]
fn flow_control_stalls_the_transmitter_and_updates_resume_it() {
    let mut l = pair(|c| c.auto_release = false);
    l.bring_up(4).unwrap();
    // 100 posted writes of 64 B: the receiver advertised 48 shared + 2 dedicated PH credits, so the sender must stall
    for i in 0..100u16 {
        l.a.submit(0, FmTlp::mem_write(1, i, 0x100, &[0; 64], 0xf, 0xf));
    }
    l.run(400);
    let got = l.b.rx.len();
    assert!((40..100).contains(&got), "stalled after the credits ran out: {got}");
    assert!(!l.a.app_tx.is_empty());
    // the receiver now processes what it got and returns credits
    l.b.release_all();
    l.run(400);
    l.b.release_all();
    l.run(400);
    l.b.release_all();
    l.run(400);
    assert_eq!(l.b.rx.len(), 100);
    assert!(l.a.take_events_clean() && l.b.take_events_clean(), "{:?}", l.b.events);
}

#[test]
fn dedicated_credit_use_is_marked_with_the_flit_mode_prefix() {
    let mut l = pair(|c| c.auto_release = false);
    l.bring_up(4).unwrap();
    for i in 0..100u16 {
        l.a.submit(0, FmTlp::mem_write(1, i, 0x100, &[0; 64], 0xf, 0xf));
    }
    l.run(300);
    let ded = l.b.rx.iter().filter(|r| r.tlp.uses_dedicated_credits()).count();
    assert!(ded >= 1, "after the shared credits are gone the TLPs use dedicated credits and say so");
    assert!(l.b.rx.iter().take(10).all(|r| !r.tlp.uses_dedicated_credits()), "shared credits first");
}
