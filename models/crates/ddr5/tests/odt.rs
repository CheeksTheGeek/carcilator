// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! ODT-DDR5: the termination state of the DQ and DQS pins (JESD79-5 2020 Jul 5.2-5.3, Table 387) observed at the model's termination
//! outputs (`PinsOut::odt_dq` / `odt_dqs`): the latencies are checked to the picosecond against the command edge.
mod common;
use common::*;
use ddr5::bench::Bench;
use ddr5::command as c;
use ddr5::odt;
use ddr5::Options;

const OFF: u8 = 0;
const PARK: u8 = 1;
const WR: u8 = 2;
const NOM_WR: u8 = 3;
const NOM_RD: u8 = 4;
const DRIVE: u8 = 5;

fn dq_changes(b: &Bench, from: i64) -> Vec<(i64, u8)> {
    let mut v: Vec<(i64, u8)> = vec![];
    for (t, o) in &b.log {
        if *t >= from && v.last().is_none_or(|l| l.1 != o.odt_dq) {
            v.push((*t, o.odt_dq));
        }
    }
    v
}

fn dqs_changes(b: &Bench, from: i64) -> Vec<(i64, u8)> {
    let mut v: Vec<(i64, u8)> = vec![];
    for (t, o) in &b.log {
        if *t >= from && v.last().is_none_or(|l| l.1 != o.odt_dqs) {
            v.push((*t, o.odt_dqs));
        }
    }
    v
}

fn open(b: &mut Bench) {
    b.act(bank(0, 0), 5);
    b.idle(b.dev.nck("tRCD") + 2);
}

/// PRE the bank (after enough idle time for write recovery) and wait tRP so that an MRW is legal.
fn close(b: &mut Bench) {
    b.idle(200);
    b.pre(bank(0, 0));
    b.idle(b.dev.nck("tRP") + 2);
}

fn zeros() -> Vec<u16> {
    vec![0x11; 16]
}

#[test]
fn rtt_resistance_table_385() {
    assert_eq!([0, 1, 2, 3, 4, 5, 6, 7].map(odt::rtt_ohms), [0, 240, 120, 80, 60, 48, 40, 34]);
}

#[test]
fn offset_codes_follow_tables_97_99_101_and_table_386() {
    assert_eq!((1..8).map(|c| odt::wr_on_offset(c).unwrap()).collect::<Vec<_>>(), [-4, -3, -2, -1, 0, 1, 2]);
    assert_eq!((1..8).map(|c| odt::wr_off_offset(c).unwrap()).collect::<Vec<_>>(), [4, 3, 2, 1, 0, -1, -2]);
    assert!(odt::wr_on_offset(0).is_none() && odt::wr_off_offset(0).is_none());
    assert_eq!((2..7).map(|c| odt::rd_nt_on_offset(c).unwrap()).collect::<Vec<_>>(), [-3, -2, -1, 0, 1]);
    assert_eq!((2..7).map(|c| odt::rd_nt_off_offset(c).unwrap()).collect::<Vec<_>>(), [3, 2, 1, 0, -1]);
    assert!([0, 1, 7].iter().all(|&c| odt::rd_nt_on_offset(c).is_none() && odt::rd_nt_off_offset(c).is_none()));
    // Table 386, every cell: valid exactly when the off offset is not below the on offset
    let invalid = [(1, 2), (0, 1), (0, 2), (-1, 0), (-1, 1), (-1, 2), (-2, -1), (-2, 0), (-2, 1), (-2, 2)];
    for off in -2..=4i64 {
        for on in -4..=2i64 {
            assert_eq!(!odt::offsets_valid(on, off), invalid.contains(&(off, on)), "off {off} on {on}");
        }
    }
}

#[test]
fn the_default_termination_is_off_and_rtt_park_is_set_by_mpc() {
    let mut b = ready(x8());
    b.idle(10);
    assert_eq!(b.log.last().map(|(_, o)| (o.odt_dq, o.odt_dqs)), Some((OFF, OFF)), "RTT_PARK and DQS_RTT_PARK default to RTT_OFF (Table 9)");
    b.mpc(0x5b); // RTT_PARK = 011 (80 ohm)
    b.idle(60);
    b.mpc(0x53); // DQS_RTT_PARK = 011
    b.idle(60);
    assert_eq!(b.log.last().map(|(_, o)| (o.odt_dq, o.odt_dqs)), Some((PARK, PARK)));
    assert_eq!(mr_read(&mut b, 34) & 7, 3);
    assert_eq!(mr_read(&mut b, 33) >> 3 & 7, 3);
    // MR33 and MR34 OP[2:0] are MPC-only
    b.mrw(34, 0x08);
    b.idle(60);
    b.mrw(33, 0x00);
    b.idle(60);
    let v = b.dev.take_violations();
    assert!(v.len() == 2 && v.iter().all(|x| x.rule == ddr5::Rule::mr_reserved), "{}", dump(&v));
    assert_eq!(mr_read(&mut b, 34) & 7, 3, "unchanged");
}

#[test]
fn a_write_turns_rtt_wr_on_at_wl_plus_the_on_offset_and_off_at_wl_bl2_plus_the_off_offset() {
    let mut b = ready(x8());
    open(&mut b);
    b.log.clear();
    let t = b.wr(bank(0, 0), 0, false, false, false, &zeros(), None);
    b.idle(100);
    let (wl, tck) = (b.dev.wl(), b.tck);
    // defaults: ODTLon_WR_Offset -1, ODTLoff_WR_Offset 0 (MR37 = 0x2c)
    assert_eq!(dq_changes(&b, t), [(t, OFF), (t + (wl - 1) * tck, WR), (t + (wl + 8) * tck, OFF)]);
    assert_eq!(dqs_changes(&b, t), [(t, OFF)], "the strobe termination is static (DQS_RTT_PARK)");
    // MR37: on offset +1 (110), off offset +2 (011): 0x1e
    close(&mut b);
    b.mrw(37, 0b011_110);
    b.idle(60);
    open(&mut b);
    b.log.clear();
    let t = b.wr(bank(0, 0), 16, false, false, false, &zeros(), None);
    b.idle(100);
    assert_eq!(dq_changes(&b, t), [(t, OFF), (t + (wl + 1) * tck, WR), (t + (wl + 8 + 2) * tck, OFF)]);
    let v = b.dev.take_violations();
    assert!(v.is_empty(), "{}", dump(&v));
}

#[test]
fn rtt_wr_disabled_leaves_the_target_at_rtt_park() {
    let mut b = ready(x8());
    b.mrw(34, 0x00); // RTT_WR off
    b.idle(60);
    b.mpc(0x5a); // RTT_PARK = 010 (120 ohm)
    b.idle(60);
    open(&mut b);
    b.log.clear();
    let t = b.wr(bank(0, 0), 0, false, false, false, &zeros(), None);
    b.idle(100);
    assert_eq!(dq_changes(&b, t), [(t, PARK)], "Table 384: PARK enabled and RTT_WR disabled keeps RTT_PARK");
}

#[test]
fn a_read_disables_the_data_and_strobe_termination_around_the_burst() {
    let mut b = ready(x8());
    b.mpc(0x5b);
    b.idle(60);
    b.mpc(0x53);
    b.idle(60);
    open(&mut b);
    b.log.clear();
    let t = b.rd(bank(0, 0), 0, false, false);
    b.idle(100);
    let (rl, tck) = (b.dev.rl(), b.tck);
    // data: off (driving) RL - 1 .. RL + BL/2; strobe: RL - 1 - tRPRE (1 tCK default) .. RL + BL/2 + tRPST - 0.5 (0 with the 0.5 tCK postamble)
    assert_eq!(dq_changes(&b, t), [(t, PARK), (t + (rl - 1) * tck, DRIVE), (t + (rl + 8) * tck, PARK)]);
    assert_eq!(dqs_changes(&b, t), [(t, PARK), (t + (rl - 2) * tck, DRIVE), (t + (rl + 8) * tck, PARK)]);
    // 2 tCK read preamble (MR8 read code 001) and 1.5 tCK postamble (OP[6]): the strobe window is one clock longer on each side
    close(&mut b);
    b.mrw(8, 0b0100_1001);
    b.idle(60);
    open(&mut b);
    b.log.clear();
    let t = b.rd(bank(0, 0), 16, false, false);
    b.idle(100);
    assert_eq!(dqs_changes(&b, t), [(t, PARK), (t + (rl - 3) * tck, DRIVE), (t + (rl + 9) * tck, PARK)]);
    assert_eq!(dq_changes(&b, t), [(t, PARK), (t + (rl - 1) * tck, DRIVE), (t + (rl + 8) * tck, PARK)]);
    // MRR is a read
    close(&mut b);
    b.mrw(8, 0b0000_1000);
    b.idle(60);
    b.log.clear();
    let t = b.mrr(10);
    b.idle(100);
    assert_eq!(dq_changes(&b, t), [(t, PARK), (t + (rl - 1) * tck, DRIVE), (t + (rl + 8) * tck, PARK)]);
    let v = b.dev.take_violations();
    assert!(v.is_empty(), "{}", dump(&v));
}

#[test]
fn a_read_inside_the_write_termination_window_overrides_rtt_wr_by_priority() {
    // Table 384: the data termination disable of a read beats RTT_WR. (The read two clocks after the write breaks tWTR: the violations are
    // not the subject here, only the termination priority.)
    let mut b = ready(x8());
    open(&mut b);
    b.mrw(37, 0b100_110); // ODTLon_WR_Offset +1, ODTLoff_WR_Offset +1
    b.idle(60);
    b.log.clear();
    let tw = b.wr(bank(0, 0), 0, false, false, false, &zeros(), None);
    let c1 = tw / b.tck - 1; // cycle index of the write command
    b.idle_to(c1 + 2);
    let tr = b.rd(bank(0, 0), 16, false, false);
    b.idle(120);
    let (wl, rl, tck) = (b.dev.wl(), b.dev.rl(), b.tck);
    let got = dq_changes(&b, tw);
    assert_eq!(got.iter().map(|x| x.1).collect::<Vec<_>>(), [OFF, WR, DRIVE, OFF], "{got:?}");
    assert_eq!(got[1].0, tw + (wl + 1) * tck);
    assert_eq!(got[2].0, tr + (rl - 1) * tck, "the drive window opens inside the write window and wins");
    assert_eq!(got[3].0, tr + (rl + 8) * tck);
}

#[test]
fn termination_is_off_in_self_refresh_and_in_power_down_unless_the_odt_option_is_set() {
    let mut b = ready(x8());
    b.mpc(0x5b);
    b.idle(60);
    assert_eq!(b.log.last().unwrap().1.odt_dq, PARK);
    b.multi(c::enc_sre(), b.dev.nck("tCSL"));
    b.idle(40);
    assert_eq!(b.log.last().unwrap().1.odt_dq, OFF, "self refresh: ODT is off (5.1)");
    for _ in 0..3 {
        b.cycle(true, Some(c::enc_nop()));
    }
    b.idle(b.dev.nck("tXS") + 4);
    assert_eq!(b.log.last().unwrap().1.odt_dq, PARK);
    // PDE with CA11 = H: ODT off; with CA11 = L (ODT persists, note 16): RTT_PARK
    b.cmd1(c::enc_pde(false));
    b.idle(b.dev.nck("tPD") + 4);
    assert_eq!(b.log.last().unwrap().1.odt_dq, OFF);
    b.cmd1(c::enc_nop());
    b.idle(b.dev.nck("tXP") + 4);
    b.cmd1(c::enc_pde(true));
    b.idle(b.dev.nck("tPD") + 4);
    assert_eq!(b.log.last().unwrap().1.odt_dq, PARK);
    b.cmd1(c::enc_nop());
    b.idle(b.dev.nck("tXP") + 4);
    let v = b.dev.take_violations();
    assert!(v.is_empty(), "{}", dump(&v));
}

fn nt(b: &mut Bench, first: u16) -> i64 {
    // CS_n high with the first cycle of a command of another rank, CS_n low in the second cycle (Table 241 note 8)
    let t0 = b.rise(b.cyc);
    b.cycle(false, Some(first));
    b.cycle(true, Some(0));
    t0
}

#[test]
fn non_target_commands_switch_rtt_nom_wr_and_rtt_nom_rd_with_the_nt_offsets() {
    let mut b = ready_opt(x8(), Options { nt_odt: true, ..Options::default() });
    let (wl, rl, tck) = (b.dev.wl(), b.dev.rl(), b.tck);
    // NT write: RTT_NOM_WR (80 ohm) from WL + ODTLon_WR_NT_Offset (-1) to WL + BL/2 + ODTLoff_WR_NT_Offset (0)
    b.log.clear();
    let t0 = nt(&mut b, c::enc_wr(bank(0, 0), 0, false, false, false).0);
    b.idle(100);
    assert_eq!(dq_changes(&b, t0), [(t0, OFF), (t0 + (wl - 1) * tck, NOM_WR), (t0 + (wl + 8) * tck, OFF)]);
    // NT read: RTT_NOM_RD from RL + ODTLon_RD_NT_Offset (-1) to RL + BL/2 + ODTLoff_RD_NT_Offset (0)
    b.log.clear();
    let t0 = nt(&mut b, c::enc_rd(bank(0, 0), 0, false, false).0);
    b.idle(100);
    assert_eq!(dq_changes(&b, t0), [(t0, OFF), (t0 + (rl - 1) * tck, NOM_RD), (t0 + (rl + 8) * tck, OFF)]);
    // MR38 on +1 / off +2, MR39 on -3 / off +3
    b.mrw(38, 0b011_110);
    b.idle(60);
    b.mrw(39, 0b010_010);
    b.idle(60);
    b.log.clear();
    let t0 = nt(&mut b, c::enc_wr(bank(0, 0), 0, false, false, false).0);
    b.idle(100);
    assert_eq!(dq_changes(&b, t0), [(t0, OFF), (t0 + (wl + 1) * tck, NOM_WR), (t0 + (wl + 8 + 2) * tck, OFF)]);
    b.log.clear();
    let t0 = nt(&mut b, c::enc_rd(bank(0, 0), 0, false, false).0);
    b.idle(100);
    assert_eq!(dq_changes(&b, t0), [(t0, OFF), (t0 + (rl - 3) * tck, NOM_RD), (t0 + (rl + 8 + 3) * tck, OFF)]);
    // an NT command is legal inside tRFC and does not disturb the refresh
    b.cmd1(c::enc_refab(false, true));
    b.idle(4);
    nt(&mut b, c::enc_rd(bank(0, 0), 0, false, false).0);
    b.idle(b.dev.nck("tRFC1"));
    let v = finish(b);
    assert!(v.is_empty(), "{}", dump(&v));
}

#[test]
fn a_non_target_command_with_rtt_nom_disabled_is_hi_z_over_rtt_park() {
    // Table 384 note 5
    let mut b = ready_opt(x8(), Options { nt_odt: true, ..Options::default() });
    b.mpc(0x5b); // RTT_PARK on
    b.idle(60);
    b.mrw(35, 0x00); // RTT_NOM_WR and RTT_NOM_RD off
    b.idle(60);
    b.log.clear();
    let t0 = nt(&mut b, c::enc_wr(bank(0, 0), 0, false, false, false).0);
    b.idle(100);
    let wl = b.dev.wl();
    assert_eq!(dq_changes(&b, t0), [(t0, PARK), (t0 + (wl - 1) * b.tck, OFF), (t0 + (wl + 8) * b.tck, PARK)]);
}

#[test]
fn nt_decode_is_off_by_default_and_a_self_second_cycle_cs_is_still_a_violation() {
    // without Options::nt_odt a CS_n pulse in the second-cycle position of this rank's own command is the cs_second violation
    let mut b = ready(x8());
    let f = c::enc_rd(bank(0, 0), 0, false, false);
    b.cycle(true, Some(f.0));
    b.cycle(true, Some(f.1));
    let v = finish(b);
    assert!(v.iter().any(|x| x.rule == ddr5::Rule::cs_second), "{}", dump(&v));
}
