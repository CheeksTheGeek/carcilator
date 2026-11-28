// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Connectivity test (CT) mode (JESD79-4C §4.30).
//!
//! TEN high puts the device in CT mode: CK_t/CK_c are ignored (a test input like the others), the memory function
//! is bypassed and the DQ/DQS pins become test outputs that are combinational functions of the test inputs
//! (§4.30.3). CS_n low enables the outputs, CS_n high tri-states them. CT mode is entered `tCT_Enable` (200 ns)
//! after TEN rises; outputs are stable `tCT_Valid` (200 ns max) after the inputs are applied - the model computes
//! them with no delay, at every input change. RESET_n must be high; CT mode may no longer be used once the device
//! is initialized; no refresh is maintained; leaving CT mode (TEN low) leaves the device state unknown and the
//! array content lost, so a reset initialization sequence is required.
//!
//! Min terms (§4.30.3.1) - all signals are XORed, `MTx` = XOR of the listed pins:
//! MT0 = A1,A6,PAR; MT1 = A8,ALERT_n,A9; MT2 = A2,A5,A13 (+A17 on a 16 Gb x4); MT3 = A0,A7,A11;
//! MT4 = CK_c,ODT,CAS_n/A15; MT5 = CKE,RAS_n/A16,A10/AP; MT6 = ACT_n,A4,BA1;
//! MT7 = (x16: DMU_n/DBIU_n else BG1), (x8 or x16: DML_n/DBIL_n), CK_t; MT8 = WE_n/A14,A12/BC_n,BA0;
//! MT9 = BG0,A3,(RESET_n and TEN).
//! Outputs: x16 DQ[7:0] = MT0..MT7, DQ[15:8] = !DQ[7:0], DQSL_t = MT8, DQSL_c = MT9, DQSU_t/c = !DQSL_t/c;
//! x8 DQ[7:0] = MT0..MT7, DQS_t = MT8, DQS_c = MT9; x4 DQ0 = MT0^MT1, DQ1 = MT2^MT3, DQ2 = MT4^MT5,
//! DQ3 = MT6^MT7, DQS_t = MT8, DQS_c = MT9. An X or Z test input makes every output it feeds X.
//!
//! `tCT_IS` (>= 0 ns) and `tCTCKE_Valid` (>= 10 ns, Fig 178 only) are inputs-before-edges relations whose minimum
//! is zero or drawn only in the figure; the model registers `tCT_IS` and reports nothing for it (a negative set-up
//! cannot be told from a pattern change, which is allowed while CS_n is low). `tCT_Valid` is a device output
//! guarantee (zero delay here).

use crate::command::{CaFrame, Command};
use crate::config::{Density, Width};
use crate::feature::{CommandAction, Ctx, Feature, FrameAction};
use crate::pins::{Bits, PinsIn, PinsOut};
use crate::rules::Rule;

/// XOR of four-state signals: `None` (X) as soon as one input is unknown.
fn xor(v: &[Option<bool>]) -> Option<bool> {
    let mut acc = false;
    for s in v {
        acc ^= (*s)?;
    }
    Some(acc)
}

fn bit(b: Option<bool>) -> Bits {
    match b {
        Some(v) => Bits::bit(v),
        None => Bits::x(1),
    }
}

fn not(b: Option<bool>) -> Option<bool> {
    b.map(|v| !v)
}

/// The CT-mode test outputs of a device for the given input pins (§4.30.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CtOutputs {
    pub dq: Bits,
    /// Per DQS pair (bit 0 = DQS/DQSL, bit 1 = DQSU).
    pub dqs_t: Bits,
    pub dqs_c: Bits,
}

/// The nine min terms MT0..MT9 (§4.30.3.1). `A17` joins MT2 only on a 16 Gb x4.
pub fn min_terms(width: Width, density: Density, p: &PinsIn) -> [Option<bool>; 10] {
    let a = |n: u32| p.a.get(n);
    let x16 = width == Width::X16;
    let x8_16 = width != Width::X4;
    let bg1 = p.bg.get(1);
    let dml = p.dm_n.get(0);
    let dmu = p.dm_n.get(1);
    let mut mt2 = vec![a(2), a(5), a(13)];
    if width == Width::X4 && density == Density::Gb16 {
        mt2.push(a(17));
    }
    let mut mt7 = vec![if x16 { dmu } else { bg1 }];
    if x8_16 {
        mt7.push(dml);
    }
    mt7.push(p.ck_t.level());
    let reset_and_ten = match (p.reset_n.level(), p.ten.level()) {
        (Some(r), Some(t)) => Some(r && t),
        (Some(false), _) | (_, Some(false)) => Some(false),
        _ => None,
    };
    [
        xor(&[a(1), a(6), p.par.level()]),
        xor(&[a(8), p.alert_n.level(), a(9)]),
        xor(&mt2),
        xor(&[a(0), a(7), a(11)]),
        xor(&[p.ck_c.level(), p.odt.level(), a(15)]),
        xor(&[p.cke.level(), a(16), a(10)]),
        xor(&[p.act_n.level(), a(4), p.ba.get(1)]),
        xor(&mt7),
        xor(&[a(14), a(12), p.ba.get(0)]),
        xor(&[p.bg.get(0), a(3), reset_and_ten]),
    ]
}

/// The CT-mode test outputs (§4.30.3.2-§4.30.3.4).
pub fn outputs(width: Width, density: Density, p: &PinsIn) -> CtOutputs {
    let mt = min_terms(width, density, p);
    let (dq, pairs): (Vec<Option<bool>>, u32) = match width {
        Width::X4 => (
            vec![
                xor(&[mt[0], mt[1]]),
                xor(&[mt[2], mt[3]]),
                xor(&[mt[4], mt[5]]),
                xor(&[mt[6], mt[7]]),
            ],
            1,
        ),
        Width::X8 => (mt[0..8].to_vec(), 1),
        Width::X16 => {
            let mut v = mt[0..8].to_vec();
            v.extend(mt[0..8].iter().map(|m| not(*m)));
            (v, 2)
        }
    };
    let mut dqb = Bits::default();
    for (i, s) in dq.iter().enumerate() {
        let b = bit(*s);
        dqb.val |= b.val << i;
        dqb.unk |= b.unk << i;
    }
    let mut t = bit(mt[8]);
    let mut c = bit(mt[9]);
    if pairs == 2 {
        let tu = bit(not(mt[8]));
        let cu = bit(not(mt[9]));
        t = Bits::new(t.val | (tu.val << 1), t.unk | (tu.unk << 1));
        c = Bits::new(c.val | (cu.val << 1), c.unk | (cu.unk << 1));
    }
    CtOutputs {
        dq: dqb,
        dqs_t: t,
        dqs_c: c,
    }
}

#[derive(Clone, Debug, Default)]
pub struct ConnectivityTest {
    ten: bool,
    ten_t: u64,
    /// A command was registered since the last reset: the device is initialized, CT mode is no longer allowed.
    commands_seen: bool,
    /// CT mode was left: the device needs a reset.
    reset_required: bool,
    driving: bool,
}

/// tCT_Enable = 200 ns (Table 94).
pub const T_CT_ENABLE_PS: u64 = 200_000;
/// tCT_Valid = 200 ns max (Table 94): the model's outputs have no delay.
pub const T_CT_VALID_PS: u64 = 200_000;
/// tCT_IS = 0 ns min (Table 94).
pub const T_CT_IS_PS: u64 = 0;

impl ConnectivityTest {
    fn active(&self, ctx: &Ctx) -> bool {
        self.ten
            && ctx.t_ps - self.ten_t >= super::lit("tCT_Enable", T_CT_ENABLE_PS)
            && ctx.pins.cs_n.level() == Some(false)
            && ctx.pins.reset_n.level() == Some(true)
    }
}

impl Feature for ConnectivityTest {
    fn name(&self) -> &'static str {
        "connectivity_test"
    }
    crate::features::feature_any!();

    fn on_frame(&mut self, ctx: &mut Ctx, frame: &mut CaFrame) -> FrameAction {
        if self.ten {
            return FrameAction::Consume;
        }
        if self.reset_required && frame.cs_n.level() == Some(false) {
            ctx.report(
                Rule::ct_mode,
                None,
                None,
                "command after leaving connectivity test mode: a reset initialization sequence is required (§4.30.4)".into(),
            );
            return FrameAction::Consume;
        }
        FrameAction::Decode
    }

    fn on_command(&mut self, _ctx: &mut Ctx, cmd: &Command) -> CommandAction {
        if !cmd.is_des() {
            self.commands_seen = true;
        }
        CommandAction::Core
    }

    fn on_pins(&mut self, ctx: &mut Ctx, prev: &PinsIn) -> bool {
        let t = ctx.t_ps;
        let ten_now = ctx.pins.ten.level() == Some(true);
        let ten_prev = prev.ten.level() == Some(true);
        if ten_now && !ten_prev {
            self.ten = true;
            self.ten_t = t;
            ctx.set_dormant(true);
            if ctx.pins.reset_n.level() != Some(true) {
                ctx.report(
                    Rule::ct_mode,
                    None,
                    None,
                    "TEN asserted while RESET_n is not high (§4.30.1)".into(),
                );
            }
            if self.commands_seen {
                ctx.report(
                    Rule::ct_mode,
                    None,
                    None,
                    "TEN asserted after the device was initialized: CT mode may no longer be used (§4.30.4)".into(),
                );
            }
        } else if !ten_now && ten_prev {
            self.ten = false;
            self.reset_required = true;
            ctx.set_dormant(false);
            // No refresh was maintained and the state is unknown (§4.30.4).
            ctx.mem.lose_contents();
        }
        if self.ten
            && ctx.pins.cs_n.level() == Some(false)
            && prev.cs_n.level() != Some(false)
            && t - self.ten_t < super::lit("tCT_Enable", T_CT_ENABLE_PS)
        {
            ctx.report(
                Rule::tCT_Enable,
                None,
                None,
                format!(
                    "CS_n low {} ps after TEN rose < tCT_Enable {T_CT_ENABLE_PS} ps (CT mode not entered yet)",
                    t - self.ten_t
                ),
            );
        }
        self.ten || self.driving
    }

    fn drive(&mut self, ctx: &mut Ctx, out: &mut PinsOut) {
        if self.active(ctx) {
            let o = outputs(ctx.cfg.width, ctx.cfg.density, ctx.pins);
            let dq_mask = (1u32 << ctx.cfg.width.dq_bits()) - 1;
            let pairs = (1u32 << ctx.cfg.width.dqs_pairs()) - 1;
            out.dq = o.dq;
            out.dq_oe = dq_mask;
            out.dqs_t = o.dqs_t;
            out.dqs_c = o.dqs_c;
            out.dqs_oe = pairs;
            self.driving = true;
        } else if self.driving {
            out.dq_oe = 0;
            out.dqs_oe = 0;
            self.driving = false;
        }
    }

    fn on_reset(&mut self) {
        self.commands_seen = false;
        self.reset_required = false;
        self.driving = false;
    }
}
