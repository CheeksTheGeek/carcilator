// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-LP4NVM: for every rule of the registry a negative case (the limit missed by one step: exactly that rule is reported) and an
//! at-limit positive case (clean), at a slow and a fast clock and, for the `max(MSV, n nCK)` rules, with a large and a small MSV so that both
//! arms of every `max()` are the binding one in some run. The limits are written out by hand here from the standard's tables (not read back
//! from `timing.toml`). `catalogue_gate` fails when a rule of the registry has no case and no documented reason.
mod common;
use common::*;
use lpddr4x_nvm::*;

#[path = "chk/cbt.rs"]
mod cbt;
#[path = "chk/core.rs"]
mod core_rules;
#[path = "chk/pd.rs"]
mod pd;
#[path = "chk/spi_rules.rs"]
mod spi_rules;

/// The environment of one run.
#[derive(Clone, Copy, Debug)]
pub struct E {
    pub proto: ReadProto,
    pub bls: BlSupport,
    pub rate: u32,
    pub tck: u32,
    pub msv_trcd: u32,
    pub msv_trc: u32,
    pub mbit: u64,
}

impl E {
    pub fn cfg(&self) -> Config {
        let mut c = cfg_for(self.proto, self.bls, self.mbit, self.rate, self.tck);
        c.msv.trcd_ns = self.msv_trcd;
        c.msv.trc_ns = self.msv_trc;
        c
    }
    pub fn bench(&self) -> Bench {
        Bench::up(self.cfg())
    }
    pub fn tck(&self) -> u64 {
        self.tck as u64
    }
    /// Smallest whole number of clocks that satisfies both arms: max(ceil(ps / tCK), n).
    pub fn rq(&self, ps: u64, n: u64) -> u64 {
        ps.div_ceil(self.tck as u64).max(n)
    }
    /// RL of this clock (Table 63).
    pub fn rl(&self) -> u64 {
        lpddr4x_nvm::mr::RL_BY_CODE[rl_code_for(self.tck) as usize] as u64
    }
    pub fn bl(&self) -> u64 {
        if self.bls == BlSupport::Bl32 { 32 } else { 16 }
    }
    /// Smallest k >= 0 with `offset + k * tCK >= ps` and `k >= nck` (an event placed `offset` after a clock edge).
    pub fn min_k(&self, offset: i64, ps: u64, nck: u64) -> u64 {
        let tck = self.tck as i64;
        let mut k = nck as i64;
        while offset + k * tck < ps as i64 {
            k += 1;
        }
        k as u64
    }
}

pub type CaseFn = fn(&E, bool) -> Bench;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Var {
    /// Large MSV (ns arm binds), default.
    Big,
    /// Small MSV (1 ns: the nCK arm of max(MSV, n nCK) binds).
    Small,
}

/// Which clocks a case runs at (a limit one step below the other arm may be inexpressible at one of them: the nCK arm equal to the
/// command length, ...).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clk {
    Both,
    FastOnly,
    SlowOnly,
}

pub struct Case {
    pub rule: Rule,
    pub protos: &'static [ReadProto],
    pub vars: &'static [Var],
    pub f: CaseFn,
    pub clk: Clk,
}

impl Case {
    pub const fn new(rule: Rule, protos: &'static [ReadProto], vars: &'static [Var], f: CaseFn) -> Case {
        Case { rule, protos, vars, f, clk: Clk::Both }
    }
    pub const fn fast(rule: Rule, protos: &'static [ReadProto], vars: &'static [Var], f: CaseFn) -> Case {
        Case { rule, protos, vars, f, clk: Clk::FastOnly }
    }
    pub const fn slow(rule: Rule, protos: &'static [ReadProto], vars: &'static [Var], f: CaseFn) -> Case {
        Case { rule, protos, vars, f, clk: Clk::SlowOnly }
    }
}

pub const ALL_PROTOS: &[ReadProto] = &[ReadProto::Legacy, ReadProto::Modified, ReadProto::ModifiedPre, ReadProto::Nvr];
pub const MOD_PROTOS: &[ReadProto] = &[ReadProto::Modified, ReadProto::ModifiedPre];
pub const NVR: &[ReadProto] = &[ReadProto::Nvr];
pub const ANY: &[ReadProto] = &[ReadProto::Modified];
pub const BIG: &[Var] = &[Var::Big];
pub const BOTH: &[Var] = &[Var::Big, Var::Small];

pub fn bls_of(p: ReadProto) -> BlSupport {
    match p {
        ReadProto::Legacy => BlSupport::Both,
        _ => BlSupport::Bl16,
    }
}

pub fn all_cases() -> Vec<Case> {
    let mut v = Vec::new();
    v.extend(core_rules::cases());
    v.extend(pd::cases());
    v.extend(cbt::cases());
    v.extend(spi_rules::cases());
    v
}

/// Rules without a case, each with the reason (the catalogue gate accepts nothing else).
pub const NO_CASE: &[(Rule, &str)] = &[];

pub fn run_one(c: &Case, clocks: &[(u32, u32)]) {
    for &proto in c.protos {
        for &(rate, tck) in clocks {
            if (c.clk == Clk::FastOnly && (rate, tck) != FAST) || (c.clk == Clk::SlowOnly && (rate, tck) != SLOW) {
                continue;
            }
            for &var in c.vars {
                let (msv_trcd, msv_trc) = if var == Var::Small { (1, 1) } else { (30, 40) };
                let e = E { proto, bls: bls_of(proto), rate, tck, msv_trcd, msv_trc, mbit: 256 };
                let b = (c.f)(&e, false);
                assert_eq!(b.rules(), vec![c.rule], "NEGATIVE {:?} {:?} {:?} tck {}: want exactly this rule; got {:#?}", c.rule, proto, var, tck, b.viol.iter().map(|v| v.to_string()).collect::<Vec<_>>());
                let b = (c.f)(&e, true);
                assert!(b.viol.is_empty(), "AT-LIMIT {:?} {:?} {:?} tck {}: {:#?}", c.rule, proto, var, tck, b.viol.iter().map(|v| v.to_string()).collect::<Vec<_>>());
            }
        }
    }
}

#[test]
fn chk_every_rule_slow_clock() {
    for c in all_cases() {
        run_one(&c, &[SLOW]);
    }
}

#[test]
fn chk_every_rule_fast_clock() {
    for c in all_cases() {
        run_one(&c, &[FAST]);
    }
}

#[test]
fn catalogue_gate() {
    let cases = all_cases();
    let mut missing = Vec::new();
    for r in Rule::ALL {
        if !cases.iter().any(|c| c.rule == *r) && !NO_CASE.iter().any(|(x, _)| x == r) {
            missing.push(r.id());
        }
    }
    assert!(missing.is_empty(), "rules without a CHK case: {missing:?}");
    for (r, why) in NO_CASE {
        assert!(!why.is_empty(), "{r:?} has no reason");
    }
}
