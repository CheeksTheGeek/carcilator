// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! DP++ dual-mode devices and cable adaptors (DP-E1 .. DP-E8; the Interoperability Guideline 1.1, see `dp::dual`): the adaptor ID on the I2C bus, the E-DDC EDID behind it, the
//! discovery of a source and a sink, the voltage and capacitance limits to their last good value, the pin mapping and the DP_PWR user detection table.

use dp::Rule;
use dp::dual::*;
use periph::i2c::controller::{Bus, Controller, ControllerCfg, Txn};
use std::collections::BTreeSet;

const NS: u64 = 1_000;

/// Run `txns` against the adaptor's DDC pins; the result of each transaction.
fn ddc(kind: Adaptor, fault: bool, txns: Vec<Txn>) -> Vec<periph::i2c::controller::TxnResult> {
    let edid: Vec<u8> = (0..128u32).map(|i| (i * 3) as u8).collect();
    ddc_dev(AdaptorDdc::new(kind, fault, &edid), txns)
}

fn ddc_dev(mut dev: AdaptorDdc, txns: Vec<Txn>) -> Vec<periph::i2c::controller::TxnResult> {
    let mut ctrl = Controller::new(ControllerCfg::standard());
    let n = txns.len();
    for t in txns {
        ctrl.push(t);
    }
    let mut bus = Bus::default();
    let mut t = 0u64;
    let mut out = vec![];
    for _ in 0..4_000_000 {
        for _ in 0..4 {
            let c = ctrl.eval(t, bus);
            let s = dev.eval(t, bus);
            bus = Bus { scl: !(c.scl_lo || s.scl_lo), sda: !(c.sda_lo || s.sda_lo) };
        }
        if ctrl.results.len() >= n && ctrl.idle() {
            out = ctrl.results.clone();
            break;
        }
        t += 500 * NS;
    }
    out
}

fn rules(c: &DmChk) -> BTreeSet<Rule> {
    c.viol.iter().map(|v| v.0).collect()
}

#[test]
fn the_id_is_dp_hdmi_adaptor_04() {
    assert_eq!(&ID[..15], b"DP-HDMI ADAPTOR");
    assert_eq!(ID[15], 0x04);
    assert_eq!(ID, [0x44, 0x50, 0x2d, 0x48, 0x44, 0x4d, 0x49, 0x20, 0x41, 0x44, 0x41, 0x50, 0x54, 0x4f, 0x52, 0x04], "Table 5-1");
    assert_eq!(ID_ADDR7 << 1, 0x80, "device address 80h / 81h on the wire");
}

#[test]
fn an_hdmi_adaptor_returns_the_id_at_80h() {
    let r = ddc(Adaptor::Hdmi, false, vec![Txn::read(ID_ADDR7, 16)]);
    assert_eq!(r[0].data, ID.to_vec());
    assert!(!r[0].nacked);
}

#[test]
fn a_dvi_adaptor_does_not_answer_at_80h() {
    let r = ddc(Adaptor::Dvi, false, vec![Txn::read(ID_ADDR7, 16)]);
    assert!(r[0].nacked, "{:?}", r[0]);
}

#[test]
fn the_edid_behind_the_adaptor_is_still_reachable() {
    // E-DDC: offset write then read at A0h / A1h (7-bit 50h)
    let r = ddc(Adaptor::Hdmi, false, vec![Txn::write_read(0x50, &[8], 4), Txn::read(ID_ADDR7, 16)]);
    assert_eq!(r[0].data, vec![24, 27, 30, 33], "EDID bytes 8 .. 11");
    assert_eq!(r[1].data, ID.to_vec());
}

fn id_checked(kind: Adaptor, fault: bool) -> BTreeSet<Rule> {
    let r = ddc(kind, fault, vec![Txn::read(ID_ADDR7, 16)]);
    let mut c = DmChk::new(Some(kind));
    c.id_read(0, !r[0].nacked, &r[0].data);
    rules(&c)
}

#[test]
fn the_id_rule_on_the_bus() {
    assert!(id_checked(Adaptor::Hdmi, false).is_empty());
    assert!(id_checked(Adaptor::Dvi, false).is_empty());
    assert_eq!(id_checked(Adaptor::Hdmi, true), [Rule::DmAdaptorId].into_iter().collect(), "a wrong ID byte");
    assert_eq!(id_checked(Adaptor::Dvi, true), [Rule::DmAdaptorId].into_iter().collect(), "the ID on a DVI adaptor");
    // a read that is not acknowledged is a missing ID of an HDMI adaptor
    let mut c = DmChk::new(Some(Adaptor::Hdmi));
    c.id_read(0, false, &[]);
    assert_eq!(rules(&c), [Rule::DmAdaptorId].into_iter().collect());
    // every byte of the ID counts
    for i in 0..16 {
        let mut d = ID;
        d[i] ^= 1;
        let mut c = DmChk::new(Some(Adaptor::Hdmi));
        c.id_read(0, true, &d);
        assert_eq!(rules(&c), [Rule::DmAdaptorId].into_iter().collect(), "byte {i}");
    }
}

#[test]
fn source_discovery_follows_ca_det() {
    // an adaptor plugged (CA_DET low): DDC enabled, AUX disabled, then the ID is read and HDMI is output
    let mut c = DmChk::new(Some(Adaptor::Hdmi));
    c.enables(0, false, false);
    c.ca_det(1, ca_det_mv(true));
    c.enables(2, true, false);
    c.id_read(3, true, &ID);
    c.mode(4, Mode::Hdmi);
    assert!(c.viol.is_empty(), "{:?}", c.viol);
    // no adaptor: AUX enabled, DDC disabled, DisplayPort mode
    let mut c = DmChk::new(None);
    c.ca_det(0, ca_det_mv(false));
    c.enables(1, false, true);
    c.mode(2, Mode::Dp);
    assert!(c.viol.is_empty());
    // DVI mode of a source behind a DVI adaptor: no ID, no HDMI
    let mut c = DmChk::new(Some(Adaptor::Dvi));
    c.ca_det(0, ca_det_mv(true));
    c.enables(1, true, false);
    c.id_read(2, false, &[]);
    c.mode(3, Mode::Dvi);
    assert!(c.viol.is_empty());
}

#[test]
fn ddc_and_aux_are_never_enabled_together_nor_against_ca_det() {
    let go = |plugged: Option<bool>, ddc: bool, aux: bool| {
        let mut c = DmChk::new(None);
        if let Some(p) = plugged {
            c.ca_det(0, ca_det_mv(p));
        }
        c.enables(1, ddc, aux);
        rules(&c)
    };
    let e2: BTreeSet<Rule> = [Rule::DmRouting].into_iter().collect();
    assert_eq!(go(None, true, true), e2);
    assert_eq!(go(Some(true), true, true), e2);
    assert_eq!(go(Some(true), false, true), e2, "AUX CH enabled with an adaptor plugged");
    assert_eq!(go(Some(false), true, false), e2, "DDC enabled without an adaptor");
    assert!(go(Some(true), true, false).is_empty() && go(Some(false), false, true).is_empty() && go(None, false, false).is_empty());
    // the mode against CA_DET
    let mut c = DmChk::new(None);
    c.ca_det(0, ca_det_mv(true));
    c.mode(1, Mode::Dp);
    assert_eq!(rules(&c), e2);
}

#[test]
fn ca_det_thresholds_are_exact() {
    // below VIL (800 mV) plugged, above VIH (2000 mV) not plugged, in between undecided
    let plugged = |mv: u64| {
        let mut c = DmChk::new(None);
        c.ca_det(0, mv);
        c.enables(1, false, true);
        !c.viol.is_empty()
    };
    assert!(plugged(799) && !plugged(800), "VIL");
    assert!(!plugged(2001), "above VIH: not plugged");
    let unplugged_ddc = |mv: u64| {
        let mut c = DmChk::new(None);
        c.ca_det(0, mv);
        c.enables(1, true, false);
        !c.viol.is_empty()
    };
    assert!(unplugged_ddc(2001) && !unplugged_ddc(2000), "VIH");
}

#[test]
fn hdmi_output_needs_the_id() {
    let mut c = DmChk::new(Some(Adaptor::Hdmi));
    c.ca_det(0, ca_det_mv(true));
    c.mode(1, Mode::Hdmi);
    assert_eq!(rules(&c), [Rule::DmHdmiId].into_iter().collect());
    // a failed ID read does not allow it either
    let mut c = DmChk::new(Some(Adaptor::Dvi));
    c.ca_det(0, ca_det_mv(true));
    c.id_read(1, false, &[]);
    c.mode(2, Mode::Hdmi);
    assert_eq!(rules(&c), [Rule::DmHdmiId].into_iter().collect());
}

#[test]
fn a_sink_asserts_hpd_after_discovery() {
    let mut c = DmChk::new(None);
    c.sink_hpd(0, false);
    assert!(c.viol.is_empty(), "HPD low is fine");
    c.sink_hpd(1, true);
    assert_eq!(rules(&c), [Rule::DmSinkHpd].into_iter().collect());
    let mut c = DmChk::new(None);
    c.mode(0, Mode::Dp);
    c.sink_hpd(1, true);
    assert!(c.viol.is_empty());
}

#[test]
fn supply_voltages_and_capacitance_to_the_last_good_value() {
    let go = |s: Supply, mv: u64, dp_mode: bool| {
        let mut c = DmChk::new(None);
        if dp_mode {
            c.mode(0, Mode::Dp);
        }
        c.supply(0, s, mv);
        !c.viol.is_empty()
    };
    // DP_PWR and DDC_Pullup 3.3 V +/- 10 % = 2970 .. 3630 mV
    for s in [Supply::DpPwr, Supply::DdcPullup] {
        assert!(go(s, 2969, false) && !go(s, 2970, false) && !go(s, 3630, false) && go(s, 3631, false), "{s:?}");
    }
    // DMSINK_TERM 3.3 V +/- 5 % = 3135 .. 3465 mV in DVI / HDMI mode
    assert!(go(Supply::SinkTerm, 3134, false) && !go(Supply::SinkTerm, 3135, false) && !go(Supply::SinkTerm, 3465, false) && go(Supply::SinkTerm, 3466, false));
    // 2.0 V or less in DisplayPort mode
    assert!(!go(Supply::SinkTerm, 2000, true) && go(Supply::SinkTerm, 2001, true) && !go(Supply::SinkTerm, 0, true));
    let cap = |pf: u64, adaptor: bool| {
        let mut c = DmChk::new(None);
        c.ddc_capacitance(0, pf, adaptor);
        !c.viol.is_empty()
    };
    assert!(!cap(30, false) && cap(31, false), "a dual-mode sink: 30 pF");
    assert!(!cap(20, true) && cap(21, true), "a Sink-side cable adaptor: 20 pF");
}

#[test]
fn the_pins_map_as_the_guideline_says() {
    let go = |l: [u8; 4], a: [u8; 2]| {
        let mut c = DmChk::new(None);
        c.pin_map(0, l, a);
        !c.viol.is_empty()
    };
    assert!(!go([2, 1, 0, 3], [0, 1]));
    assert!(go([0, 1, 2, 3], [0, 1]) && go([2, 1, 0, 3], [1, 0]) && go([2, 1, 3, 0], [0, 1]));
}

#[test]
fn dp_pwr_user_detection_table_5_2() {
    // (pin 13, pin 14) H = true: only (L, L) is a DP_PWR user
    for (p13, p14, user) in [(true, true, false), (true, false, false), (false, true, false), (false, false, true)] {
        assert_eq!(dp_pwr_user(p13, p14), user);
        assert!(check_pwr_enable(p13, p14, user).is_none());
        assert!(check_pwr_enable(p13, p14, !user).is_some());
        let mut c = DmChk::new(None);
        c.pwr_user(0, p13, p14, !user);
        assert_eq!(rules(&c), [Rule::DmPwrUser].into_iter().collect());
        let mut c = DmChk::new(None);
        c.pwr_user(0, p13, p14, user);
        assert!(c.viol.is_empty());
    }
}

fn dev2(max: u8) -> AdaptorDdc {
    let edid: Vec<u8> = (0..128u32).map(|i| (i * 3) as u8).collect();
    AdaptorDdc::new(Adaptor::Hdmi, false, &edid).type2(max)
}

#[test]
fn the_adaptor_registers_behind_the_id() {
    // a type 1 adaptor: adaptor ID 00h, no maximum clock register, the TMDS outputs disabled until the source enables them
    let edid: Vec<u8> = (0..128u32).map(|i| (i * 3) as u8).collect();
    let r = ddc_dev(
        AdaptorDdc::new(Adaptor::Hdmi, false, &edid),
        vec![Txn::write_read(ID_ADDR7, &[REG_ADAPTOR_ID], 1), Txn::write_read(ID_ADDR7, &[REG_MAX_TMDS], 1), Txn::write_read(ID_ADDR7, &[REG_TMDS_OEN], 1)],
    );
    assert_eq!((r[0].data.clone(), r[1].data.clone(), r[2].data.clone()), (vec![0x00], vec![0], vec![1]));
    // a type 2 adaptor reporting 300 MHz (60 x 5 MHz); the source writes 0 to the output disable register and reads it back; the ID is unchanged
    let r = ddc_dev(
        dev2(60),
        vec![
            Txn::write_read(ID_ADDR7, &[REG_ADAPTOR_ID], 1),
            Txn::write_read(ID_ADDR7, &[REG_MAX_TMDS], 1),
            Txn::write(ID_ADDR7, &[REG_TMDS_OEN, 0]),
            Txn::write_read(ID_ADDR7, &[REG_TMDS_OEN], 1),
            Txn::write_read(ID_ADDR7, &[0], 16),
        ],
    );
    assert_eq!((r[0].data.clone(), r[1].data.clone(), r[3].data.clone(), r[4].data.clone()), (vec![ADAPTOR_ID_TYPE2], vec![60], vec![0], ID.to_vec()));
}

fn tmds(ty: AdaptorType, reg: u8, khz: u64) -> BTreeSet<Rule> {
    let mut c = DmChk::new(Some(Adaptor::Hdmi)).with_type(ty, reg);
    c.tmds_clock(0, khz);
    rules(&c)
}

#[test]
fn the_tmds_clock_limit_of_each_adaptor_type_to_the_last_good_khz() {
    let e8: BTreeSet<Rule> = [Rule::DmTmdsClock].into_iter().collect();
    let none = BTreeSet::new();
    // type 1: 165 MHz (single-link DVI / HDMI, DPIG 1.1 section 1, HDMI 1.4 4.1)
    assert_eq!(adaptor_limit_khz(AdaptorType::Type1, 0), 165_000);
    assert_eq!((tmds(AdaptorType::Type1, 0, 25_200), tmds(AdaptorType::Type1, 0, 165_000), tmds(AdaptorType::Type1, 0, 165_001)), (none.clone(), none.clone(), e8.clone()));
    // a type 1 adaptor ignores a stray register value
    assert_eq!(tmds(AdaptorType::Type1, 60, 165_001), e8);
    // type 2 reporting 300 MHz
    assert_eq!((tmds(AdaptorType::Type2, 60, 300_000), tmds(AdaptorType::Type2, 60, 300_001)), (none.clone(), e8.clone()));
    // type 2 reporting 250 MHz, 5 MHz (one unit)
    assert_eq!((tmds(AdaptorType::Type2, 50, 250_000), tmds(AdaptorType::Type2, 50, 250_001)), (none.clone(), e8.clone()));
    assert_eq!((tmds(AdaptorType::Type2, 1, 5_000), tmds(AdaptorType::Type2, 1, 5_001)), (none.clone(), e8.clone()));
    // a type 2 adaptor that reports no limit (0) has the type 1 limit
    assert_eq!((tmds(AdaptorType::Type2, 0, 165_000), tmds(AdaptorType::Type2, 0, 165_001)), (none.clone(), e8.clone()));
    // nothing passes more than 340 MHz, whatever the register says (HDMI 1.4 4.2.6)
    assert_eq!(adaptor_limit_khz(AdaptorType::Type2, 255), 340_000);
    assert_eq!((tmds(AdaptorType::Type2, 68, 340_000), tmds(AdaptorType::Type2, 69, 340_000), tmds(AdaptorType::Type2, 100, 340_001)), (none, BTreeSet::new(), e8));
}

#[test]
fn the_tmds_clock_is_counted() {
    let mut c = DmChk::new(Some(Adaptor::Hdmi));
    c.tmds_clock(0, 25_200);
    c.tmds_clock(1, 148_500);
    assert_eq!((c.tmds_judged, c.tmds_max_khz), (2, 148_500));
}
