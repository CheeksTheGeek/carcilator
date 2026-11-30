// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK cases of the LPDDR4X command port: command spacing, mode registers, protocol, VRCG / VREFCA / FSP, clock.
use crate::*;
use lpddr4x_nvm::nvm::REG_TEMP;

fn ru(a: u64, b: u64) -> u64 {
    a.div_ceil(b)
}

/// Two commands: `first` occupies `first_cycles` clocks; `second` starts `req` (at limit) or `req - 1` clocks after the first edge of `first`.
fn pair(e: &E, ok: bool, req: u64, first_cycles: u64, setup: impl FnOnce(&mut Bench), first: impl FnOnce(&mut Bench), second: impl FnOnce(&mut Bench)) -> Bench {
    let mut b = e.bench();
    setup(&mut b);
    first(&mut b);
    let gap = if ok { req } else { req - 1 };
    assert!(gap >= first_cycles, "gap {gap} shorter than the first command ({first_cycles})");
    b.des((gap - first_cycles) as u32);
    second(&mut b);
    b.des(10);
    b
}

fn rcd_wait(e: &E) -> u64 {
    e.msv_trcd as u64 * 1000
}

fn t_rcd(e: &E, ok: bool) -> Bench {
    let req = e.rq(rcd_wait(e), 4);
    pair(e, ok, req, 4, |_| {}, |b| b.act_plain(0, 5), |b| b.rd(0, 5, 0))
}

fn t_rc(e: &E, ok: bool) -> Bench {
    let req = e.rq(e.msv_trc as u64 * 1000, if e.proto == ReadProto::ModifiedPre { 10 } else { 8 });
    pair(e, ok, req, 4, |_| {}, |b| b.act_plain(0, 5), |b| b.act_plain(0, 6))
}

fn t_rrd(e: &E, ok: bool) -> Bench {
    pair(e, ok, 6, 4, |_| {}, |b| b.act_plain(0, 5), |b| b.act_plain(1, 5))
}

fn nvr_bank_bits(e: &E, bank: u32) -> u32 {
    let cfg = e.cfg();
    let n = cfg.addr_bits() - 5;
    bank << (n - 3)
}

fn t_rcn(e: &E, ok: bool) -> Bench {
    let req = e.rq(e.msv_trc as u64 * 1000, 8);
    let b0 = nvr_bank_bits(e, 3);
    pair(e, ok, req, 4, |_| {}, |b| b.nvr(b0 | 1), |b| b.nvr(b0 | 2))
}

fn t_rrdn(e: &E, ok: bool) -> Bench {
    let (b0, b1) = (nvr_bank_bits(e, 3), nvr_bank_bits(e, 4));
    pair(e, ok, 8, 4, |_| {}, |b| b.nvr(b0 | 1), |b| b.nvr(b1 | 1))
}

fn t_ccd(e: &E, ok: bool) -> Bench {
    let req = 8;
    pair(e, ok, req, 4, |b| {
        b.act_plain(0, 5);
        b.idle(e.msv_trcd as u64 * 1000 + 50_000);
    }, |b| b.rd(0, 5, 0), |b| b.rd(0, 5, 4))
}

fn t_ccd_mpc(e: &E, ok: bool) -> Bench {
    pair(e, ok, 8, 4, |_| {}, |b| b.mpc_dqcal(), |b| b.mpc_dqcal())
}

fn rtrrd_req(e: &E) -> u64 {
    // RL + RU(tDQSCK(max)/tCK) + BL/2 + RD(tRPST) + max(RU(7.5 ns / tCK), 8)
    let rd_rpst = 0; // RD(tRPST): 0.5 tCK postamble
    e.rl() + ru(3500, e.tck()) + 8 + rd_rpst + ru(7500, e.tck()).max(8)
}

fn t_rtrrd_mrr_dq(e: &E, ok: bool) -> Bench {
    pair(e, ok, rtrrd_req(e), 4, |_| {}, |b| b.mrr(8), |b| b.mpc_dqcal())
}

fn t_rtrrd_dq_mrr(e: &E, ok: bool) -> Bench {
    pair(e, ok, rtrrd_req(e), 4, |_| {}, |b| b.mpc_dqcal(), |b| b.mrr(8))
}

fn t_rtrrd_rd_dq(e: &E, ok: bool) -> Bench {
    pair(e, ok, rtrrd_req(e), 4, |b| {
        b.act_plain(0, 5);
        b.idle(e.msv_trcd as u64 * 1000 + 50_000);
    }, |b| b.rd(0, 5, 0), |b| b.mpc_dqcal())
}

fn t_rtrrd_dq_rd(e: &E, ok: bool) -> Bench {
    pair(e, ok, rtrrd_req(e), 4, |b| {
        b.act_plain(0, 5);
        b.idle(e.msv_trcd as u64 * 1000 + 50_000);
    }, |b| b.mpc_dqcal(), |b| b.rd(0, 5, 0))
}

fn t_mrr(e: &E, ok: bool) -> Bench {
    pair(e, ok, 8, 4, |_| {}, |b| b.mrr(8), |b| b.mrr(8))
}

fn t_mrw(e: &E, ok: bool) -> Bench {
    let req = e.rq(10_000, 10);
    pair(e, ok, req, 4, |_| {}, |b| b.mrw(32, 0x5A), |b| b.mrw(32, 0x5A))
}

fn t_mrd(e: &E, ok: bool) -> Bench {
    let req = e.rq(14_000, 10);
    pair(e, ok, req, 4, |_| {}, |b| b.mrw(32, 0x5A), |b| b.mrr(8))
}

fn rd_to_mrr(e: &E, ok: bool) -> Bench {
    pair(e, ok, 8, 4, |b| {
        b.act_plain(0, 5);
        b.idle(e.msv_trcd as u64 * 1000 + 50_000);
    }, |b| b.rd(0, 5, 0), |b| b.mrr(8))
}

fn mrr_to_mrw(e: &E, ok: bool) -> Bench {
    let req = e.rl() + ru(3500, e.tck()) + 8 + 3;
    pair(e, ok, req, 4, |_| {}, |b| b.mrr(8), |b| b.mrw(32, 0x5A))
}

fn rd_to_mrw_req(e: &E) -> u64 {
    let rd_rpst = 0; // RD(tRPST): 0.5 tCK postamble
    e.rl() + 8 + ru(3500, e.tck()) + rd_rpst + ru(7500, e.tck()).max(8)
}

fn rd_to_mrw(e: &E, ok: bool) -> Bench {
    pair(e, ok, rd_to_mrw_req(e), 4, |b| {
        b.act_plain(0, 5);
        b.idle(e.msv_trcd as u64 * 1000 + 50_000);
    }, |b| b.rd(0, 5, 0), |b| b.mrw(32, 0x5A))
}

fn dq_to_mrw(e: &E, ok: bool) -> Bench {
    pair(e, ok, rd_to_mrw_req(e), 4, |_| {}, |b| b.mpc_dqcal(), |b| b.mrw(32, 0x5A))
}

fn state_row(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    if e.proto == ReadProto::Legacy {
        b.act(0, 5);
        b.rd(0, 5, 0);
        if !ok {
            b.des(6);
            b.rd(0, 5, 0); // the row was closed by the first read
        }
    } else {
        if ok {
            b.act_plain(0, 5);
            b.idle(e.msv_trcd as u64 * 1000 + 50_000);
        }
        b.rd(0, 5, 0);
    }
    b.des(30);
    b
}

fn cmd_seq(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    if e.proto == ReadProto::Nvr {
        if ok {
            b.nvr(1);
        } else {
            b.cmd("NVR1", Fields::default());
            b.des(2);
        }
    } else if ok {
        b.act_plain(0, 5);
    } else {
        b.cmd("ACT1", Fields::default());
        b.des(2);
    }
    b.des(10);
    b
}

fn cmd_cs(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    if ok {
        b.mrw(32, 0x5A);
    } else {
        let r = b.row_of("MRW1");
        let c1 = Bench::enc(&r.c1, &Fields { ma: 32, ..Default::default() });
        b.cyc7(c1);
        b.cycle(true, 0); // CS high on the second cycle
    }
    b.des(10);
    b
}

fn cmd_rfu(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    if ok {
        b.des(2);
    } else {
        b.cycle(true, 0b000100); // CA0 = CA1 = L, CA2 = H: no command of any protocol
        b.des(2);
    }
    b.des(10);
    b
}

fn cmd_proto(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    if ok {
        b.des(2);
    } else if e.proto == ReadProto::Nvr {
        b.cycle(true, 0b000010); // the Read-1 pattern of the other read transactions
        b.des(1);
    } else {
        b.cycle(true, 0b111111); // an NVR-1 pattern
        b.des(1);
    }
    b.des(10);
    b
}

fn mpc_reserved(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    b.mpc(if ok { 0 } else { 0b100_0001 });
    b.des(10);
    b
}

fn mpc_des(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    b.mpc(0b100_1111);
    b.des(if ok { 2 } else { 1 });
    // a command (not a NOP) after one (violating) or two DES
    b.mrr(8);
    b.des(10);
    b
}

fn pre_seq(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    b.cmd("PRE", Fields { bank: 0, row: 0, ..Default::default() });
    let bank = if ok { 0 } else { 1 };
    let f = Fields { bank, ..Default::default() };
    b.cmd("ACT1", f);
    b.cmd("ACT2", f);
    b.des(10);
    b
}

fn addr_range(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    let rows = 1u32 << (e.cfg().addr_bits() - 3 - 5);
    let row = if ok { rows - 1 } else { rows };
    b.act_plain(0, row);
    b.idle(e.msv_trcd as u64 * 1000 + 50_000);
    b.rd(0, row, 0);
    b.des(80);
    b
}

fn rl_band(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    if !ok {
        let wrong = if rl_code_for(e.tck) == 7 { 6 } else { rl_code_for(e.tck) + 1 };
        b.mrw(2, wrong);
        b.idle(100_000);
    }
    b.mrr(8);
    b.des(10);
    b
}

fn bl_unsupported(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    b.mrw(1, if ok { 0 } else { 1 });
    b.des(10);
    b
}

fn rd_mode(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    b.mrw(13, 0x02);
    b.idle(200_000);
    if ok {
        b.mpc_dqcal();
        b.des(e.rl() as u32 + 20);
    } else {
        b.mrr(8);
        b.des(e.rl() as u32 + 20);
    }
    b.idle(200_000);
    b.mrw(13, 0x00);
    b.des(10);
    b
}

fn mr_reserved(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    b.mrw(3, if ok { 0x31 } else { 0x01 });
    b.des(10);
    b
}

fn mr_combination(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    b.mrw(3, 0x30);
    b.idle(100_000);
    b.mrw(22, if ok { 0x02 } else { 0x01 });
    b.des(10);
    b
}

fn mr_zq_busy(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    b.mpc(0b100_1111);
    if ok {
        b.idle(1_100_000);
    } else {
        b.des(4);
    }
    b.mrw(3, 0x31);
    b.des(10);
    b
}

fn mr_temp_busy(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    b.spi_wrreg(REG_TEMP, 0);
    b.idle(if ok { 120_000_000 } else { 3_000_000 });
    b.mrr(4);
    b.des(e.rl() as u32 + 30);
    if ok {
        let beats = b.beats();
        assert_eq!(beats[0].0 as u8, 25 + 41, "MR4 after the measurement");
    }
    b
}

fn vrcg_req(e: &E, ps: u64) -> u64 {
    e.rq(ps, 0)
}

fn t_vrcg_enable(e: &E, ok: bool) -> Bench {
    pair(e, ok, vrcg_req(e, 200_000), 4, |_| {}, |b| b.mrw(13, 0x08), |b| b.mpc(0))
}

fn t_vrcg_disable(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    b.mrw(13, 0x08);
    b.idle(400_000);
    let req = vrcg_req(e, 100_000);
    b.mrw(13, 0x00);
    let gap = if ok { req } else { req - 1 };
    b.des((gap - 4) as u32);
    b.mpc(0);
    b.des(10);
    b
}

fn vref_case(e: &E, ok: bool, v1: u8, ps: u64) -> Bench {
    // MR12 default 0x5D (range 1, code 29): the first write is `v1`, the second one is a single step further
    let req = vrcg_req(e, ps);
    pair(e, ok, req, 4, |_| {}, |b| b.mrw(12, v1), |b| b.mrw(12, 0x5D))
}

fn vref_short(e: &E, ok: bool) -> Bench {
    vref_case(e, ok, 0x5E, 100_000)
}

fn vref_middle(e: &E, ok: bool) -> Bench {
    vref_case(e, ok, 0x5F, 200_000)
}

fn vref_long(e: &E, ok: bool) -> Bench {
    vref_case(e, ok, 0x1D, 250_000)
}

/// An FSP-OP change with the two set points `class` steps apart in MR12, then a command `gap` clocks after the MRW.
fn tfc_case(e: &E, ok: bool, mr12_other: u8, ps: u64) -> Bench {
    let mut b = e.bench();
    b.mrw(13, 0x40); // FSP-WR = 1
    b.idle(100_000);
    b.mrw(12, mr12_other);
    b.idle(400_000);
    b.mrw(13, 0x00); // FSP-WR = 0
    b.idle(100_000);
    let req = e.rq(ps, 0);
    b.mrw(13, 0x80); // FSP-OP = 1
    let gap = if ok { req } else { req - 1 };
    b.des((gap - 4) as u32);
    b.mpc(0);
    b.des(10);
    b
}

fn tfc_short(e: &E, ok: bool) -> Bench {
    tfc_case(e, ok, 0x5E, 200_000)
}

fn tfc_middle(e: &E, ok: bool) -> Bench {
    tfc_case(e, ok, 0x5F, 200_000)
}

fn tfc_long(e: &E, ok: bool) -> Bench {
    tfc_case(e, ok, 0x1D, 250_000)
}

/// New clock period after an FSP change (slower than the old one, so still legal).
fn slower(e: &E) -> u64 {
    e.tck() * 5 / 4
}

fn tckfspe(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    b.mrw(13, 0x80);
    // edges after the first edge of MRW-1 before the change: n edges means the last old edge is n - 1 clocks later
    // the last edge of the old clock is edge L counted from the first edge of MRW-1 (time L x tCK, L edges later)
    let l = e.min_k(0, 7_500, 4);
    let l = if ok { l } else { l - 1 };
    // MRW-1 .. MRW-2 are 4 edges (0..=3): edges up to L are old-clock edges
    b.des((l + 1 - 4) as u32);
    // then run the slow clock past tFC and the validity window
    b.set_period(slower(e));
    b.des(8);
    b.idle(400_000);
    b.mpc(0);
    b.des(10);
    b
}

fn ck_change_busy(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    b.mrr(8);
    if ok {
        b.idle(2_000_000);
    } else {
        b.des(2);
    }
    // the clock stops
    b.wait_ps(500_000);
    b.idle(1_000_000);
    b
}

fn ck_change_restart(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    b.idle(200_000);
    b.wait_ps(500_000); // clock stopped
    b.des(3);
    // restart: the first edge after the stop is the one the 2 tCK + tXP window counts from
    let lim_ps = 7_500 + 2 * e.tck();
    let k = e.min_k(0, lim_ps, 7);
    let k = if ok { k } else { k - 1 };
    // `des(3)` above already ran 3 edges after the restart edge; the restart edge is the first of them
    let rest = k.saturating_sub(3);
    b.des(rest as u32);
    b.mpc(0);
    b.des(10);
    b
}

fn x_cmd(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    if ok {
        b.cycle(true, 0);
    } else {
        b.cycle_raw(Bits::known(1), Bits::x(6));
    }
    b.des(10);
    b
}

fn x_clock(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    if !ok {
        b.t = b.next_rise;
        b.p.ck_t = Bits::x(1);
        b.ev();
        b.p.ck_t = Bits::known(0);
        b.ev();
    }
    b.des(10);
    b
}

fn tck_abs(e: &E, ok: bool) -> Bench {
    let mut b = e.bench();
    if !ok {
        let t0 = b.tck;
        b.set_period(t0 - t0 / 25 - 1);
    }
    b.des(6);
    b.set_period(e.tck());
    b.des(6);
    b
}

fn duty_case(e: &E, ok: bool, high_phase: bool, wide: bool) -> Bench {
    // a clock 25 % slower than the grade minimum so that a narrow pulse does not also shorten the period
    let mut e2 = *e;
    e2.tck = e.tck * 5 / 4;
    let mut b = e2.bench();
    let tck = e2.tck as u64;
    let (lo, hi) = (430 * tck / 1000, 570 * tck / 1000);
    let pulse = if ok {
        if wide { hi } else { lo }
    } else if wide {
        hi + 1
    } else {
        lo - 1
    };
    let other = tck / 2;
    for _ in 0..3 {
        if high_phase {
            b.cycle_duty(false, 0, pulse, other);
        } else {
            b.cycle_duty(false, 0, other, pulse);
        }
    }
    b.des(6);
    b
}

fn tch_narrow(e: &E, ok: bool) -> Bench {
    duty_case(e, ok, true, false)
}
fn tch_wide(e: &E, ok: bool) -> Bench {
    duty_case(e, ok, true, true)
}
fn tcl_narrow(e: &E, ok: bool) -> Bench {
    duty_case(e, ok, false, false)
}
fn tcl_wide(e: &E, ok: bool) -> Bench {
    duty_case(e, ok, false, true)
}

pub fn cases() -> Vec<Case> {
    let c = Case::new;
    vec![
        c(Rule::tRCD, MOD_PROTOS, BIG, t_rcd),
        c(Rule::tRC, ALL_PROTOS_NO_NVR, BOTH, t_rc),
        c(Rule::tRRD, &[ReadProto::ModifiedPre], BIG, t_rrd),
        c(Rule::tRCN, NVR, BOTH, t_rcn),
        c(Rule::tRRDN, NVR, BIG, t_rrdn),
        c(Rule::tCCD, MOD_PROTOS, BIG, t_ccd),
        c(Rule::tCCD_MPC, ANY, BIG, t_ccd_mpc),
        c(Rule::tRTRRD, ANY, BIG, t_rtrrd_mrr_dq),
        c(Rule::tRTRRD, ANY, BIG, t_rtrrd_dq_mrr),
        c(Rule::tRTRRD, ANY, BIG, t_rtrrd_rd_dq),
        c(Rule::tRTRRD, ANY, BIG, t_rtrrd_dq_rd),
        c(Rule::tMRR, ANY, BIG, t_mrr),
        c(Rule::tMRW, ANY, BIG, t_mrw),
        c(Rule::tMRD, ANY, BIG, t_mrd),
        c(Rule::RD_to_MRR, ANY, BIG, rd_to_mrr),
        c(Rule::MRR_to_MRW, ANY, BIG, mrr_to_mrw),
        c(Rule::RD_to_MRW, ANY, BIG, rd_to_mrw),
        c(Rule::RD_to_MRW, ANY, BIG, dq_to_mrw),
        c(Rule::STATE_row, &[ReadProto::Legacy, ReadProto::Modified], BIG, state_row),
        c(Rule::CMD_seq, ALL_PROTOS, BIG, cmd_seq),
        c(Rule::CMD_cs, ANY, BIG, cmd_cs),
        c(Rule::CMD_rfu, ALL_PROTOS, BIG, cmd_rfu),
        c(Rule::CMD_proto, ALL_PROTOS, BIG, cmd_proto),
        c(Rule::MPC_reserved, ANY, BIG, mpc_reserved),
        c(Rule::MPC_des, ANY, BIG, mpc_des),
        c(Rule::PRE_seq, &[ReadProto::ModifiedPre], BIG, pre_seq),
        c(Rule::ADDR_range, ANY, BIG, addr_range),
        c(Rule::RL_band, ANY, BIG, rl_band),
        c(Rule::BL_unsupported, ANY, BIG, bl_unsupported),
        c(Rule::RD_mode, ANY, BIG, rd_mode),
        c(Rule::MR_reserved, ANY, BIG, mr_reserved),
        c(Rule::MR_combination, ANY, BIG, mr_combination),
        c(Rule::MR_zq_busy, ANY, BIG, mr_zq_busy),
        c(Rule::MR_temp_busy, ANY, BIG, mr_temp_busy),
        c(Rule::tVRCG_ENABLE, ANY, BIG, t_vrcg_enable),
        c(Rule::tVRCG_DISABLE, ANY, BIG, t_vrcg_disable),
        c(Rule::VREF_time_Short, ANY, BIG, vref_short),
        c(Rule::VREF_time_Middle, ANY, BIG, vref_middle),
        c(Rule::VREF_time_Long, ANY, BIG, vref_long),
        c(Rule::tFC_Short, ANY, BIG, tfc_short),
        c(Rule::tFC_Middle, ANY, BIG, tfc_middle),
        c(Rule::tFC_Long, ANY, BIG, tfc_long),
        c(Rule::tCKFSPE, ANY, BIG, tckfspe),
        c(Rule::CK_change, ANY, BIG, ck_change_busy),
        c(Rule::CK_change, ANY, BIG, ck_change_restart),
        c(Rule::X_cmd, ANY, BIG, x_cmd),
        c(Rule::X_clock, ANY, BIG, x_clock),
        c(Rule::tCK_abs, ANY, BIG, tck_abs),
        c(Rule::tCH_abs, ANY, BIG, tch_narrow),
        c(Rule::tCH_abs, ANY, BIG, tch_wide),
        c(Rule::tCL_abs, ANY, BIG, tcl_narrow),
        c(Rule::tCL_abs, ANY, BIG, tcl_wide),
    ]
}

const ALL_PROTOS_NO_NVR: &[ReadProto] = &[ReadProto::Legacy, ReadProto::Modified, ReadProto::ModifiedPre];
use lpddr4x_nvm::command::Fields;
