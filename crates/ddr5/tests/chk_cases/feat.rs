// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Features: multi-cycle MPC, PDA, write leveling mode, CA / CS training, manual ECS, read training.
use super::*;
use ddr5::command::{self as c, mpc};

fn multi_cs(b: &mut Bench) {
    // MR2 OP[4] = 0: MPC / VrefCA / VrefCS need a multi-cycle CS_n assertion (4.15.3)
    b.mrw(2, 0x04);
    b.idle(50);
}

/// `pre` cycles of the frame, `len` cycles with CS_n low, `post` cycles of the frame, then another frame (Tables 293).
fn mc(b: &mut Bench, op: u8, pre: i64, len: i64, post: i64) {
    let f = c::enc_mpc(op);
    b.cycle(false, Some(c::enc_nop()));
    for _ in 0..pre {
        b.cycle(false, Some(f));
    }
    for _ in 0..len {
        b.cycle(true, Some(f));
    }
    for _ in 0..post {
        b.cycle(false, Some(f));
    }
    b.cycle(false, Some(c::enc_nop()));
    b.idle(5);
}

fn ceil_div(a: i64, b: i64) -> i64 {
    (a + b - 1) / b
}

pub fn cases() -> Cases {
    let mut v: Cases = vec![];
    case!(v, "MPC(CS_n) min", [Rule::mpc_cs], |bad| {
        let mut b = ready(x8());
        multi_cs(&mut b);
        mc(&mut b, mpc::START_OSC, 3, 4 - bad, 3);
        finish(b)
    });
    case!(v, "MPC(CS_n) max", [Rule::mpc_cs], |bad| {
        let mut b = ready(x8());
        multi_cs(&mut b);
        mc(&mut b, mpc::START_OSC, 3, 8 + bad, 3);
        finish(b)
    });
    case!(v, "tMC_MPC_Setup", [Rule::tMC_MPC_Setup], |bad| {
        let mut b = ready(x8());
        multi_cs(&mut b);
        mc(&mut b, mpc::START_OSC, 3 - bad, 4, 3);
        finish(b)
    });
    case!(v, "tMC_MPC_Hold", [Rule::tMC_MPC_Hold], |bad| {
        let mut b = ready(x8());
        multi_cs(&mut b);
        mc(&mut b, mpc::START_OSC, 3, 4, 3 - bad);
        finish(b)
    });
    case!(v, "PDA(select)", [Rule::pda_select], |bad| {
        let mut b = ready(x8());
        if bad == 0 {
            b.mpc(mpc::ENTER_PDA_ENUM);
            b.idle(50);
        }
        b.mpc(mpc::PDA_ENUM_ID | 1);
        b.idle(50);
        if bad == 0 {
            b.mpc(mpc::EXIT_PDA_ENUM);
        }
        finish(b)
    });
    case!(v, "WL(mode)", [Rule::wl_mode], |bad| {
        let mut b = ready(x8());
        if bad == 1 {
            b.mrw(2, 0x16);
            b.idle(50);
        }
        b.mrr(8);
        finish(b)
    });
    case!(v, "RDTRAIN(mode)", [Rule::rd_train_mode], |bad| {
        let mut b = ready(x8());
        if bad == 1 {
            b.mrw(2, 0x15);
            b.idle(50);
        }
        b.act(bank(0, 0), 5);
        b.idle(n(&b, "tRCD") + 2);
        b.rd(bank(0, 0), 0, false, false);
        finish(b)
    });
    case!(v, "tECSc", [Rule::tECSc], |bad| {
        let mut b = ready(x8());
        b.mrw(14, 0x80);
        b.idle(50);
        let c0 = b.cyc;
        b.mpc(mpc::MANUAL_ECS);
        let k = n(&b, "tECSc");
        gap(&mut b, c0, k - bad);
        b.act(bank(0, 0), 5);
        finish(b)
    });
    // CA training (4.19 Table 312): CA is sampled with CS_n only after tCATM_Entry (the larger of 20 ns... as the table's limit)
    case!(v, "tCATM_Entry", [Rule::tCATM_Entry], |bad| {
        let mut b = ready(x8());
        let c0 = b.cyc;
        b.mpc(mpc::ENTER_CATM);
        let lim = (20_000_i64).max(n(&b, "tCATM_Entry") * b.tck);
        let k = ceil_div(lim, b.tck);
        gap(&mut b, c0, k - bad);
        b.cycle(true, Some(0x155));
        b.idle(4);
        b.cycle(true, Some(c::enc_nop()));
        b.cycle(true, Some(c::enc_nop()));
        finish(b)
    });
    case!(v, "tCATM_CS_Exit", [Rule::tCATM_CS_Exit], |bad| {
        let mut b = ready(x8());
        let c0 = b.cyc;
        b.mpc(mpc::ENTER_CATM);
        let lim = (20_000_i64).max(n(&b, "tCATM_Entry") * b.tck);
        let k = ceil_div(lim, b.tck) + 1;
        gap(&mut b, c0, k);
        b.cycle(true, Some(0x155));
        b.idle(4);
        for _ in 0..8 + bad {
            b.cycle(true, Some(c::enc_nop()));
        }
        b.idle(4);
        finish(b)
    });
    case!(v, "tCATM_Exit_Delay", [Rule::tCATM_Exit_Delay], |bad| {
        let mut b = ready(x8());
        let c0 = b.cyc;
        b.mpc(mpc::ENTER_CATM);
        let lim = (20_000_i64).max(n(&b, "tCATM_Entry") * b.tck);
        let k = ceil_div(lim, b.tck) + 1;
        gap(&mut b, c0, k);
        b.cycle(true, Some(0x155));
        b.idle(4);
        b.cycle(true, Some(c::enc_nop()));
        b.cycle(true, Some(c::enc_nop()));
        let ex = b.cyc; // the CS_n-high edge that exits
        let k = n(&b, "tCATM_Exit_Delay");
        gap(&mut b, ex, k - bad);
        b.act(bank(0, 0), 5);
        finish(b)
    });
    case!(v, "tCSTM_Entry", [Rule::tCSTM_Entry], |bad| {
        let mut b = ready(x8());
        let c0 = b.cyc;
        b.mpc(mpc::ENTER_CSTM);
        let k = n(&b, "tCSTM_Entry");
        gap(&mut b, c0, k - bad);
        b.cycle(true, Some(c::enc_nop()));
        b.idle(4);
        b.cycle(true, Some(c::enc_mpc(mpc::EXIT_CSTM)));
        finish(b)
    });
    case!(v, "tCSTM_Exit_Delay", [Rule::tCSTM_Exit_Delay], |bad| {
        let mut b = ready(x8());
        let c0 = b.cyc;
        b.mpc(mpc::ENTER_CSTM);
        let k = n(&b, "tCSTM_Entry");
        gap(&mut b, c0, k + 1);
        let ex = b.cyc;
        b.cycle(true, Some(c::enc_mpc(mpc::EXIT_CSTM)));
        let k = n(&b, "tCSTM_Exit_Delay");
        gap(&mut b, ex, k - bad);
        b.act(bank(0, 0), 5);
        finish(b)
    });
    v
}
