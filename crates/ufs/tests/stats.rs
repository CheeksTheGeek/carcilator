// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The counters of the models and of the monitors after a known sequence (the Carcilator runs require the counters to be positive; here they are
//! exact): one NOP OUT, queries, a unit attention, a write and a read of two blocks, task management, a REJECT, a reset.
mod common;
use ufs::dev::DevCfg;
use ufs::drv::{Drv, HostEnv};
use ufs::sys::Sys;
use ufs::upiu::{qf, qop, tmf, Upiu};

fn drv_counts(d: &Drv<Sys>) -> String {
    let s = &d.st;
    format!("drv nops={} queries={} commands={} reads={} writes={} tms={} resets={} irqs={} ia_irqs={} sg_entries={} uic={}", s.nops, s.queries, s.commands, s.reads, s.writes, s.tms, s.resets, s.irqs, s.ia_irqs, s.sg_entries, s.uic)
}

fn counts(d: &Drv<Sys>) -> String {
    let s = &d.e.dev.stats;
    let c = &d.e.chk.counts;
    let h = &d.e.hchk.counts;
    let i = &d.e.hci.stats;
    format!(
        "dev commands={} nops={} queries={} reads={} writes={} rtts={} tms={} rejects={} check_conditions={} resets={} | chk upius={} reads={} writes={} queries={} nops={} tms={} rtts={} rejects={} uas={} resets={} blocks_checked={} check_conditions={} | hchk doorbells={} completions={} uic={} tm={} data_out={} | hci commands_done={} tm_done={} uic_done={}",
        s.commands, s.nops, s.queries, s.reads, s.writes, s.rtts, s.tms, s.rejects, s.check_conditions, s.resets, c.upius, c.reads, c.writes, c.queries, c.nops, c.tms, c.rtts, c.rejects, c.uas, c.resets, c.blocks_checked, c.check_conditions,
        h.doorbells, h.completions, h.uic, h.tm, h.data_out, i.commands_done, i.tm_done, i.uic_done
    ) + " | " + &drv_counts(d)
}

/// The counters of the driver after the whole session (every step group, interrupts and aggregation on, seed 1): exact numbers.
#[test]
fn driver_counters_after_the_session() {
    let mut d = Drv::new(Sys::new(DevCfg::default()), 1);
    ufs::scen::session(&mut d, &ufs::scen::Opts::default()).unwrap();
    let got = format!("{}\n{}\n", drv_counts(&d), counts(&d));
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/stats-session.txt");
    if std::env::var_os("UFS_WRITE_GOLDEN").is_some() {
        std::fs::write(path, &got).unwrap();
    }
    assert_eq!(std::fs::read_to_string(path).expect("tests/golden/stats-session.txt (UFS_WRITE_GOLDEN=1 regenerates it)"), got);
}

#[test]
fn counters_after_a_known_sequence() {
    let mut d = Drv::new(Sys::new(DevCfg::default()), 1);
    d.power_up();
    d.full_init().unwrap();
    let before = counts(&d);
    let r = d.nop().unwrap();
    assert_eq!(r.ocs, 0);
    let _ = d.q_read_flag(0x04).unwrap();
    let _ = d.q_read_attr(0x0c).unwrap();
    let r = d.tur(0).unwrap();
    assert_eq!(r.sense_key(), Some(6), "the first command meets the unit attention");
    assert!(d.tur(0).unwrap().good());
    let blk = vec![0x3c; 8192];
    assert!(d.write_blocks(0, 4, &blk).unwrap().good());
    assert!(d.read_blocks(0, 4, 2).unwrap().good());
    let (oc, _) = d.tm(0, tmf::QUERY_TASK, 77).unwrap();
    assert_eq!(oc, 0);
    d.e.negative(true);
    let r = d.bad_upiu(0x07).unwrap();
    d.e.negative(false);
    assert_eq!(r.resp.map(|x| x.code()), Some(ufs::upiu::tc::REJECT));
    let _ = d.query_upiu(Upiu::query_req(0, qf::READ, qop::READ_FLAG, 0x04, 0, 0)).unwrap();
    let after = counts(&d);
    println!("before {before}\nafter  {after}");
    assert_eq!(std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/stats.txt")).unwrap_or_default().trim(), after.trim(), "tests/golden/stats.txt: UFS_WRITE_GOLDEN=1 regenerates it");
}

#[test]
fn write_golden() {
    if std::env::var_os("UFS_WRITE_GOLDEN").is_none() {
        return;
    }
    let mut d = Drv::new(Sys::new(DevCfg::default()), 1);
    d.power_up();
    d.full_init().unwrap();
    let _ = d.nop().unwrap();
    let _ = d.q_read_flag(0x04).unwrap();
    let _ = d.q_read_attr(0x0c).unwrap();
    let _ = d.tur(0).unwrap();
    let _ = d.tur(0).unwrap();
    let blk = vec![0x3c; 8192];
    let _ = d.write_blocks(0, 4, &blk).unwrap();
    let _ = d.read_blocks(0, 4, 2).unwrap();
    let _ = d.tm(0, tmf::QUERY_TASK, 77).unwrap();
    d.e.negative(true);
    let _ = d.bad_upiu(0x07).unwrap();
    d.e.negative(false);
    let _ = d.query_upiu(Upiu::query_req(0, qf::READ, qop::READ_FLAG, 0x04, 0, 0)).unwrap();
    std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/stats.txt"), counts(&d) + "\n").unwrap();
}
