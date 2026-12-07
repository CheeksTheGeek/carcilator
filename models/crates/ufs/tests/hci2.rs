// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! UFSHCI auto-hibernate (JESD223 5.2.7) and multi-circular queue mode (JESD223G 4.4, 5.9, 6.2): exact times and limits, the register fields, the
//! queue pointer arithmetic, and the defect that derails the host (checked for its rule, not part of the one rule per defect table).
mod common;
use ufs::dev::DevCfg;
use ufs::drv::{Drv, HostEnv};
use ufs::hci::{reg, uic, HciFault, AH8_EXIT_PS, AH8_SCALE_PS};
use ufs::hchk::{AH8_LATE_PS, AH8_WAKE_PS};
use ufs::rules::Rule;
use ufs::sys::Sys;
use ufs::upiu::Upiu;

fn up_with(f: impl FnOnce(&mut Sys)) -> Drv<Sys> {
    let mut s = Sys::new(DevCfg::default());
    f(&mut s);
    let mut d = Drv::new(s, 1);
    d.init_hc().unwrap();
    d.link_startup().unwrap();
    d.setup_lists();
    d
}

fn up() -> Drv<Sys> {
    up_with(|_| {})
}

// ---- AHIT (5.2.7): AH8ITV in bits 9:0, TS in bits 12:10 (000b 1 us .. 101b 100 ms), 0 disables
#[test]
fn auto_hibernate_enters_exactly_when_the_idle_timer_runs_out() {
    for (ts, scale) in AH8_SCALE_PS.iter().enumerate() {
        for itv in [1u32, 3] {
            let mut d = up();
            d.set_ah8(itv, ts as u32);
            let tw = d.e.t - d.e.hci.lat.mmio; // the instant of the AHIT write: the idle period starts there
            d.e.advance(tw + 4 * u64::from(itv) * scale);
            let at = d.e.hci.ah8_enters.first().copied().expect("auto-hibernate entered");
            assert_eq!(at, tw + u64::from(itv) * scale, "TS {ts} ITV {itv}: the link goes down exactly AH8ITV x scale after the last register access");
            assert_eq!(d.e.hchk.rules(), vec![], "TS {ts} ITV {itv}");
        }
    }
}

#[test]
fn a_register_read_restarts_the_idle_timer() {
    let mut d = up();
    d.set_ah8(10, 0); // 10 us
    for _ in 0..20 {
        d.e.advance(d.e.t + 9_000_000);
        let _ = d.r(reg::HCS);
    }
    assert!(d.e.hci.ah8_enters.is_empty(), "polling every 9 us keeps a 10 us idle timer from running out");
    d.e.advance(d.e.t + 20_000_000);
    assert_eq!(d.e.hci.ah8_enters.len(), 1);
    assert_eq!(d.e.hchk.rules(), vec![]);
}

#[test]
fn the_idle_timer_needs_the_idle_conditions() {
    // a UIC command outstanding (UCRDY = 0) keeps the timer from running
    let mut d = up();
    d.set_ah8(1, 0);
    d.w(reg::UCMDARG1, 0);
    d.w(reg::UICCMD, u32::from(uic::DME_GET));
    d.e.advance(d.e.t + 2_000_000);
    assert!(d.e.hci.ah8_enters.is_empty());
    d.e.advance(d.e.t + 20_000_000);
    assert_eq!(d.e.hci.ah8_enters.len(), 1, "after the UIC command completed the timer runs out");
    assert_eq!(d.e.hchk.rules(), vec![]);
    // AH8ITV 0 and the reserved scales 110b, 111b never enter
    for (itv, ts) in [(0u32, 0u32), (5, 6), (5, 7)] {
        let mut d = up();
        d.w(reg::AHIT, ts << 10 | itv);
        d.e.advance(d.e.t + 500_000_000_000);
        assert!(d.e.hci.ah8_enters.is_empty(), "ITV {itv} TS {ts}");
    }
    // the register keeps what was written in bits 12:0 and the reserved bits read 0
    let mut d = up();
    d.w(reg::AHIT, 0xffff_ffff);
    assert_eq!(d.r(reg::AHIT), 0x1fff);
    assert_eq!(d.e.hchk.rules(), vec![Rule::Ah8Write]);
    let mut d = up();
    d.w(reg::AHIT, 7 << 10 | 1);
    assert_eq!(d.e.hchk.rules(), vec![Rule::Ah8Write], "TS 111b");
    let mut d = up();
    d.w(reg::AHIT, 5 << 10 | 0x3ff);
    assert_eq!(d.e.hchk.rules(), vec![], "the largest legal value");
}

#[test]
fn auto_hibernate_entry_and_exit_limits_are_exact_to_the_picosecond() {
    for (extra, want) in [(0u64, vec![]), (1, vec![Rule::Ah8Late])] {
        let mut d = up_with(|s| s.hci.lat.ah8_delay = AH8_LATE_PS + extra);
        d.set_ah8(5, 0);
        d.e.advance(d.e.t + 50_000_000);
        assert_eq!(d.e.hchk.rules(), want, "entry {extra} ps after the limit");
    }
    for (extra, want) in [(0u64, vec![]), (1, vec![Rule::Ah8Exit])] {
        let mut d = up_with(|s| s.hci.lat.ah8_exit = AH8_WAKE_PS + extra);
        d.set_ah8(5, 0);
        d.e.advance(d.e.t + 50_000_000);
        assert_eq!(d.e.hci.ah8_enters.len(), 1);
        let r = d.tur(0).unwrap();
        assert!(r.ocs == 0, "{r:?}");
        assert_eq!(d.e.hchk.rules(), want, "exit {extra} ps after the limit");
    }
    // the default exit latency is inside the limit
    const { assert!(AH8_EXIT_PS < AH8_WAKE_PS) };
}

#[test]
fn a_request_in_auto_hibernate_is_delayed_by_the_exit_latency() {
    let mut d = up();
    d.set_ah8(5, 0);
    d.e.advance(d.e.t + 50_000_000);
    assert!(d.e.hci.ah8_in);
    let t0 = d.e.t;
    let tag = d.next_tag();
    d.build(0, &Upiu::nop_out(tag), 0, 0, true);
    d.w(reg::UTRLDBR, 1);
    assert_eq!(d.e.hci.ah8_exits.last().copied(), Some(d.e.t - d.e.hci.lat.mmio + AH8_EXIT_PS));
    assert!(t0 <= d.e.t);
    d.e.advance(d.e.t + 200_000_000);
    assert_eq!(d.e.hci.ah8_exits.len(), 1);
    assert_eq!(d.r(reg::UTRLDBR), 0, "the NOP OUT went out after the link came up and completed");
    assert!(d.e.hci.ah8_enters.len() >= 2, "idle again: the link goes down again");
    assert_eq!(d.e.hchk.rules(), vec![]);
}

// ---- multi-circular queue mode
#[test]
fn queue_registers_hold_what_5_9_describes() {
    use ufs::mcq::{q, MAXQ, MCQCFG, QCFG};
    let mut d = up();
    let cap = d.r(reg::CAP);
    assert_eq!(cap >> 30 & 1, 1, "CAP.MCQS");
    assert_eq!(cap >> 29 & 1, 0, "CAP.LSDBS = 0: legacy single doorbell mode is supported");
    assert_eq!(cap >> 23 & 1, 1, "CAP.AUTOH8");
    let mcqcap = d.r(reg::MCQCAP);
    assert_eq!(mcqcap & 0xff, MAXQ as u32 - 1);
    assert_eq!(mcqcap >> 16 & 0xff, 8, "QCFGPTR x 200h = the SQ / CQ configuration array");
    assert_eq!(mcqcap >> 8 & 3, 3, "round robin and strict priority supported");
    d.w(reg::CONFIG, 1);
    assert_eq!(d.r(reg::CONFIG), 1);
    assert_eq!(d.r(MCQCFG), 0x1f << 8, "MAC 1Fh, round robin");
    d.w(MCQCFG, 0x1ff << 8 | 1);
    assert_eq!(d.r(MCQCFG), 0x1ff << 8 | 1);
    d.w(MCQCFG, 0xffff_ffff);
    assert_eq!(d.r(MCQCFG), 0x1ff << 8 | 3);
    let b = QCFG + 0x40;
    d.w(b + q::SQLBA, 0x0030_17ff);
    assert_eq!(d.r(b + q::SQLBA), 0x0030_1400, "bits 9:0 are reserved");
    d.w(b + q::SQUBA, 0x12);
    assert_eq!(d.r(b + q::SQUBA), 0x12);
    d.w(b + q::CQATTR, 1 << 31 | 0xffff);
    assert_eq!(d.r(b + q::CQATTR), 1 << 31 | 0xffff);
    d.w(b + q::SQATTR, 1 << 31 | 7 << 28 | 1 << 16 | 63);
    assert_eq!(d.r(b + q::SQATTR), 1 << 31 | 7 << 28 | 1 << 16 | 63);
    assert_eq!(d.r(QCFG + 0x40 * 2 + q::SQATTR), 0xdead_beef, "queues above MAXQ read DEADBEEFh");
    // the unaligned SQLBA value above is the one thing reported
    assert_eq!(d.e.hchk.rules(), vec![Rule::McqEnable]);
}

#[test]
fn queue_pointers_wrap_and_fill_up() {
    // a queue of 8 slots holds 7 entries; completions wrap the completion queue after 8 entries
    let mut d = up();
    d.mcq_setup(31, 0, [0, 0], [0, 1]).unwrap();
    for round in 0..3u32 {
        let mut slots = Vec::new();
        for _ in 0..7 {
            let tag = d.next_tag();
            let u = Upiu::command(tag, 0, false, false, 0, &ufs::scsi::tur());
            slots.push(d.mcq_enqueue(0, &u, 0, 0, None));
        }
        d.mcq_ring(0);
        let e = d.mcq_reap(0, 7).unwrap();
        assert!(e.iter().all(|x| x[4] & 0xff == 0), "round {round}");
        assert_eq!(d.r(ufs::mcq::sqdao(0)), d.mq_tail[0], "the head caught up with the tail");
    }
    assert_eq!(d.e.chk.rules(), vec![]);
    assert_eq!(d.e.hchk.rules(), vec![]);
    // eight entries do not fit in a queue of eight slots: a tail pointer that would run into the head is reported
    let mut d = up();
    d.mcq_setup(31, 0, [0, 0], [0, 1]).unwrap();
    for _ in 0..7 {
        let tag = d.next_tag();
        let u = Upiu::command(tag, 0, false, false, 0, &ufs::scsi::tur());
        d.mcq_enqueue(0, &u, 0, 0, None);
    }
    d.mcq_ring(0);
    assert_eq!(d.e.hchk.rules(), vec![]);
    let tag = d.next_tag();
    let u = Upiu::command(tag, 0, false, false, 0, &ufs::scsi::tur());
    d.mcq_enqueue(0, &u, 0, 0, None);
    d.mcq_ring(0);
    assert_eq!(d.e.hchk.rules(), vec![Rule::McqTail]);
}

#[test]
fn max_active_command_is_exact() {
    for (mac, n) in [(0u32, 4usize), (1, 5), (3, 7)] {
        let mut d = up();
        d.mcq_setup(mac, 0, [0, 0], [0, 1]).unwrap();
        for _ in 0..n {
            let tag = d.next_tag();
            let u = Upiu::command(tag, 0, false, false, 0, &ufs::scsi::tur());
            d.mcq_enqueue(0, &u, 0, 0, None);
        }
        d.mcq_ring(0);
        let e = d.mcq_reap(0, n).unwrap();
        assert_eq!(e.len(), n);
        assert_eq!(d.e.hchk.rules(), vec![], "MAC {mac}");
        assert_eq!(d.e.hci.mcq.active, 0);
    }
}

#[test]
fn a_completion_queue_pointer_that_does_not_wrap_is_reported() {
    // the defect derails the host session; the monitor still names the rule it breaks
    let mut d = up_with(|s| s.set_hci_fault(HciFault::McqCqNoWrap));
    d.mcq_setup(31, 0, [0, 0], [0, 1]).unwrap();
    for _ in 0..7 {
        let tag = d.next_tag();
        let u = Upiu::command(tag, 0, false, false, 0, &ufs::scsi::tur());
        d.mcq_enqueue(0, &u, 0, 0, None);
    }
    d.mcq_ring(0);
    let _ = d.mcq_reap(0, 7);
    let tag = d.next_tag();
    let u = Upiu::command(tag, 0, false, false, 0, &ufs::scsi::tur());
    d.mcq_enqueue(0, &u, 0, 0, None);
    d.mcq_ring(0);
    let _ = d.mcq_reap(0, 1);
    assert!(d.e.hchk.rules().contains(&Rule::McqPointers), "{:?}", d.e.hchk.rules());
}

#[test]
fn a_nullified_utrd_and_the_queue_interrupts() {
    let mut d = up();
    d.mcq_setup(7, 0, [0, 0], [0, 1]).unwrap();
    // CQIE enables the interrupt: IS.CQES (bit 20) follows CQISy & CQIEy
    d.w(ufs::mcq::cqisao(0) + 4, 1);
    d.w(reg::IE, 1 << 20);
    let tag = d.next_tag();
    let u = Upiu::command(tag, 0, false, false, 0, &ufs::scsi::tur());
    d.mcq_enqueue(0, &u, 0, 0, None);
    assert!(!d.e.irq());
    d.mcq_ring(0);
    d.e.idle(500_000_000);
    assert!(d.e.irq(), "a pushed entry raises the CQ interrupt");
    assert_eq!(d.r(reg::IS) >> 20 & 1, 1);
    let e = d.mcq_reap(0, 1).unwrap();
    assert_eq!(e.len(), 1);
    assert!(!d.e.irq(), "CQIS is cleared by the host");
    assert_eq!(d.e.hchk.rules(), vec![]);
}
