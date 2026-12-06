// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The device model against JESD220 7.1 (reset, Tables 7.1 and 7.3), 14.2 / 14.3 (the access properties of flags and attributes), 10.7.6.1 / 10.7.7 (task
//! management) and Table 14.26 (fDeviceInit): RST_n pulse widths, what each kind of reset restores, LOGICAL UNIT RESET and the outstanding tasks,
//! fDeviceInit clearing at the instant its latency says.
use ufs::desc::*;
use ufs::dev::{DevCfg, Device, ResetKind};
use ufs::scsi;
use ufs::upiu::{qf, qop, tmf, Upiu};

const US: u64 = 1_000_000;

fn dev() -> Device {
    Device::new(DevCfg::default())
}

fn run(d: &mut Device, t: &mut u64, u: Upiu) -> Vec<Upiu> {
    d.rx(*t, &u.to_bytes());
    let mut out = Vec::new();
    for _ in 0..400 {
        *t += 10 * US;
        out.extend(d.poll(*t).into_iter().filter_map(|(_, b)| Upiu::parse(&b)));
        if out.iter().any(|x| matches!(x.code(), 0x21 | 0x24 | 0x36 | 0x3f)) {
            break;
        }
    }
    out
}

fn q_write_attr(d: &mut Device, t: &mut u64, idn: u8, v: u64) -> u8 {
    let mut q = Upiu::query_req(1, qf::WRITE, qop::WRITE_ATTR, idn, 0, 0);
    q.set_q_value(v);
    run(d, t, q).last().unwrap().q_resp()
}

fn q_flag(d: &mut Device, t: &mut u64, op_: u8, idn: u8) -> u8 {
    run(d, t, Upiu::query_req(1, if op_ == qop::READ_FLAG { qf::READ } else { qf::WRITE }, op_, idn, 0, 0)).last().unwrap().q_resp()
}

#[test]
fn rst_n_pulse_width_decides_whether_the_device_resets() {
    // Table 7.1: tRSTW = 1 us detected, tRSTF = 100 ns filtered; in between the model does not detect (defined here)
    for (w, hit) in [(0u64, false), (50_000, false), (100_000, false), (100_001, false), (999_999, false), (1_000_000, true), (1_000_001, true), (2_000_000, true)] {
        let mut d = dev();
        let mut t = 100 * US;
        assert_eq!(q_write_attr(&mut d, &mut t, ATTR_ICC_LEVEL, 7), 0);
        let before = d.stats.resets;
        assert!(!d.rst_pin(t, true), "a rising edge without a falling edge is nothing");
        assert!(!d.rst_pin(t, false), "the falling edge");
        assert_eq!(d.rst_pin(t + w, true), hit, "pulse of {w} ps");
        assert_eq!(d.attr(ATTR_ICC_LEVEL), if hit { 0 } else { 7 }, "bActiveICCLevel after a pulse of {w} ps");
        assert_eq!(d.stats.resets, before + u64::from(hit), "pulse of {w} ps");
    }
}

#[test]
fn a_reset_restores_what_table_7_3_says() {
    for kind in [ResetKind::Hardware, ResetKind::EndPoint, ResetKind::PowerOn] {
        let mut d = dev();
        let mut t = 100 * US;
        // write every writable attribute and flag
        assert_eq!(q_write_attr(&mut d, &mut t, ATTR_ICC_LEVEL, 9), 0);
        assert_eq!(q_write_attr(&mut d, &mut t, ATTR_MAX_NUM_RTT, 3), 0);
        assert_eq!(q_write_attr(&mut d, &mut t, ATTR_EXT_IID_EN, 1), 0);
        assert_eq!(q_write_attr(&mut d, &mut t, ATTR_REF_CLK, 1), 0);
        assert_eq!(q_write_attr(&mut d, &mut t, ATTR_MAX_DATA_IN, 8), 0);
        assert_eq!(q_flag(&mut d, &mut t, qop::CLEAR_FLAG, 0x04), 0);
        assert_eq!(q_flag(&mut d, &mut t, qop::SET_FLAG, 0x05), 0);
        assert_eq!(q_flag(&mut d, &mut t, qop::SET_FLAG, 0x0b), 0);
        assert_eq!(q_flag(&mut d, &mut t, qop::SET_FLAG, 0x01), 0);
        let power = kind == ResetKind::PowerOn;
        d.reset(t, kind);
        assert_eq!(d.attr(ATTR_ICC_LEVEL), 0, "volatile attribute, {kind:?}");
        assert_eq!(d.attr(ATTR_MAX_NUM_RTT), if power { 2 } else { 3 }, "persistent attribute, {kind:?}");
        assert_eq!(d.attr(ATTR_EXT_IID_EN), if power { 0 } else { 1 }, "write once attribute, {kind:?}");
        assert_eq!(d.attr(ATTR_REF_CLK), if power { 3 } else { 1 }, "persistent attribute, {kind:?}");
        assert_eq!(d.attr(ATTR_MAX_DATA_IN), if power { 0x20 } else { 8 }, "persistent attribute, {kind:?}");
        assert!(d.flag(0x04), "fBackgroundOpsEn goes back to 1, {kind:?}");
        assert!(!d.flag(0x05), "fDeviceLifeSpanModeEn goes back to 0, {kind:?}");
        assert_eq!(d.flag(0x0b), !power, "fPermanentlyDisableFwUpdate is write once, {kind:?}");
        assert!(!d.flag(0x01), "fDeviceInit, {kind:?}");
        assert_eq!(d.attr(ATTR_CURRENT_POWER_MODE), 0x11);
        // the write once markers: a kept write once value cannot be written again, a restored one can
        let mut t2 = t + 100 * US;
        assert_eq!(q_write_attr(&mut d, &mut t2, ATTR_EXT_IID_EN, 0), if power { 0 } else { 0xf8 }, "write once attribute written again after {kind:?}");
        assert_eq!(q_flag(&mut d, &mut t2, qop::SET_FLAG, 0x0b), if power { 0 } else { 0xf8 }, "write once flag set again after {kind:?}");
    }
}

#[test]
fn fdeviceinit_clears_exactly_when_its_latency_has_elapsed() {
    let l = DevCfg::default().lat;
    let mut d = dev();
    let t0 = 100 * US;
    d.rx(t0, &Upiu::query_req(1, qf::WRITE, qop::SET_FLAG, 0x01, 0, 0).to_bytes());
    let done = t0 + l.query + l.init;
    assert!(d.flag(0x01) || d.poll(t0 + l.query).len() == 1);
    let _ = d.poll(done - 1);
    assert!(d.flag(0x01), "still set 1 ps before the latency has elapsed");
    let _ = d.poll(done);
    assert!(!d.flag(0x01), "cleared when it has");
}

/// A write whose DATA OUT has not come is an outstanding task: the task management functions act on it.
#[test]
fn task_management_acts_on_the_outstanding_tasks() {
    let bytes = |u: &Upiu| u.to_bytes();
    let write = |d: &mut Device, t: u64, tag: u8, lun: u8| {
        d.rx(t, &bytes(&Upiu::command(tag, lun, false, true, 4096, &scsi::write10(1, 1))));
        let _ = d.poll(t + 100 * US);
    };
    let tm = |d: &mut Device, t: u64, f: u8, lun: u8, tag: u8| -> u8 {
        d.rx(t, &bytes(&Upiu::tm_req(0x40, lun, f, u32::from(lun), u32::from(tag), 0)));
        d.poll(t + 100 * US).into_iter().filter_map(|(_, b)| Upiu::parse(&b)).find(|x| x.code() == 0x24).unwrap().tm_service()
    };
    let setup = || {
        let mut d = dev();
        // consume the unit attentions
        for l in [0u8, 1] {
            d.rx(10 * US, &bytes(&Upiu::command(30 + l, l, false, false, 0, &scsi::tur())));
            let _ = d.poll(500 * US);
        }
        write(&mut d, 600 * US, 5, 0);
        write(&mut d, 800 * US, 6, 0);
        write(&mut d, 1000 * US, 7, 1);
        assert_eq!(d.outstanding_tasks(), 3);
        d
    };
    let t = 2000 * US;
    let mut d = setup();
    assert_eq!(tm(&mut d, t, tmf::QUERY_TASK, 0, 5), tmf::SR_SUCCEEDED);
    assert_eq!(tm(&mut d, t + 200 * US, tmf::QUERY_TASK, 0, 9), tmf::SR_COMPLETE);
    assert_eq!(tm(&mut d, t + 400 * US, tmf::QUERY_TASK, 1, 5), tmf::SR_COMPLETE, "another logical unit");
    assert_eq!(tm(&mut d, t + 600 * US, tmf::QUERY_TASK_SET, 1, 0), tmf::SR_SUCCEEDED);
    assert_eq!(tm(&mut d, t + 800 * US, tmf::ABORT_TASK, 0, 5), tmf::SR_COMPLETE);
    assert_eq!(d.outstanding_tasks(), 2, "only the named task of the named unit");
    assert_eq!(tm(&mut d, t + 1000 * US, tmf::ABORT_TASK, 1, 6), tmf::SR_COMPLETE);
    assert_eq!(d.outstanding_tasks(), 2, "tag 6 belongs to unit 0");
    assert_eq!(tm(&mut d, t + 1200 * US, tmf::ABORT_TASK_SET, 0, 0), tmf::SR_COMPLETE);
    assert_eq!(d.outstanding_tasks(), 1, "the task set of unit 0 is gone, that of unit 1 stays");
    assert_eq!(tm(&mut d, t + 1400 * US, tmf::QUERY_TASK_SET, 0, 0), tmf::SR_COMPLETE);
    assert_eq!(tm(&mut d, t + 1600 * US, tmf::CLEAR_TASK_SET, 1, 0), tmf::SR_COMPLETE);
    assert_eq!(d.outstanding_tasks(), 0);
    let mut d = setup();
    assert_eq!(tm(&mut d, t, tmf::LU_RESET, 1, 0), tmf::SR_COMPLETE);
    assert_eq!(d.outstanding_tasks(), 2, "LOGICAL UNIT RESET of unit 1 leaves the tasks of unit 0");
    assert_eq!(tm(&mut d, t + 200 * US, tmf::LU_RESET, 0, 0), tmf::SR_COMPLETE);
    assert_eq!(d.outstanding_tasks(), 0);
    // and a unit attention on the reset unit only
    d.rx(t + 400 * US, &bytes(&Upiu::command(1, 0, false, false, 0, &scsi::tur())));
    d.rx(t + 450 * US, &bytes(&Upiu::command(2, 1, false, false, 0, &scsi::tur())));
    let r: Vec<Upiu> = d.poll(t + 800 * US).into_iter().filter_map(|(_, b)| Upiu::parse(&b)).filter(|x| x.code() == 0x21).collect();
    assert_eq!(r.len(), 2);
    assert_eq!((r[0].status(), r[1].status()), (2, 2), "unit attention on both: a first command after the reset of unit 0 and the earlier one for unit 1");
}
