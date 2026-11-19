// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Functional coverage (covergroups, IEEE 1800-2023 clause 19).
//!
//! Elaboration lowers a covergroup to ordinary CIR whose constructor and `sample()` call
//! [`CovDb::exec`] through one system function (`SysFn::Cov`). The interpreter and the native
//! generator share this module, so both backends count identically. A covergroup instance is an
//! `int` handle (1-based; 0 is null) into [`CovDb`]; instances live until the end of the run, so
//! their counts reach the coverage file (`coverage.dat`) even after the SV variable is dropped.
//!
//! Departures from Verilator (`include/verilated_covergroup.{h,cpp}`, `verilated_cov.cpp`): bin
//! matching is a scan over per-bin range lists rather than generated comparison trees and bitmap
//! crosses; instances are never freed (Verilator keeps them too under `--coverage`); the
//! coverage formulas (`coverageSums`, `_vl_cov_calculate`) and the file format are followed.
//!
//! Builder protocol (all numeric arguments are `u128`, strings are `\u{1f}`-separated `text`):
//! see the `op` constants. Values are compared in an order-preserving key space (`key`), so
//! signed coverpoints compare as signed.

use std::collections::BTreeMap;
use std::fmt::Write as _;

/// Operation codes of `SysFn::Cov`.
pub mod op {
    /// text `[type name, file]`, args `[merge_instances, type_weight, write_file]` -> handle.
    pub const NEW: u16 = 1;
    /// args `[h, scope, key, value]`; `scope` is `SCOPE_GROUP`, a coverpoint index, or
    /// `SCOPE_CROSS + cross index`; `key` is an `OPT_*`.
    pub const OPT: u16 = 2;
    /// text `[name, file, line, col]`, args `[h, width, signed]` -> coverpoint index.
    pub const CP: u16 = 3;
    /// text `[name, kind, shape, file, line, col]`, args `[h, cp, count, flags]`. `kind` is
    /// `n`/`i`/`x` (normal/ignore/illegal), `shape` is `s` (single), `a` (array, `count` bins,
    /// 0 for `[]`).
    pub const BIN: u16 = 4;
    /// args `[h, cp, lo, hi]`: a value range of the last bin (or transition item).
    pub const RANGE: u16 = 5;
    /// args `[h, cp, value, mask]`: a wildcard pattern (mask bit 1 = compared) of the last bin.
    pub const WILD: u16 = 6;
    /// args `[h, cp]`: start a transition sequence of the last bin.
    pub const TSEQ: u16 = 7;
    /// args `[h, cp, repeat kind, from, to]`: start an item of the last transition sequence.
    pub const TITEM: u16 = 8;
    /// text `[name]`, args `[h, cp, value]`: an enum value bin (`auto[NAME]`).
    pub const ENUMBIN: u16 = 9;
    /// text `[name, file, line, col]`, args `[h, n, cp...]` -> cross index.
    pub const CROSS: u16 = 10;
    /// args `[h]`: all declarations are made; expand bins, registers the database items.
    pub const FINISH: u16 = 11;
    /// args `[h, value0, enable0, value1, enable1, ..., guard0, guard1, ...]` -> illegal bins
    /// hit. The guards are those of the bins declared with `BIN_IFF` and of the crosses marked
    /// by `XIFF`, in declaration order.
    pub const SAMPLE: u16 = 12;
    /// text `[scope]`, args `[h]` -> the report of the first pending illegal hit, empty when
    /// none: `file:line: Assertion failed in <scope>.sample: message`.
    pub const ILLMSG: u16 = 13;
    /// args `[h]` -> real, `get_inst_coverage()`.
    pub const INST_COV: u16 = 14;
    /// text `[type name]`, args `[merge, type_weight]` -> real, `get_coverage()`.
    pub const TYPE_COV: u16 = 15;
    /// args `[h]`: `start()`.
    pub const START: u16 = 16;
    /// args `[h]`: `stop()`.
    pub const STOP: u16 = 17;
    /// text `[name]`, args `[h]`: `set_inst_name`.
    pub const SETNAME: u16 = 18;
    /// args `[h, scope]` -> real: the coverage of one item.
    pub const ITEM_COV: u16 = 19;
    /// No effect: a void-typed result for a statement-level call.
    pub const NOP: u16 = 20;
    /// text `[name, kind, file, line, col]`, args `[h, cross, has_guard]`: start an explicit cross bin; the
    /// `XLEAF`/`XRANGE`/`XNOT`/`XAND`/`XOR` that follow build its selection in postfix order.
    pub const XBIN: u16 = 21;
    /// text `[bin name]` (empty: every bin), args `[h, cross, dimension]`: `binsof(cp.bin)`.
    pub const XLEAF: u16 = 22;
    /// args `[h, cross, lo, hi]`: a value range of the last leaf's `intersect`.
    pub const XRANGE: u16 = 23;
    /// args `[h, cross]`: `!`, `&&` and `||` on the selection stack.
    pub const XNOT: u16 = 24;
    pub const XAND: u16 = 25;
    pub const XOR: u16 = 26;
    /// text `[value]`, args `[h, scope, key]`: set a string option (`option.name`, `.comment`).
    pub const OPT_STR: u16 = 27;
    /// args `[h, scope, key]` -> string option.
    pub const OPT_GETS: u16 = 28;
    /// args `[h, scope, key]` -> integer option.
    pub const OPT_GET: u16 = 29;
    /// text `[type name]`, args `[key, value]`: set a type option at run time.
    pub const TOPT_SET: u16 = 30;
    /// text `[type name]`, args `[key, default]` -> the type option.
    pub const TOPT_GET: u16 = 31;
    /// args `[owner]` -> `owner` if nonzero, else a fresh owner token (one per module instance).
    pub const OWNER: u16 = 32;
    /// text `[type name]`, args `[owner, prev]` -> the first instance handle after `prev` that
    /// the owner constructed from that type (0: none). Clocked covergroups sample through it.
    pub const NEXT: u16 = 33;
    /// args `[h, cross]`: the cross has an `iff` guard (a slot of `SAMPLE`).
    pub const XIFF: u16 = 34;
    /// args `[h, cp, value, mask, width, signed]`: the full-width wildcard pattern of the last
    /// array bin (`WILD` carries it cut to the coverpoint's width).
    pub const WILDX: u16 = 35;
    /// args `[h]` -> the source line of the first pending illegal hit (0: none).
    pub const ILLLINE: u16 = 36;
    /// args `[h, cp, lo, hi, cond]`: `RANGE`, taken only when `cond` is nonzero (one candidate
    /// value of a bin's `with` clause, IEEE 1800-2023 19.5.1.1).
    pub const WRANGE: u16 = 37;
    /// args `[h, scope, which]` -> covered (`which` 0) or total (1) bins of a coverpoint, a cross
    /// (`SCOPE_CROSS + index`) or the whole instance (`SCOPE_GROUP`): `get_inst_coverage(c, t)`.
    pub const COUNTS: u16 = 38;
    /// text `[type name]`, args `[merge, scope, which]` -> the same, over every instance of the
    /// type: `get_coverage(c, t)`.
    pub const TCOUNTS: u16 = 39;
    /// text `[type name]`, args `[merge, scope]` -> real: `get_coverage()` of one coverpoint or
    /// cross over every instance of the type (19.11.3).
    pub const TITEM_COV: u16 = 40;
    /// text `[formal name]`, args `[h, value]`: the value a constructor argument had at `new`.
    pub const ARGSET: u16 = 41;
    /// text `[formal name]`, args `[h]` -> the stored value (0 if none): read when sampling.
    pub const ARGGET: u16 = 42;
    /// no args -> real: `$get_coverage()`, the overall coverage of all covergroup types.
    pub const OVERALL: u16 = 43;
    /// args `[h, cross, matches, n, dim_1..dim_n]`: wrap the selection on top of the stack in a
    /// `with` filter over the cross items `dim_1..dim_n` (19.6.1.2); `matches` is the number of
    /// value tuples that must satisfy it (`u128::MAX`: all, `$`).
    pub const XWBEGIN: u16 = 44;
    /// args `[h, cross, cond, v_1..v_n]`: the value tuple `v` of the filter's items satisfies the
    /// filter when `cond` is nonzero.
    pub const XWTUP: u16 = 45;
}

/// `OPT` scope of the covergroup itself.
pub const SCOPE_GROUP: u128 = u128::MAX;
/// `OPT` scope offset of crosses.
pub const SCOPE_CROSS: u128 = 1 << 32;

/// `OPT` keys.
pub const OPT_WEIGHT: u128 = 1;
pub const OPT_GOAL: u128 = 2;
pub const OPT_AT_LEAST: u128 = 3;
pub const OPT_AUTO_BIN_MAX: u128 = 4;
pub const OPT_PER_INSTANCE: u128 = 5;
pub const OPT_TYPE_WEIGHT: u128 = 6;
pub const OPT_MERGE: u128 = 7;
pub const OPT_NAME: u128 = 8;
pub const OPT_COMMENT: u128 = 9;
/// `option.get_inst_coverage`: a merged covergroup's `get_inst_coverage()` is its own.
pub const OPT_GET_INST: u128 = 10;
/// `option.cross_retain_auto_bins` of a cross (default 1, 19.7.1).
pub const OPT_CROSS_RETAIN: u128 = 11;

/// `BIN` flag bits.
pub const BIN_WILDCARD: u128 = 1;
pub const BIN_DEFAULT: u128 = 2;
pub const BIN_TRANS: u128 = 4;
/// The bin has an `iff` guard: the sample carries its value after the coverpoint pairs, in
/// declaration order (`op::SAMPLE`).
pub const BIN_IFF: u128 = 8;
/// The bin declares no value set (`bins b[4];`): it takes the values of the coverpoint.
pub const BIN_NOSET: u128 = 16;

/// A value of up to 128 bits from the limbs of a value plane (unknown bits read as 0).
pub fn limbs_u128(val: &[u64], unk: &[u64]) -> u128 {
    let l = |i: usize| val.get(i).copied().unwrap_or(0) & !unk.get(i).copied().unwrap_or(0);
    u128::from(l(0)) | (u128::from(l(1)) << 64)
}

/// What a call returns.
#[derive(Clone, Debug, PartialEq)]
pub enum Ret {
    Void,
    Int(u64),
    Real(f64),
    Str(String),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Normal,
    Ignore,
    Illegal,
}

#[derive(Clone, Debug, Default)]
struct TItem {
    ranges: Vec<(i128, i128)>,
    /// Repetition: kind (0 none, 1 `[*]`, 2 `[=]`, 3 `[->]`), minimum and maximum count.
    rep: (u8, u128, u128),
}

#[derive(Clone, Debug)]
struct Bin {
    name: String,
    /// The declaration's name (`b` of `b[3]`).
    decl: String,
    kind: Kind,
    deflt: bool,
    ranges: Vec<(i128, i128)>,
    pats: Vec<(u128, u128)>,
    /// The patterns at their own width (value, mask, width, signed); they decide matching.
    wpats: Vec<(u128, u128, u32, bool)>,
    /// Transition sequences (alternatives), each a list of items.
    seqs: Vec<Vec<TItem>>,
    /// Partial matches of each flattened sequence: the number of items matched so far.
    state: Vec<Vec<usize>>,
    /// The flattened alternatives of `seqs`.
    flat: Vec<Vec<TStep>>,
    /// `flat` and `state` are built (an empty `flat` is then a bin with no sequence left).
    flat_ready: bool,
    count: u64,
    file: String,
    line: u32,
    col: u32,
    /// Normal bin that keeps a value no ignore/illegal bin excludes.
    live: bool,
    /// Index of the `iff` guard among the sample's guards.
    guard: Option<usize>,
}

/// A declaration, expanded to bins by `FINISH`.
#[derive(Clone, Debug)]
struct Decl {
    name: String,
    kind: Kind,
    /// 's' single, 'a' array
    shape: char,
    count: u64,
    flags: u128,
    ranges: Vec<(i128, i128)>,
    pats: Vec<(u128, u128)>,
    seqs: Vec<Vec<TItem>>,
    file: String,
    line: u32,
    col: u32,
    /// An automatic or enum bin (declared by AUTO/ENUMBIN, not by the user).
    auto: Option<AutoKind>,
    guard: Option<usize>,
    /// Full-width patterns of a wildcard array: value, mask, width, signed.
    wpats: Vec<(u128, u128, u32, bool)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum AutoKind {
    /// `bins auto[N]` style, with the computed count.
    Numbered,
    Enum,
}

#[derive(Clone, Debug, Default)]
struct Cp {
    name: String,
    file: String,
    line: u32,
    col: u32,
    width: u32,
    signed: bool,
    opts: BTreeMap<u128, u128>,
    decls: Vec<Decl>,
    bins: Vec<Bin>,
    /// Indices of the normal bins hit by the current sample.
    hits: Vec<usize>,
    prev: Option<i128>,
    /// Normal, live bins (the cross dimension), as bin indices.
    normal: Vec<usize>,
    /// Disjoint value ranges of the plain bins, sorted, with their bins: sampling is a binary
    /// search (`None`: the ranges overlap, every bin is scanned).
    fast: Option<Vec<(i128, i128, usize)>>,
    /// Bins the index does not hold (wildcard, transition, default).
    slow: Vec<usize>,
    /// Default bins.
    deflts: Vec<usize>,
    /// `--coverage-max-bins`: the most bins a bin array may create.
    max_bins: u64,
    /// A real coverpoint: samples and bounds are `f64` bits, compared as numbers (`realkey`).
    real: bool,
}

/// Do the patterns exclude every value: all `2^k` values of the `k` bits some mask constrains?
fn pats_cover_all(pats: &[(u128, u128)]) -> bool {
    let mut masks: Vec<u128> = pats.iter().map(|p| p.1).collect();
    masks.sort_unstable();
    masks.dedup();
    masks.into_iter().any(|m| {
        let pc = m.count_ones();
        if pc > 16 {
            return false;
        }
        let mut seen: Vec<u128> = pats.iter().filter(|p| p.1 == m).map(|p| p.0 & m).collect();
        seen.sort_unstable();
        seen.dedup();
        seen.len() == 1usize << pc
    })
}

/// The order-preserving key of the bits of an `f64` (`-0.0` is `0.0`).
fn realkey(bits: u64) -> i128 {
    let b = if bits == 1 << 63 { 0 } else { bits };
    i128::from(if b >> 63 == 1 { !b } else { b | 1 << 63 })
}

#[derive(Clone, Debug)]
struct XBin {
    name: String,
    kind: Kind,
    count: u64,
    /// For automatic bins: the bin index per dimension (index into `Cp::normal`).
    file: String,
    line: u32,
    col: u32,
}

/// A cross bin selection (`binsof(cp.bin) intersect {..}` combined with `!`, `&&`, `||`).
#[derive(Clone, Debug)]
enum Sel {
    Leaf {
        dim: usize,
        name: String,
        ranges: Vec<(i128, i128)>,
    },
    Not(Box<Sel>),
    And(Box<Sel>, Box<Sel>),
    Or(Box<Sel>, Box<Sel>),
    /// `sub with (filter) matches m`: the bin tuples of `sub` that hold at least `matches` value
    /// tuples satisfying the filter. `tuples` are the satisfying value tuples of the items `dims`.
    With {
        sub: Box<Sel>,
        dims: Vec<usize>,
        tuples: Vec<Vec<i128>>,
        matches: u128,
    },
}

#[derive(Clone, Debug)]
struct XExp {
    name: String,
    kind: Kind,
    count: u64,
    file: String,
    line: u32,
    col: u32,
    stack: Vec<Sel>,
    /// Linear tuple indices the selection holds.
    tuples: Vec<usize>,
    /// Index of the bin's `iff` guard among the sample's guards.
    guard: Option<usize>,
}

#[derive(Clone, Debug, Default)]
struct Cross {
    name: String,
    file: String,
    line: u32,
    col: u32,
    cps: Vec<usize>,
    opts: BTreeMap<u128, u128>,
    bins: Vec<XBin>,
    exp: Vec<XExp>,
    /// Linear tuple index to the automatic bin holding it (`usize::MAX`: claimed by an explicit
    /// bin).
    auto_of: Vec<usize>,
    /// Linear tuple index to the explicit bins selecting it.
    owners: std::collections::HashMap<usize, Vec<usize>>,
    sizes: Vec<usize>,
    /// Index of the cross's `iff` guard among the sample's guards.
    guard: Option<usize>,
}

#[derive(Clone, Debug, Default)]
struct Inst {
    tyname: String,
    type_weight: i64,
    opts: BTreeMap<u128, u128>,
    cps: Vec<Cp>,
    crosses: Vec<Cross>,
    stopped: bool,
    inst_name: String,
    pending: Vec<String>,
    finished: bool,
    strs: BTreeMap<u128, String>,
    /// Constructor argument values by formal name (`op::ARGSET`).
    cargs: BTreeMap<String, u128>,
    /// The module instance that constructed it (0: none; see [`op::OWNER`]).
    owner: u128,
    /// `type_option.merge_instances`: the instances of the type count as one.
    merge: bool,
    /// Guards declared so far (bins with `BIN_IFF`, crosses with `XIFF`).
    guards: usize,
    max_bins: u64,
}

impl Inst {
    /// Add the hits of another instance of the same type.
    fn add_hits(&mut self, o: &Inst) {
        for (a, b) in self.cps.iter_mut().zip(&o.cps) {
            for (x, y) in a.bins.iter_mut().zip(&b.bins) {
                x.count += y.count;
            }
        }
        for (a, b) in self.crosses.iter_mut().zip(&o.crosses) {
            for (x, y) in a.bins.iter_mut().zip(&b.bins) {
                x.count += y.count;
            }
            for (x, y) in a.exp.iter_mut().zip(&b.exp) {
                x.count += y.count;
            }
        }
    }

    fn next_guard(&mut self) -> usize {
        self.guards += 1;
        self.guards - 1
    }
}

/// The coverage state of one run.
#[derive(Default, Debug)]
pub struct CovDb {
    insts: Vec<Inst>,
    /// Type options assigned at run time, by `(type name, key)`.
    type_opts: std::collections::HashMap<(String, u128), u128>,
    /// `--coverage` was given: the run writes the coverage file at the end.
    pub write_file: bool,
    /// Last owner token handed out.
    owners: u128,
    /// Code coverage points (line, branch, toggle, expression, user, FSM).
    pub pts: crate::covpts::Registry,
}

/// A pending illegal-bin report: `file:line` and the message, `\u{1f}`-separated.
fn illegal_msg(file: &str, line: u32, msg: &str) -> String {
    let base = file.rsplit('/').next().unwrap_or(file);
    format!("{base}:{line}\u{1f}{msg}")
}

fn opt(m: &BTreeMap<u128, u128>, k: u128, d: u128) -> u128 {
    m.get(&k).copied().unwrap_or(d)
}

/// The mathematical value of a coverpoint sample: sign-extended if the coverpoint is signed.
/// Bin bounds are mathematical integers too (a bound `-1` of an unsigned coverpoint holds no
/// value), so comparisons never wrap.
fn key(v: u128, width: u32, signed: bool) -> i128 {
    let w = width.clamp(1, 128);
    let mask = if w == 128 {
        u128::MAX
    } else {
        (1u128 << w) - 1
    };
    let v = v & mask;
    if signed && w < 128 && (v >> (w - 1)) & 1 == 1 {
        (v | !mask) as i128
    } else {
        v as i128
    }
}

/// Sort and merge overlapping or adjacent ranges.
fn merge_ranges(mut v: Vec<(i128, i128)>) -> Vec<(i128, i128)> {
    v.sort_unstable();
    let mut out: Vec<(i128, i128)> = Vec::with_capacity(v.len());
    for (l, h) in v {
        match out.last_mut() {
            Some(last) if l <= last.1.saturating_add(1) => last.1 = last.1.max(h),
            _ => out.push((l, h)),
        }
    }
    out
}

/// Do `ranges` hold a value outside `excl` (sorted and merged by [`merge_ranges`])?
fn has_value_outside(ranges: &[(i128, i128)], excl: &[(i128, i128)]) -> bool {
    for &(lo, hi) in ranges {
        if lo > hi {
            continue;
        }
        let i = excl.partition_point(|&(_, eh)| eh < lo);
        match excl.get(i) {
            Some(&(el, eh)) if el <= lo => {
                if eh < hi {
                    return true;
                }
            }
            _ => return true,
        }
    }
    false
}

fn field(text: &str, i: usize) -> &str {
    text.split('\u{1f}').nth(i).unwrap_or("")
}

fn num(text: &str, i: usize) -> u32 {
    field(text, i).parse().unwrap_or(0)
}

impl Cp {
    fn k(&self, v: u128) -> i128 {
        if self.real {
            return realkey(v as u64);
        }
        key(v, self.width, self.signed)
    }

    fn matches(&self, bin: &Bin, kv: i128, raw: u128) -> bool {
        if bin.ranges.iter().any(|&(lo, hi)| lo <= kv && kv <= hi) {
            return true;
        }
        let mask = if self.width >= 128 {
            u128::MAX
        } else {
            (1u128 << self.width) - 1
        };
        if !bin.wpats.is_empty() {
            return bin.wpats.iter().any(|p| self.pat_match(raw & mask, p));
        }
        bin.pats
            .iter()
            .any(|&(val, m)| (raw & mask & m) == (val & m))
    }

    /// The values of a coverpoint of at most 16 bits that a bin holds, in increasing order.
    fn bin_values(&self, bin: &Bin) -> Option<Vec<i128>> {
        if self.width > 16 {
            return None;
        }
        let (lo, hi) = if self.signed {
            (
                -(1i128 << (self.width - 1)),
                (1i128 << (self.width - 1)) - 1,
            )
        } else {
            (0, (1i128 << self.width) - 1)
        };
        let mask = (1u128 << self.width) - 1;
        Some(
            (lo..=hi)
                .filter(|&kv| self.matches(bin, kv, (kv as u128) & mask))
                .collect(),
        )
    }

    /// A `w`-bit sample against a pattern of its own width: the sample extends to the pattern by
    /// the pattern's signing; a pattern narrower than the sample matches only values it holds
    /// without loss.
    fn pat_match(&self, raw: u128, &(val, m, pw, ps): &(u128, u128, u32, bool)) -> bool {
        let w = self.width;
        let ext = |v: u128, from: u32| -> u128 {
            if ps && from < 128 && (v >> (from - 1)) & 1 == 1 {
                v | (u128::MAX << from)
            } else {
                v
            }
        };
        let wmask = if w >= 128 {
            u128::MAX
        } else {
            (1u128 << w) - 1
        };
        let pmask = if pw >= 128 {
            u128::MAX
        } else {
            (1u128 << pw) - 1
        };
        if pw >= w {
            let e = if pw > w { ext(raw, w) & pmask } else { raw };
            (e & m) == (val & m)
        } else {
            let t = raw & pmask;
            ext(t, pw) & wmask == raw && (t & m) == (val & m)
        }
    }

    /// The `w`-bit sample a pattern value stands for, if the value takes part (IEEE 1800-2023
    /// 19.5.7).
    fn pat_raw(&self, p: u128, pw: u32, ps: bool) -> Option<u128> {
        let w = self.width;
        let wmask = if w >= 128 {
            u128::MAX
        } else {
            (1u128 << w) - 1
        };
        let ext = |v: u128, from: u32, to: u32| -> u128 {
            let r = if ps && from < 128 && (v >> (from - 1)) & 1 == 1 {
                v | (u128::MAX << from)
            } else {
                v
            };
            if to >= 128 {
                r
            } else {
                r & ((1u128 << to) - 1)
            }
        };
        if pw >= w {
            let raw = p & wmask;
            (pw == w || ext(raw, w, pw) == p).then_some(raw)
        } else {
            Some(ext(p, pw, w))
        }
    }

    /// Does the pattern match some value of the coverpoint's type? Patterns with many free
    /// bits are taken to.
    fn pat_nonempty(&self, &(val, m, pw, ps): &(u128, u128, u32, bool)) -> bool {
        let full = if pw >= 128 {
            u128::MAX
        } else {
            (1u128 << pw) - 1
        };
        let free = full & !m;
        if free.count_ones() > 20 {
            return true;
        }
        let mut sub = free;
        loop {
            if self.pat_raw((val & m) | sub, pw, ps).is_some() {
                return true;
            }
            if sub == 0 {
                return false;
            }
            sub = (sub - 1) & free;
        }
    }

    fn build_index(&mut self) {
        let mut ix: Vec<(i128, i128, usize)> = Vec::new();
        self.slow.clear();
        self.deflts.clear();
        for (bi, b) in self.bins.iter().enumerate() {
            if b.deflt {
                self.deflts.push(bi);
            } else if !b.pats.is_empty() || !b.seqs.is_empty() {
                self.slow.push(bi);
            } else {
                ix.extend(b.ranges.iter().map(|&(l, h)| (l, h, bi)));
            }
        }
        ix.sort_unstable();
        let disjoint = ix.windows(2).all(|w| w[0].1 < w[1].0);
        self.fast = disjoint.then_some(ix);
    }

    /// The bins a value can hit (ascending), the default bins aside.
    fn candidates(&self, kv: i128) -> Vec<usize> {
        let Some(ix) = &self.fast else {
            return (0..self.bins.len())
                .filter(|i| !self.deflts.contains(i))
                .collect();
        };
        let mut c: Vec<usize> = self.slow.clone();
        let i = ix.partition_point(|&(_, h, _)| h < kv);
        if let Some(&(l, h, bi)) = ix.get(i)
            && l <= kv
            && kv <= h
        {
            c.push(bi);
        }
        c.sort_unstable();
        c.dedup();
        c
    }

    fn all_excl_ranges(&self) -> Vec<(i128, i128)> {
        let mut v = Vec::new();
        for b in &self.bins {
            if b.kind != Kind::Normal && b.seqs.is_empty() {
                v.extend(b.ranges.iter().copied());
            }
        }
        v
    }

    /// The domain of the coverpoint as mathematical values.
    fn domain(&self) -> (i128, i128) {
        if self.real {
            return (0, i128::from(u64::MAX));
        }
        let w = self.width.clamp(1, 128);
        if w >= 127 {
            return if self.signed {
                (i128::MIN, i128::MAX)
            } else {
                (0, i128::MAX)
            };
        }
        if self.signed {
            (-(1i128 << (w - 1)), (1i128 << (w - 1)) - 1)
        } else {
            (0, (1i128 << w) - 1)
        }
    }

    fn expand(&mut self, auto_max_default: u64) {
        let max_bins = self.max_bins.max(1);
        let (dlo, dhi) = self.domain();
        let decls = std::mem::take(&mut self.decls);
        let user_normal = decls
            .iter()
            .any(|d| d.kind == Kind::Normal && d.auto.is_none() && d.flags & BIN_DEFAULT == 0);
        let mut out: Vec<Bin> = Vec::new();
        let mk = |d: &Decl, name: String, ranges: Vec<(i128, i128)>| Bin {
            name,
            decl: d.name.clone(),
            kind: d.kind,
            deflt: d.flags & BIN_DEFAULT != 0,
            ranges,
            pats: d.pats.clone(),
            wpats: d.wpats.clone(),
            seqs: d.seqs.clone(),
            state: Vec::new(),
            flat: Vec::new(),
            flat_ready: false,
            count: 0,
            file: d.file.clone(),
            line: d.line,
            col: d.col,
            live: true,
            guard: d.guard,
        };
        let clip = |r: &[(i128, i128)]| -> Vec<(i128, i128)> {
            r.iter()
                .filter_map(|&(l, h)| {
                    let (l, h) = (l.max(dlo), h.min(dhi));
                    (l <= h).then_some((l, h))
                })
                .collect()
        };
        let mut auto_decl: Option<Decl> = None;
        for d in &decls {
            if d.auto == Some(AutoKind::Numbered) {
                auto_decl = Some(d.clone());
                continue;
            }
            if d.auto == Some(AutoKind::Enum) {
                out.push(mk(d, d.name.clone(), d.ranges.clone()));
                continue;
            }
            let mut conv: Option<usize> = None;
            let mut ranges = clip(&d.ranges);
            if d.shape == 'a'
                && d.flags & BIN_NOSET != 0
                && d.ranges.is_empty()
                && d.pats.is_empty()
                && d.seqs.is_empty()
                && d.flags & BIN_DEFAULT == 0
            {
                // `bins auto[4];`: the values of the coverpoint.
                ranges = vec![(dlo, dhi)];
            }
            if d.shape == 'a' && !d.seqs.is_empty() {
                // `bins b[] = (..), (..)`: a bin for each bounded sequence the sets stand for
                // (IEEE 1800-2023 19.5.2), named `b[v1=>v2]`.
                for seq in &d.seqs {
                    for (nm, items) in array_seqs(seq, dlo, dhi, max_bins as usize) {
                        let mut b = mk(d, format!("{}[{}]", d.name, nm), Vec::new());
                        b.seqs = vec![items];
                        out.push(b);
                    }
                }
                continue;
            }
            if d.shape != 'a' || !d.seqs.is_empty() {
                let mut b = mk(d, d.name.clone(), ranges);
                // A transition item range is clipped by the sampler, not here.
                if !d.seqs.is_empty() {
                    b.ranges = Vec::new();
                }
                out.push(b);
                continue;
            }
            if d.flags & BIN_WILDCARD != 0 && !d.pats.is_empty() {
                // A wildcard array holds the values its patterns match, a bin for each, named
                // by the value (IEEE 1800-2023 19.5.4); more than --coverage-max-bins of them
                // are not made into bins.
                let pw_full = |w: u32| {
                    if w >= 128 {
                        u128::MAX
                    } else {
                        (1u128 << w) - 1
                    }
                };
                let nvals: u128 = d
                    .wpats
                    .iter()
                    .map(|&(_, m, w, _)| {
                        let free = (pw_full(w) & !m).count_ones();
                        if free >= 64 { u128::MAX } else { 1u128 << free }
                    })
                    .fold(0, u128::saturating_add);
                if nvals > u128::from(max_bins) {
                    if d.kind != Kind::Normal {
                        // An ignore or illegal array still excludes or checks all its values,
                        // as one bin.
                        let mut b = mk(d, d.name.clone(), Vec::new());
                        b.pats = d.pats.clone();
                        out.push(b);
                    }
                    continue;
                }
                let mut vals: Vec<(i128, i128)> = d.ranges.clone();
                for &(val, m, pw, psigned) in &d.wpats {
                    let full = pw_full(pw);
                    let free = full & !m;
                    let mut sub = free;
                    loop {
                        let n: Option<i128> = self
                            .pat_raw((val & m) | sub, pw, psigned)
                            .map(|r| self.k(r));
                        if let Some(v) = n {
                            vals.push((v, v));
                        }
                        if sub == 0 {
                            break;
                        }
                        sub = (sub - 1) & free;
                    }
                }
                let vals = clip(&merge_ranges(vals));
                if d.count == 0 {
                    for &(l, h) in &vals {
                        for v in l..=h {
                            let mut b = mk(d, format!("{}[{}]", d.name, v), vec![(v, v)]);
                            b.pats.clear();
                            b.wpats.clear();
                            out.push(b);
                        }
                    }
                    continue;
                }
                ranges = vals;
                conv = Some(out.len());
            }
            let total: u128 = ranges.iter().map(|&(l, h)| (h - l) as u128 + 1).sum();
            if total == 0 {
                continue;
            }
            let wanted = if d.count == 0 {
                total
            } else {
                u128::from(d.count).min(total)
            };
            if wanted > u128::from(max_bins) {
                if d.kind != Kind::Normal {
                    out.push(mk(d, d.name.clone(), ranges));
                }
                continue;
            }
            let n: u128 = if d.count == 0 {
                total.min(u128::from(max_bins))
            } else {
                u128::from(d.count).min(total)
            };
            let per = (total / n).max(1);
            // Split the flattened list into n groups of `per` values (the last takes the rest).
            let mut cur: Vec<(i128, i128)> = Vec::new();
            let mut cur_n: u128 = 0;
            let mut bin_i: u128 = 0;
            for &(lo, hi) in &ranges {
                let mut l = lo;
                loop {
                    let remaining = (hi - l) as u128 + 1;
                    let room = if bin_i + 1 == n {
                        u128::MAX
                    } else {
                        per - cur_n
                    };
                    let take = remaining.min(room);
                    cur.push((l, l + (take - 1) as i128));
                    cur_n += take;
                    if bin_i + 1 != n && cur_n == per {
                        out.push(mk(
                            d,
                            format!("{}[{}]", d.name, bin_i),
                            std::mem::take(&mut cur),
                        ));
                        bin_i += 1;
                        cur_n = 0;
                    }
                    if take == remaining {
                        break;
                    }
                    l += take as i128;
                }
            }
            if !cur.is_empty() {
                out.push(mk(
                    d,
                    format!("{}[{}]", d.name, bin_i),
                    std::mem::take(&mut cur),
                ));
            }
            // The patterns became the values of the bins.
            if let Some(st) = conv {
                for b in &mut out[st..] {
                    b.pats.clear();
                    b.wpats.clear();
                }
            }
        }
        if let Some(d) = auto_decl.filter(|_| !user_normal) {
            let total = (dhi - dlo) as u128 + 1;
            let amax = u128::from(if d.count > 0 {
                d.count
            } else {
                auto_max_default
            });
            // `option.auto_bin_max = 0` makes no bins.
            let n = total.min(amax);
            let per = total.checked_div(n).unwrap_or(0);
            for i in 0..n {
                let lo = dlo + (i * per) as i128;
                let hi = if i + 1 == n {
                    dhi
                } else {
                    lo + (per - 1) as i128
                };
                out.push(mk(&d, format!("auto_{i}"), vec![(lo, hi)]));
            }
        }
        self.bins = out;
    }
}

impl Inst {
    fn finish(&mut self) {
        if self.finished {
            return;
        }
        self.finished = true;
        let abm_g = opt(&self.opts, OPT_AUTO_BIN_MAX, 64) as u64;
        let at_g = opt(&self.opts, OPT_AT_LEAST, 1);
        for cp in &mut self.cps {
            let abm = opt(&cp.opts, OPT_AUTO_BIN_MAX, u128::from(abm_g)) as u64;
            cp.opts.entry(OPT_AT_LEAST).or_insert(at_g);
            cp.max_bins = self.max_bins;
            cp.expand(abm);
            let excl = merge_ranges(cp.all_excl_ranges());
            for b in &mut cp.bins {
                if b.kind == Kind::Normal && !b.deflt && b.seqs.is_empty() && b.pats.is_empty() {
                    b.live = has_value_outside(&b.ranges, &excl);
                }
            }
            // A wildcard bin none of whose patterns matches a value of the type holds no value.
            let dead: Vec<usize> = cp
                .bins
                .iter()
                .enumerate()
                .filter(|(_, b)| {
                    b.kind == Kind::Normal
                        && !b.deflt
                        && b.seqs.is_empty()
                        && b.ranges.is_empty()
                        && !b.wpats.is_empty()
                        && !b.wpats.iter().any(|w| cp.pat_nonempty(w))
                })
                .map(|(i, _)| i)
                .collect();
            for i in dead {
                cp.bins[i].live = false;
            }
            // A wildcard bin whose every pattern lies inside an ignore or illegal pattern holds no
            // value.
            let excl_pats: Vec<(u128, u128)> = cp
                .bins
                .iter()
                .filter(|b| b.kind != Kind::Normal && b.seqs.is_empty())
                .flat_map(|b| {
                    b.wpats
                        .iter()
                        .filter(|w| w.2 == cp.width)
                        .map(|w| (w.0, w.1))
                })
                .collect();
            if pats_cover_all(&excl_pats) {
                // Patterns that together exclude every value leave no automatic bin.
                for b in &mut cp.bins {
                    if b.kind == Kind::Normal && b.pats.is_empty() && b.wpats.is_empty() {
                        b.live = false;
                    }
                }
            }
            if !excl_pats.is_empty() {
                for b in &mut cp.bins {
                    if b.kind == Kind::Normal
                        && !b.deflt
                        && b.seqs.is_empty()
                        && b.ranges.is_empty()
                        && !b.wpats.is_empty()
                    {
                        // Every pattern of the same width inside an exclusion pattern.
                        b.live &= !b.wpats.iter().all(|&(v, m, pw, _)| {
                            pw == cp.width
                                && excl_pats
                                    .iter()
                                    .any(|&(iv, im)| im & !m == 0 && (v ^ iv) & im == 0)
                        });
                    }
                }
            }
            // A transition sequence of a bin that cannot match without also matching an ignored or
            // illegal sequence is removed from the bin (IEEE 1800-2023 19.5.5, 19.5.6); a bin
            // left with none holds no sequence and is excluded from coverage.
            let excl_seqs: Vec<Vec<TStep>> = cp
                .bins
                .iter()
                .filter(|b| b.kind != Kind::Normal)
                .flat_map(|b| b.seqs.iter().flat_map(|q| flatten_seq(q)))
                .collect();
            if !excl_seqs.is_empty() {
                for b in &mut cp.bins {
                    if b.kind != Kind::Normal || b.deflt || b.seqs.is_empty() {
                        continue;
                    }
                    b.flat = b
                        .seqs
                        .iter()
                        .flat_map(|q| flatten_seq(q))
                        .filter(|f| !f.is_empty() && !excl_seqs.iter().any(|x| seq_contains(f, x)))
                        .collect();
                    b.state = b.flat.iter().map(|_| Vec::new()).collect();
                    b.flat_ready = true;
                    b.live = !b.flat.is_empty();
                }
            }
            cp.build_index();
            cp.normal = cp
                .bins
                .iter()
                .enumerate()
                .filter(|(_, b)| b.kind == Kind::Normal && !b.deflt && b.live)
                .map(|(i, _)| i)
                .collect();
        }
        for x in 0..self.crosses.len() {
            let at = opt(&self.crosses[x].opts, OPT_AT_LEAST, at_g);
            self.crosses[x].opts.insert(OPT_AT_LEAST, at);
            let dims: Vec<usize> = self.crosses[x].cps.clone();
            let sizes: Vec<usize> = dims.iter().map(|&c| self.cps[c].normal.len()).collect();
            let total: usize = sizes.iter().product();
            // Explicit bins: the tuples their selections hold.
            let mut exp = std::mem::take(&mut self.crosses[x].exp);
            let mut owners: std::collections::HashMap<usize, Vec<usize>> = Default::default();
            if !sizes.is_empty() && total > 0 {
                for (ei, e) in exp.iter_mut().enumerate() {
                    let Some(root) = e.stack.pop() else { continue };
                    for lin in 0..total {
                        let mut rem = lin;
                        let mut idx = vec![0usize; dims.len()];
                        for d in (0..dims.len()).rev() {
                            idx[d] = rem % sizes[d];
                            rem /= sizes[d];
                        }
                        if self.sel_holds(&root, &dims, &idx) {
                            e.tuples.push(lin);
                            owners.entry(lin).or_default().push(ei);
                        }
                    }
                }
            }
            // The tuples an ignore or illegal bin holds belong to no normal bin (IEEE 1800-2023
            // 19.6.1.3), whatever the order of declaration; a normal bin left empty is dropped.
            let excl: std::collections::HashSet<usize> = exp
                .iter()
                .filter(|e| e.kind != Kind::Normal)
                .flat_map(|e| e.tuples.iter().copied())
                .collect();
            if !excl.is_empty() {
                owners.clear();
                for (ei, e) in exp.iter_mut().enumerate() {
                    if e.kind == Kind::Normal {
                        e.tuples.retain(|l| !excl.contains(l));
                    }
                    for &l in &e.tuples {
                        owners.entry(l).or_default().push(ei);
                    }
                }
            }
            // Automatic bins: the product of the live normal bins, less what explicit bins hold.
            let mut bins = Vec::new();
            let mut auto_of = vec![usize::MAX; total];
            // `cross_retain_auto_bins = 0`: any explicit (normal) cross bin removes the automatic ones
            let retain = opt(&self.crosses[x].opts, OPT_CROSS_RETAIN, 1) != 0
                || !exp.iter().any(|e| e.kind == Kind::Normal);
            if retain && !sizes.is_empty() && total > 0 {
                let mut idx = vec![0usize; dims.len()];
                for (lin, slot) in auto_of.iter_mut().enumerate() {
                    if !owners.contains_key(&lin) {
                        let name = idx
                            .iter()
                            .zip(&dims)
                            .map(|(&i, &c)| {
                                let cp = &self.cps[c];
                                cp.bins[cp.normal[i]].name.clone()
                            })
                            .collect::<Vec<_>>()
                            .join(",");
                        *slot = bins.len();
                        bins.push(XBin {
                            name: format!("<{name}>"),
                            kind: Kind::Normal,
                            count: 0,
                            file: self.crosses[x].file.clone(),
                            line: self.crosses[x].line,
                            col: self.crosses[x].col,
                        });
                    }
                    for d in (0..dims.len()).rev() {
                        idx[d] += 1;
                        if idx[d] < sizes[d] {
                            break;
                        }
                        idx[d] = 0;
                    }
                }
            }
            let xr = &mut self.crosses[x];
            xr.bins = bins;
            xr.exp = exp;
            xr.auto_of = auto_of;
            xr.owners = owners;
            xr.sizes = sizes;
        }
    }

    /// Does the selection hold for the tuple `idx` (a bin index per dimension)?
    fn sel_holds(&self, sel: &Sel, dims: &[usize], idx: &[usize]) -> bool {
        match sel {
            Sel::Leaf { dim, .. } if *dim == usize::MAX - 1 => true,
            Sel::Leaf { dim, name, ranges } => {
                let Some(&c) = dims.get(*dim) else {
                    return false;
                };
                let cp = &self.cps[c];
                let b = &cp.bins[cp.normal[idx[*dim]]];
                (name.is_empty() || *name == b.name || *name == b.decl)
                    && (ranges.is_empty()
                        || b.ranges
                            .iter()
                            .any(|&(l, h)| ranges.iter().any(|&(rl, rh)| l <= rh && rl <= h))
                        || ((!b.pats.is_empty() || !b.wpats.is_empty())
                            && ranges.iter().any(|&(rl, rh)| {
                                // A wildcard bin holds the values its patterns match.
                                if rh - rl >= 1 << 16 {
                                    return true;
                                }
                                (rl..=rh).any(|kv| {
                                    let raw = (kv as u128)
                                        & if cp.width >= 128 {
                                            u128::MAX
                                        } else {
                                            (1u128 << cp.width) - 1
                                        };
                                    cp.matches(b, kv, raw)
                                })
                            })))
            }
            Sel::Not(a) => !self.sel_holds(a, dims, idx),
            Sel::And(a, b) => self.sel_holds(a, dims, idx) && self.sel_holds(b, dims, idx),
            Sel::Or(a, b) => self.sel_holds(a, dims, idx) || self.sel_holds(b, dims, idx),
            Sel::With {
                sub,
                dims: wd,
                tuples,
                matches,
            } => {
                if !self.sel_holds(sub, dims, idx) {
                    return false;
                }
                // the values of the bin of each dimension
                let sets: Vec<Option<Vec<i128>>> = (0..dims.len())
                    .map(|d| {
                        let cp = &self.cps[dims[d]];
                        cp.bin_values(&cp.bins[cp.normal[idx[d]]])
                    })
                    .collect();
                let size = |d: usize| -> u128 {
                    match &sets[d] {
                        Some(v) => v.len() as u128,
                        None => {
                            let cp = &self.cps[dims[d]];
                            let b = &cp.bins[cp.normal[idx[d]]];
                            b.ranges
                                .iter()
                                .map(|&(l, h)| (h - l + 1).max(0) as u128)
                                .sum::<u128>()
                                .max(1)
                        }
                    }
                };
                let total: u128 = (0..dims.len()).map(size).product();
                let mult: u128 = (0..dims.len())
                    .filter(|d| !wd.contains(d))
                    .map(size)
                    .product();
                let held = tuples
                    .iter()
                    .filter(|t| {
                        t.iter().zip(wd).all(|(v, &d)| match &sets[d] {
                            Some(vs) => vs.binary_search(v).is_ok(),
                            None => true,
                        })
                    })
                    .count() as u128;
                let n = held * mult;
                if *matches == u128::MAX {
                    total > 0 && n == total
                } else {
                    n >= (*matches).max(1)
                }
            }
        }
    }

    fn sample(&mut self, args: &[u128]) -> u64 {
        if !self.finished {
            self.finish();
        }
        if self.stopped {
            return 0;
        }
        let mut illegal = 0;
        let gbase = 2 * self.cps.len();
        let on =
            |g: Option<usize>| g.is_none_or(|g| args.get(gbase + g).copied().unwrap_or(1) != 0);
        for (ci, cp) in self.cps.iter_mut().enumerate() {
            cp.hits.clear();
            let v = args.get(2 * ci).copied().unwrap_or(0);
            let en = args.get(2 * ci + 1).copied().unwrap_or(1) != 0;
            if !en {
                continue;
            }
            let kv = cp.k(v);
            let prev = cp.prev;
            let mut excluded = false;
            let mut matched = false;
            let mut msgs = Vec::new();
            let cand = cp.candidates(kv);
            // Ignore and illegal bins first: their values are out of the other bins whether or
            // not their `iff` guard holds, which only decides whether they count.
            for &bi in &cand {
                let b = &cp.bins[bi];
                if b.kind != Kind::Normal && b.seqs.is_empty() && cp.matches(b, kv, v) {
                    excluded = true;
                }
            }
            let cand: Vec<usize> = cand
                .into_iter()
                .filter(|&bi| on(cp.bins[bi].guard))
                .collect();
            for &bi in &cand {
                let (kind, is_trans) = {
                    let b = &cp.bins[bi];
                    (b.kind, !b.seqs.is_empty())
                };
                let hit = if is_trans {
                    let b = &mut cp.bins[bi];
                    trans_step(b, kv, prev, cp.signed, cp.width)
                } else {
                    let b = &cp.bins[bi];
                    cp.matches(b, kv, v)
                };
                if !hit {
                    continue;
                }
                match kind {
                    Kind::Normal => {
                        if is_trans || !excluded {
                            cp.bins[bi].count += 1;
                            matched = true;
                            if cp.bins[bi].live {
                                cp.hits.push(bi);
                            }
                        }
                    }
                    Kind::Ignore => cp.bins[bi].count += 1,
                    Kind::Illegal => {
                        cp.bins[bi].count += 1;
                        msgs.push(illegal_msg(
                            &cp.bins[bi].file,
                            cp.bins[bi].line,
                            &format!(
                                "Illegal bin '{}' hit in coverpoint '{}'",
                                cp.bins[bi].decl, cp.name
                            ),
                        ));
                    }
                }
            }
            for di in 0..cp.deflts.len() {
                let bi = cp.deflts[di];
                if !on(cp.bins[bi].guard) {
                    continue;
                }
                if cp.bins[bi].kind == Kind::Normal && matched {
                    continue;
                }
                if cp.bins[bi].kind != Kind::Normal && matched {
                    continue;
                }
                if !excluded || cp.bins[bi].kind == Kind::Illegal {
                    cp.bins[bi].count += 1;
                    if cp.bins[bi].kind == Kind::Illegal {
                        msgs.push(illegal_msg(
                            &cp.bins[bi].file,
                            cp.bins[bi].line,
                            &format!(
                                "Illegal bin '{}' hit in coverpoint '{}'",
                                cp.bins[bi].decl, cp.name
                            ),
                        ));
                    }
                }
            }
            cp.prev = Some(kv);
            illegal += msgs.len() as u64;
            self.pending.extend(msgs);
        }
        // Crosses.
        for xi in 0..self.crosses.len() {
            let lists: Vec<Vec<usize>> = self.crosses[xi]
                .cps
                .iter()
                .map(|&c| {
                    self.cps[c]
                        .hits
                        .iter()
                        .filter_map(|&b| self.cps[c].normal.iter().position(|&n| n == b))
                        .collect()
                })
                .collect();
            if lists.is_empty() || lists.iter().any(Vec::is_empty) {
                continue;
            }
            let x = &mut self.crosses[xi];
            if !on(x.guard) {
                continue;
            }
            let mut hit_exp: Vec<usize> = Vec::new();
            let mut idx = vec![0usize; lists.len()];
            'outer: loop {
                let mut lin = 0usize;
                for (d, l) in lists.iter().enumerate() {
                    lin = lin * x.sizes[d] + l[idx[d]];
                }
                if let Some(&ab) = x.auto_of.get(lin)
                    && ab != usize::MAX
                {
                    x.bins[ab].count += 1;
                }
                if let Some(o) = x.owners.get(&lin) {
                    hit_exp.extend(o.iter().copied());
                }
                let mut d = lists.len();
                loop {
                    if d == 0 {
                        break 'outer;
                    }
                    d -= 1;
                    idx[d] += 1;
                    if idx[d] < lists[d].len() {
                        break;
                    }
                    idx[d] = 0;
                }
            }
            hit_exp.sort_unstable();
            hit_exp.dedup();
            for e in hit_exp {
                if !on(x.exp[e].guard) {
                    continue;
                }
                x.exp[e].count += 1;
                if x.exp[e].kind == Kind::Illegal {
                    self.pending.push(illegal_msg(
                        &x.exp[e].file,
                        x.exp[e].line,
                        &format!("Illegal bin '{}' hit in cross '{}'", x.exp[e].name, x.name),
                    ));
                    illegal += 1;
                }
            }
        }
        illegal
    }

    /// `(covered, total)` of a coverpoint.
    fn cp_parts(cp: &Cp) -> (f64, f64) {
        let at = opt(&cp.opts, OPT_AT_LEAST, 1) as u64;
        let covered = cp
            .normal
            .iter()
            .filter(|&&i| cp.bins[i].count >= at)
            .count();
        (covered as f64, cp.normal.len() as f64)
    }

    fn cross_parts(x: &Cross) -> (f64, f64) {
        let at = opt(&x.opts, OPT_AT_LEAST, 1) as u64;
        let live = |e: &&XExp| e.kind == Kind::Normal && !e.tuples.is_empty();
        let covered = x.bins.iter().filter(|b| b.count >= at).count()
            + x.exp.iter().filter(|e| live(e) && e.count >= at).count();
        let total = x.bins.len() + x.exp.iter().filter(live).count();
        (covered as f64, total as f64)
    }

    /// `(sum of weight*coverage(0..100), sum of weights)`.
    fn sums(&self) -> (f64, f64) {
        self.sums_by(OPT_WEIGHT)
    }

    /// `sums` with the items weighed by option `wkey` (`OPT_TYPE_WEIGHT` when instances merge,
    /// IEEE 1800-2023 19.11.3).
    fn sums_by(&self, wkey: u128) -> (f64, f64) {
        let mut w = 0.0;
        let mut ws = 0.0;
        for cp in &self.cps {
            let (c, t) = Self::cp_parts(cp);
            if t == 0.0 {
                continue;
            }
            let wt = opt(&cp.opts, wkey, 1) as i64 as f64;
            w += wt * (c / t);
            ws += wt;
        }
        for x in &self.crosses {
            let (c, t) = Self::cross_parts(x);
            if t == 0.0 {
                continue;
            }
            let wt = opt(&x.opts, wkey, 1) as i64 as f64;
            w += wt * (c / t);
            ws += wt;
        }
        (100.0 * w, ws)
    }

    fn weight(&self) -> i64 {
        opt(&self.opts, OPT_WEIGHT, 1) as i64
    }

    /// Covered and total bins of one item (`SCOPE_GROUP`: all items of the instance).
    fn item_parts(&self, scope: u128) -> (u64, u64) {
        let one = |(c, t): (f64, f64)| (c as u64, t as u64);
        if scope == SCOPE_GROUP {
            let mut r = (0, 0);
            for p in self
                .cps
                .iter()
                .map(Self::cp_parts)
                .chain(self.crosses.iter().map(Self::cross_parts))
            {
                let (c, t) = one(p);
                r = (r.0 + c, r.1 + t);
            }
            r
        } else if scope >= SCOPE_CROSS {
            self.crosses
                .get((scope - SCOPE_CROSS) as usize)
                .map_or((0, 0), |x| one(Self::cross_parts(x)))
        } else {
            self.cps
                .get(scope as usize)
                .map_or((0, 0), |c| one(Self::cp_parts(c)))
        }
    }

    /// Weight of one item (the instance's own for `SCOPE_GROUP`).
    fn item_weight(&self, scope: u128) -> i64 {
        if scope == SCOPE_GROUP {
            self.weight()
        } else if scope >= SCOPE_CROSS {
            self.crosses
                .get((scope - SCOPE_CROSS) as usize)
                .map_or(1, |x| opt(&x.opts, OPT_WEIGHT, 1) as i64)
        } else {
            self.cps
                .get(scope as usize)
                .map_or(1, |c| opt(&c.opts, OPT_WEIGHT, 1) as i64)
        }
    }

    fn coverage(&mut self) -> f64 {
        if !self.finished {
            self.finish();
        }
        let (w, ws) = self.sums();
        calculate(w, ws, self.weight())
    }
}

/// IEEE 1800-2023 19.11: zero denominator gives 0, or 100 when the weight is zero.
fn calculate(weighted: f64, weights: f64, weight: i64) -> f64 {
    if weights == 0.0 {
        return if weight != 0 { 0.0 } else { 100.0 };
    }
    weighted / weights
}

/// One step of a flattened transition sequence: the values that advance it, and the value sets
/// a pending match may wait through: it stays at the step while the value is outside any of them
/// (before each occurrence of a `[->]`/`[=]` item, and after a `[=]` item before the next one).
#[derive(Clone, Debug)]
struct TStep {
    ranges: Vec<(i128, i128)>,
    waits: Vec<Vec<(i128, i128)>>,
}

fn in_ranges(r: &[(i128, i128)], v: i128) -> bool {
    r.iter().any(|&(l, h)| l <= v && v <= h)
}

/// Most alternative step lists one transition set expands to (repeat ranges multiply).
const MAX_ALTS: usize = 4096;

/// Flatten a transition set into the plain step lists it stands for (IEEE 1800-2023 19.5.2):
/// `x [*n:m]` is `n..m` consecutive copies of `x`; `x [->n:m]` is `n..m` occurrences of `x`, each
/// preceded by any number of values other than `x`; `x [=n:m]` is the same followed, before the
/// next item, by any number of values other than `x`.
fn flatten_seq(seq: &[TItem]) -> Vec<Vec<TStep>> {
    let mut alts: Vec<Vec<TStep>> = vec![Vec::new()];
    let mut trail: Option<Vec<(i128, i128)>> = None;
    for it in seq {
        let (kind, from, to) = it.rep;
        let (from, to) = if kind == 0 {
            (1usize, 1usize)
        } else {
            let f = usize::try_from(from).unwrap_or(usize::MAX).clamp(1, 4096);
            (f, usize::try_from(to).unwrap_or(f).clamp(f, 4096))
        };
        let mut next: Vec<Vec<TStep>> = Vec::new();
        for a in &alts {
            for c in from..=to {
                let mut v = a.clone();
                for j in 0..c {
                    let mut waits = Vec::new();
                    if kind >= 2 {
                        waits.push(it.ranges.clone());
                    }
                    if j == 0
                        && let Some(t) = &trail
                    {
                        waits.push(t.clone());
                    }
                    v.push(TStep {
                        ranges: it.ranges.clone(),
                        waits,
                    });
                }
                next.push(v);
                if next.len() >= MAX_ALTS {
                    break;
                }
            }
        }
        alts = next;
        trail = (kind == 2).then(|| it.ranges.clone());
    }
    alts
}

/// The single-value sequences of one transition set for an array bin (`b[]`): the cross product
/// of its items' values and consecutive repeat counts, with their `v1=>v2` names. An item with an
/// unbounded repeat (`[->]`, `[=]`) stays one item (IEEE 1800-2023 19.5.2 makes that an error).
fn array_seqs(seq: &[TItem], dlo: i128, dhi: i128, cap: usize) -> Vec<(String, Vec<TItem>)> {
    let mut out: Vec<(Vec<String>, Vec<TItem>)> = vec![(Vec::new(), Vec::new())];
    for it in seq {
        let mut vals: Vec<i128> = Vec::new();
        for &(l, h) in &it.ranges {
            let (l, h) = (l.max(dlo), h.min(dhi));
            if l <= h {
                vals.extend(l..=h.min(l + cap as i128));
            }
        }
        vals.sort_unstable();
        vals.dedup();
        let (kind, from, to) = it.rep;
        let (from, to) = if kind == 1 {
            let f = usize::try_from(from).unwrap_or(1).clamp(1, 4096);
            (f, usize::try_from(to).unwrap_or(f).clamp(f, 4096))
        } else {
            (1, 1)
        };
        let mut next = Vec::new();
        for (names, items) in &out {
            for &v in &vals {
                for c in from..=to {
                    let mut n = names.clone();
                    let mut i = items.clone();
                    for _ in 0..c {
                        n.push(v.to_string());
                        i.push(TItem {
                            ranges: vec![(v, v)],
                            rep: if kind >= 2 { it.rep } else { (0, 1, 1) },
                        });
                    }
                    next.push((n, i));
                    if next.len() >= cap {
                        break;
                    }
                }
            }
        }
        out = next;
    }
    out.into_iter().map(|(n, i)| (n.join("=>"), i)).collect()
}

/// Does every match of `seq` contain a match of `x` (some window of `seq` whose steps' values all
/// lie inside the steps of `x`)? Waiting steps match unbounded gaps, so they never qualify.
fn seq_contains(seq: &[TStep], x: &[TStep]) -> bool {
    if x.is_empty() || x.len() > seq.len() || x.iter().chain(seq).any(|t| !t.waits.is_empty()) {
        return false;
    }
    let inside = |a: &[(i128, i128)], b: &[(i128, i128)]| {
        a.iter().all(|&(l, h)| {
            // [l, h] must be covered by the union of the ranges of b.
            let mut at = l;
            loop {
                match b
                    .iter()
                    .filter(|&&(bl, bh)| bl <= at && at <= bh)
                    .map(|&(_, bh)| bh)
                    .max()
                {
                    Some(e) if e >= h => return true,
                    Some(e) => at = e + 1,
                    None => return false,
                }
            }
        })
    };
    (0..=seq.len() - x.len())
        .any(|k| (0..x.len()).all(|j| inside(&seq[k + j].ranges, &x[j].ranges)))
}

/// Advance the partial matches of a transition bin on a new value; true when it completed.
fn trans_step(b: &mut Bin, kv: i128, _prev: Option<i128>, _signed: bool, _width: u32) -> bool {
    if !b.flat_ready {
        for seq in &b.seqs {
            for flat in flatten_seq(seq) {
                if !flat.is_empty() {
                    b.flat.push(flat);
                }
            }
        }
        b.state = b.flat.iter().map(|_| Vec::new()).collect();
        b.flat_ready = true;
    }
    let mut done = false;
    for (si, flat) in b.flat.iter().enumerate() {
        let mut next: Vec<usize> = Vec::new();
        let starts = std::iter::once(0usize).chain(b.state[si].iter().copied());
        for pos in starts {
            let step = &flat[pos];
            if in_ranges(&step.ranges, kv) {
                if pos + 1 == flat.len() {
                    done = true;
                } else {
                    next.push(pos + 1);
                }
            }
            if pos > 0 && step.waits.iter().any(|w| !in_ranges(w, kv)) {
                next.push(pos);
            }
        }
        next.sort_unstable();
        next.dedup();
        b.state[si] = next;
    }
    done
}

impl CovDb {
    pub fn new() -> Self {
        Self::default()
    }

    /// Any covergroup instance was created.
    pub fn is_empty(&self) -> bool {
        self.insts.is_empty() && self.pts.is_empty()
    }

    fn inst(&mut self, h: u128) -> Option<&mut Inst> {
        let i = usize::try_from(h).ok()?.checked_sub(1)?;
        self.insts.get_mut(i)
    }

    /// Pending `$error` texts of illegal bin hits (drained).
    pub fn take_pending(&mut self, h: u128) -> Vec<String> {
        self.inst(h)
            .map(|i| std::mem::take(&mut i.pending))
            .unwrap_or_default()
    }

    /// [`Self::exec`] for a call made in instance `scope` (the `%m` path), which the per-instance
    /// FSM points need.
    pub fn exec_at(&mut self, opc: u16, text: &str, a: &[u128], scope: &str) -> Ret {
        if opc == crate::covpts::op::PT_FSM {
            let arg = |i: usize| a.get(i).copied().unwrap_or(0);
            // A flattened design names the instance below the top in `text`.
            if text.is_empty() {
                self.pts
                    .fsm_hit(arg(0) as u64, scope, arg(1), arg(2), arg(3) != 0);
            } else {
                let full = format!("{scope}.{text}");
                self.pts
                    .fsm_hit(arg(0) as u64, &full, arg(1), arg(2), arg(3) != 0);
            }
            return Ret::Void;
        }
        self.exec(opc, text, a)
    }

    /// Execute one covergroup operation.
    pub fn exec(&mut self, opc: u16, text: &str, a: &[u128]) -> Ret {
        let arg = |i: usize| a.get(i).copied().unwrap_or(0);
        match opc {
            crate::covpts::op::PT_REG => {
                self.write_file = true;
                self.pts.register(text);
                Ret::Void
            }
            crate::covpts::op::PT_HIT => {
                self.pts.hit(arg(0) as u64);
                Ret::Void
            }
            crate::covpts::op::PT_FSMTAB => {
                self.pts.fsm_register(text);
                Ret::Void
            }
            crate::covpts::op::PT_TOG => {
                self.pts
                    .toggle(arg(0) as u64, arg(1), arg(2), arg(3) as u32);
                Ret::Void
            }
            op::NEW => {
                self.write_file |= arg(2) != 0;
                self.insts.push(Inst {
                    tyname: field(text, 0).to_string(),
                    type_weight: arg(1) as i64,
                    owner: arg(3),
                    merge: arg(0) != 0,
                    max_bins: if arg(4) == 0 { 1024 } else { arg(4) as u64 },
                    ..Inst::default()
                });
                Ret::Int(self.insts.len() as u64)
            }
            op::OWNER => {
                if arg(0) == 0 {
                    self.owners += 1;
                    Ret::Int(self.owners as u64)
                } else {
                    Ret::Int(arg(0) as u64)
                }
            }
            op::NEXT => {
                let (owner, prev) = (arg(0), arg(1) as usize);
                let ty = field(text, 0);
                let next = self
                    .insts
                    .iter()
                    .enumerate()
                    .skip(prev)
                    .find(|(_, i)| i.owner == owner && i.tyname == ty)
                    .map_or(0, |(k, _)| k + 1);
                Ret::Int(next as u64)
            }
            op::OPT => {
                if let Some(inst) = self.inst(arg(0)) {
                    let (scope, k, v) = (arg(1), arg(2), arg(3));
                    if scope == SCOPE_GROUP {
                        // A group `at_least` assigned after construction reaches the items that
                        // took the group's value (`finish` copied it into them).
                        if k == OPT_AT_LEAST && inst.finished {
                            let old = opt(&inst.opts, OPT_AT_LEAST, 1);
                            for cp in &mut inst.cps {
                                if opt(&cp.opts, OPT_AT_LEAST, old) == old {
                                    cp.opts.insert(k, v);
                                }
                            }
                            for x in &mut inst.crosses {
                                if opt(&x.opts, OPT_AT_LEAST, old) == old {
                                    x.opts.insert(k, v);
                                }
                            }
                        }
                        inst.opts.insert(k, v);
                    } else if scope >= SCOPE_CROSS {
                        if let Some(x) = inst.crosses.get_mut((scope - SCOPE_CROSS) as usize) {
                            x.opts.insert(k, v);
                        }
                    } else if let Some(cp) = inst.cps.get_mut(scope as usize) {
                        cp.opts.insert(k, v);
                    }
                }
                Ret::Void
            }
            op::CP => {
                let Some(inst) = self.inst(arg(0)) else {
                    return Ret::Int(0);
                };
                inst.cps.push(Cp {
                    name: field(text, 0).to_string(),
                    file: field(text, 1).to_string(),
                    line: num(text, 2),
                    col: num(text, 3),
                    width: arg(1) as u32,
                    signed: arg(2) == 1,
                    real: arg(2) == 2,
                    ..Cp::default()
                });
                Ret::Int(inst.cps.len() as u64 - 1)
            }
            op::BIN | op::ENUMBIN => {
                let guard = (opc == op::BIN && arg(3) & BIN_IFF != 0)
                    .then(|| self.inst(arg(0)).map(Inst::next_guard))
                    .flatten();
                if let Some(cp) = self
                    .inst(arg(0))
                    .and_then(|i| i.cps.get_mut(arg(1) as usize))
                {
                    if opc == op::ENUMBIN {
                        let v = cp.k(arg(2));
                        cp.decls.push(Decl {
                            name: format!("auto[{}]", field(text, 0)),
                            kind: Kind::Normal,
                            shape: 's',
                            count: 0,
                            flags: 0,
                            ranges: vec![(v, v)],
                            pats: Vec::new(),
                            seqs: Vec::new(),
                            file: cp.file.clone(),
                            line: cp.line,
                            col: cp.col,
                            auto: Some(AutoKind::Enum),
                            guard: None,
                            wpats: Vec::new(),
                        });
                        return Ret::Void;
                    }
                    let kind = match field(text, 1) {
                        "i" => Kind::Ignore,
                        "x" => Kind::Illegal,
                        _ => Kind::Normal,
                    };
                    let shape = field(text, 2).chars().next().unwrap_or('s');
                    let auto = (shape == 'n' || shape == 'g').then_some(AutoKind::Numbered);
                    cp.decls.push(Decl {
                        name: field(text, 0).to_string(),
                        kind,
                        shape,
                        count: arg(2) as u64,
                        flags: arg(3),
                        ranges: Vec::new(),
                        pats: Vec::new(),
                        seqs: Vec::new(),
                        file: field(text, 3).to_string(),
                        line: num(text, 4),
                        col: num(text, 5),
                        auto,
                        guard,
                        wpats: Vec::new(),
                    });
                }
                Ret::Void
            }
            op::RANGE | op::WRANGE | op::WILD | op::WILDX | op::TSEQ | op::TITEM => {
                if opc == op::WRANGE && arg(4) == 0 {
                    return Ret::Void;
                }
                if let Some(cp) = self
                    .inst(arg(0))
                    .and_then(|i| i.cps.get_mut(arg(1) as usize))
                {
                    let signed = cp.signed;
                    let (lo, hi) = (arg(2), arg(3));
                    // Bounds are mathematical integers (two's complement in 128 bits).
                    let (klo, khi) = if cp.real {
                        (realkey(lo as u64), realkey(hi as u64))
                    } else {
                        (lo as i128, hi as i128)
                    };
                    let _ = signed;
                    if let Some(d) = cp.decls.last_mut() {
                        match opc {
                            op::RANGE | op::WRANGE => {
                                if let Some(it) = d.seqs.last_mut().and_then(|s| s.last_mut()) {
                                    it.ranges.push((klo, khi));
                                } else {
                                    d.ranges.push((klo, khi));
                                }
                            }
                            op::WILD => d.pats.push((lo, hi)),
                            op::WILDX => d.wpats.push((lo, hi, arg(4) as u32, arg(5) != 0)),
                            op::TSEQ => d.seqs.push(Vec::new()),
                            _ => {
                                if let Some(s) = d.seqs.last_mut() {
                                    s.push(TItem {
                                        ranges: Vec::new(),
                                        rep: (lo as u8, hi, arg(4)),
                                    });
                                }
                            }
                        }
                    }
                }
                Ret::Void
            }
            op::CROSS => {
                let Some(inst) = self.inst(arg(0)) else {
                    return Ret::Int(0);
                };
                let n = arg(1) as usize;
                inst.crosses.push(Cross {
                    name: field(text, 0).to_string(),
                    file: field(text, 1).to_string(),
                    line: num(text, 2),
                    col: num(text, 3),
                    cps: (0..n).map(|i| arg(2 + i) as usize).collect(),
                    ..Cross::default()
                });
                Ret::Int(inst.crosses.len() as u64 - 1)
            }
            op::XIFF => {
                let g = self.inst(arg(0)).map(Inst::next_guard);
                if let Some(x) = self
                    .inst(arg(0))
                    .and_then(|i| i.crosses.get_mut(arg(1) as usize))
                {
                    x.guard = g;
                }
                Ret::Void
            }
            op::XBIN => {
                let guard = (arg(2) != 0)
                    .then(|| self.inst(arg(0)).map(Inst::next_guard))
                    .flatten();
                if let Some(x) = self
                    .inst(arg(0))
                    .and_then(|i| i.crosses.get_mut(arg(1) as usize))
                {
                    x.exp.push(XExp {
                        name: field(text, 0).to_string(),
                        kind: match field(text, 1) {
                            "i" => Kind::Ignore,
                            "x" => Kind::Illegal,
                            _ => Kind::Normal,
                        },
                        count: 0,
                        file: field(text, 2).to_string(),
                        line: num(text, 3),
                        col: num(text, 4),
                        stack: Vec::new(),
                        tuples: Vec::new(),
                        guard,
                    });
                }
                Ret::Void
            }
            op::XLEAF | op::XRANGE | op::XNOT | op::XAND | op::XOR => {
                if let Some(e) = self
                    .inst(arg(0))
                    .and_then(|i| i.crosses.get_mut(arg(1) as usize))
                    .and_then(|x| x.exp.last_mut())
                {
                    match opc {
                        op::XLEAF => e.stack.push(Sel::Leaf {
                            dim: arg(2) as usize,
                            name: field(text, 0).to_string(),
                            ranges: Vec::new(),
                        }),
                        op::XRANGE => {
                            if let Some(Sel::Leaf { ranges, .. }) = e.stack.last_mut() {
                                ranges.push((arg(2) as i128, arg(3) as i128));
                            }
                        }
                        op::XNOT => {
                            if let Some(a) = e.stack.pop() {
                                e.stack.push(Sel::Not(Box::new(a)));
                            }
                        }
                        _ => {
                            if let (Some(b), Some(a)) = (e.stack.pop(), e.stack.pop()) {
                                e.stack.push(if opc == op::XAND {
                                    Sel::And(Box::new(a), Box::new(b))
                                } else {
                                    Sel::Or(Box::new(a), Box::new(b))
                                });
                            }
                        }
                    }
                }
                Ret::Void
            }
            op::XWBEGIN | op::XWTUP => {
                if let Some(e) = self
                    .inst(arg(0))
                    .and_then(|i| i.crosses.get_mut(arg(1) as usize))
                    .and_then(|x| x.exp.last_mut())
                {
                    if opc == op::XWBEGIN {
                        if let Some(sub) = e.stack.pop() {
                            let n = arg(3) as usize;
                            e.stack.push(Sel::With {
                                sub: Box::new(sub),
                                dims: (0..n).map(|k| arg(4 + k) as usize).collect(),
                                tuples: Vec::new(),
                                matches: arg(2),
                            });
                        }
                    } else if arg(2) != 0
                        && let Some(Sel::With { dims, tuples, .. }) = e.stack.last_mut()
                    {
                        let n = dims.len();
                        tuples.push((0..n).map(|k| arg(3 + k) as i128).collect());
                    }
                }
                Ret::Void
            }
            op::OVERALL => Ret::Real(self.overall_coverage()),
            op::ARGSET => {
                if let Some(i) = self.inst(arg(0)) {
                    i.cargs.insert(field(text, 0).to_string(), arg(1));
                }
                Ret::Void
            }
            op::ARGGET => Ret::Int(
                self.inst(arg(0))
                    .and_then(|i| i.cargs.get(field(text, 0)).copied())
                    .unwrap_or(0) as u64,
            ),
            op::OPT_STR => {
                if let Some(i) = self.inst(arg(0)) {
                    i.strs.insert(arg(2), field(text, 0).to_string());
                }
                Ret::Void
            }
            op::OPT_GETS => Ret::Str(
                self.inst(arg(0))
                    .and_then(|i| i.strs.get(&arg(2)).cloned())
                    .unwrap_or_default(),
            ),
            op::OPT_GET => Ret::Int(self.inst(arg(0)).map_or(0, |i| {
                let (scope, k) = (arg(1), arg(2));
                let m = if scope == SCOPE_GROUP {
                    Some(&i.opts)
                } else if scope >= SCOPE_CROSS {
                    i.crosses
                        .get((scope - SCOPE_CROSS) as usize)
                        .map(|x| &x.opts)
                } else {
                    i.cps.get(scope as usize).map(|c| &c.opts)
                };
                let def = match k {
                    OPT_WEIGHT | OPT_AT_LEAST | OPT_CROSS_RETAIN => 1,
                    OPT_AUTO_BIN_MAX => 64,
                    OPT_GOAL => 100,
                    _ => 0,
                };
                m.map_or(def, |m| opt(m, k, def)) as u64
            })),
            op::TOPT_SET => {
                self.type_opts
                    .insert((field(text, 0).to_string(), arg(0)), arg(1));
                Ret::Void
            }
            op::TOPT_GET => Ret::Int(
                self.type_opts
                    .get(&(field(text, 0).to_string(), arg(0)))
                    .copied()
                    .unwrap_or(arg(1)) as u64,
            ),
            op::FINISH => {
                if let Some(inst) = self.inst(arg(0)) {
                    inst.finish();
                }
                Ret::Void
            }
            op::SAMPLE => {
                let h = arg(0);
                match self.inst(h) {
                    Some(inst) => Ret::Int(inst.sample(&a[1..])),
                    None => Ret::Int(0),
                }
            }
            op::ILLLINE => {
                let line = self
                    .inst(arg(0))
                    .and_then(|i| i.pending.first())
                    .and_then(|m| m.split_once('\u{1f}'))
                    .and_then(|(loc, _)| loc.rsplit(':').next())
                    .and_then(|l| l.parse::<u64>().ok())
                    .unwrap_or(0);
                Ret::Int(line)
            }
            op::ILLMSG => {
                let msg = self
                    .inst(arg(0))
                    .and_then(|i| (!i.pending.is_empty()).then(|| i.pending.remove(0)))
                    .unwrap_or_default();
                // `file:line: Assertion failed in <text>.sample: message`, as Verilator's
                // generated assertion prints it.
                Ret::Str(match msg.split_once('\u{1f}') {
                    Some((loc, m)) => format!("{loc}: Assertion failed in {text}.sample: {m}"),
                    None => msg,
                })
            }
            op::INST_COV => {
                // A merged group's own coverage is that of its type, unless it asks for its own.
                let merged = self.inst(arg(0)).and_then(|i| {
                    (i.merge && opt(&i.opts, OPT_GET_INST, 0) == 0)
                        .then(|| (i.tyname.clone(), i.type_weight))
                });
                match merged {
                    Some((ty, tw)) => Ret::Real(self.type_coverage(&ty, true, tw)),
                    None => Ret::Real(self.inst(arg(0)).map_or(0.0, Inst::coverage)),
                }
            }
            op::TYPE_COV => {
                Ret::Real(self.type_coverage(field(text, 0), arg(0) != 0, arg(1) as i64))
            }
            op::START | op::STOP => {
                if let Some(i) = self.inst(arg(0)) {
                    i.stopped = opc == op::STOP;
                }
                Ret::Void
            }
            op::SETNAME => {
                if let Some(i) = self.inst(arg(0)) {
                    i.inst_name = field(text, 0).to_string();
                    i.strs.insert(OPT_NAME, i.inst_name.clone());
                }
                Ret::Void
            }
            op::ITEM_COV => {
                let scope = arg(1);
                let Some(inst) = self.inst(arg(0)) else {
                    return Ret::Real(0.0);
                };
                inst.finish();
                let (c, t) = if scope >= SCOPE_CROSS {
                    inst.crosses
                        .get((scope - SCOPE_CROSS) as usize)
                        .map_or((0.0, 0.0), Inst::cross_parts)
                } else {
                    inst.cps
                        .get(scope as usize)
                        .map_or((0.0, 0.0), Inst::cp_parts)
                };
                let wt = if scope >= SCOPE_CROSS {
                    inst.crosses
                        .get((scope - SCOPE_CROSS) as usize)
                        .map_or(1, |x| opt(&x.opts, OPT_WEIGHT, 1) as i64)
                } else {
                    inst.cps
                        .get(scope as usize)
                        .map_or(1, |c| opt(&c.opts, OPT_WEIGHT, 1) as i64)
                };
                Ret::Real(calculate(100.0 * c, t, wt))
            }
            op::COUNTS => {
                let Some(inst) = self.inst(arg(0)) else {
                    return Ret::Int(0);
                };
                inst.finish();
                let (c, t) = inst.item_parts(arg(1));
                Ret::Int(if arg(2) == 0 { c } else { t })
            }
            op::TCOUNTS => {
                let (c, t) = self.type_parts(field(text, 0), arg(0) != 0, arg(1));
                Ret::Int(if arg(2) == 0 { c } else { t })
            }
            op::TITEM_COV => {
                Ret::Real(self.type_item_coverage(field(text, 0), arg(0) != 0, arg(1)))
            }
            _ => Ret::Void,
        }
    }

    /// `$get_coverage()`: the type coverages of all covergroup types weighted by their type
    /// weights; a type with no live item does not contribute, and none left gives 100.0
    /// (IEEE 1800-2023 19.11). With no covergroup instance at all the result is 100.0: "$get_coverage
    /// shall return a value of 100.0 if called on a design that has no covergroup instances" (19.11).
    fn overall_coverage(&mut self) -> f64 {
        if self.insts.is_empty() {
            return 100.0;
        }
        let mut types: Vec<(String, bool, i64)> = Vec::new();
        for i in &self.insts {
            if !types.iter().any(|t| t.0 == i.tyname) {
                types.push((i.tyname.clone(), i.merge, i.type_weight));
            }
        }
        let (mut sum, mut ws) = (0.0, 0.0);
        for (tn, merge, tw) in types {
            let mut live = false;
            for i in self.insts.iter_mut().filter(|i| i.tyname == tn) {
                i.finish();
                live |= i.sums().1 != 0.0;
            }
            if !live {
                continue;
            }
            let c = self.type_coverage(&tn, merge, tw);
            sum += tw as f64 * c;
            ws += tw as f64;
        }
        if ws == 0.0 { 100.0 } else { sum / ws }
    }

    /// Covered and total bins of an item over the instances of a type (merged: of the union).
    fn type_parts(&mut self, tyname: &str, merge: bool, scope: u128) -> (u64, u64) {
        let mut it = self.insts.iter_mut().filter(|i| i.tyname == tyname);
        let Some(first) = it.next() else {
            return (0, 0);
        };
        first.finish();
        if merge {
            let mut m = first.clone();
            for o in it {
                o.finish();
                m.add_hits(o);
            }
            return m.item_parts(scope);
        }
        let mut r = first.item_parts(scope);
        for o in it {
            o.finish();
            let (c, t) = o.item_parts(scope);
            r = (r.0 + c, r.1 + t);
        }
        r
    }

    /// `get_coverage()` of one coverpoint or cross over the instances of a type: the average of
    /// the instances' item coverage weighted by the item's weight there, or the coverage of the
    /// merged item (IEEE 1800-2023 19.11.3).
    fn type_item_coverage(&mut self, tyname: &str, merge: bool, scope: u128) -> f64 {
        let mut it = self.insts.iter_mut().filter(|i| i.tyname == tyname);
        let Some(first) = it.next() else {
            return 0.0;
        };
        first.finish();
        let wt = first.item_weight(scope);
        if merge {
            let mut m = first.clone();
            for o in it {
                o.finish();
                m.add_hits(o);
            }
            let (c, t) = m.item_parts(scope);
            return calculate(100.0 * c as f64, t as f64, wt);
        }
        let (mut sum, mut ws) = (0.0, 0.0);
        let mut acc = |i: &Inst| {
            let (c, t) = i.item_parts(scope);
            if t != 0 {
                let w = i.item_weight(scope) as f64;
                sum += w * (c as f64 / t as f64);
                ws += w;
            }
        };
        acc(first);
        for o in it {
            o.finish();
            acc(o);
        }
        calculate(100.0 * sum, ws, wt)
    }

    fn type_coverage(&mut self, tyname: &str, merge: bool, tweight: i64) -> f64 {
        let tweight = self
            .type_opts
            .get(&(tyname.to_string(), OPT_WEIGHT))
            .map_or(tweight, |&w| w as i64);
        if merge {
            // One covergroup whose hits are those of all the instances.
            let mut it = self.insts.iter_mut().filter(|i| i.tyname == tyname);
            let Some(first) = it.next() else {
                return calculate(0.0, 0.0, tweight);
            };
            first.finish();
            let mut m = first.clone();
            for o in it {
                o.finish();
                m.add_hits(o);
            }
            let (w, s) = m.sums_by(OPT_TYPE_WEIGHT);
            return calculate(w, s, tweight);
        }
        let mut sum = 0.0;
        let mut ws = 0.0;
        for inst in self.insts.iter_mut().filter(|i| i.tyname == tyname) {
            inst.finish();
            let (w, s) = inst.sums();
            if s == 0.0 {
                continue;
            }
            let wt = inst.weight() as f64;
            sum += wt * (w / s);
            ws += wt;
        }
        calculate(sum, ws, tweight)
    }

    /// The `coverage.dat` text (`VerilatedCovImp::write`).
    pub fn write_text(&mut self) -> String {
        let mut events: BTreeMap<String, (String, u64)> = BTreeMap::new();
        for inst in &mut self.insts {
            inst.finish();
        }
        for inst in &self.insts {
            let page = format!("v_covergroup/{}", inst.tyname);
            let group_w = inst.type_weight;
            let mut add = |hier: String, keys: Vec<(&str, String)>, count: u64| {
                let mut name = String::new();
                for (k, v) in keys {
                    if k == "page" {
                        let ty = v[2..v.find('/').unwrap_or(v.len())].to_string();
                        name.push_str(&kv("t", &ty));
                    }
                    name.push_str(&kv(k, &v));
                }
                match events.get_mut(&name) {
                    Some(e) => {
                        e.1 += count;
                        e.0 = combine_hier(&e.0, &hier);
                    }
                    None => {
                        events.insert(name, (hier, count));
                    }
                }
            };
            let score = |k: &'static str, v: u128, def: u128| -> Vec<(&'static str, String)> {
                if v == def {
                    Vec::new()
                } else {
                    vec![(k, v.to_string())]
                }
            };
            for cp in &inst.cps {
                let at = opt(&cp.opts, OPT_AT_LEAST, 1);
                let wt = opt(
                    &cp.opts,
                    if inst.merge {
                        OPT_TYPE_WEIGHT
                    } else {
                        OPT_WEIGHT
                    },
                    1,
                );
                for b in cp.bins.iter().filter(|b| b.live) {
                    let hier = format!("{}.{}.{}", inst.tyname, cp.name, b.name);
                    let mut keys: Vec<(&str, String)> = vec![
                        ("page", page.clone()),
                        ("filename", b.file.clone()),
                        ("lineno", b.line.to_string()),
                        ("column", b.col.to_string()),
                        ("bin", b.name.clone()),
                    ];
                    let bt = if b.deflt && b.kind == Kind::Normal {
                        "default"
                    } else {
                        match b.kind {
                            Kind::Normal => "",
                            Kind::Ignore => "ignore",
                            Kind::Illegal => "illegal",
                        }
                    };
                    if !bt.is_empty() {
                        keys.push(("bin_type", bt.to_string()));
                    }
                    keys.extend(score("thresh", at, 1));
                    keys.extend(score("weight", wt, 1));
                    keys.extend(score("group_weight", group_w as u128, 1));
                    add(hier, keys, b.count);
                }
            }
            for x in &inst.crosses {
                let at = opt(&x.opts, OPT_AT_LEAST, 1);
                let wt = opt(
                    &x.opts,
                    if inst.merge {
                        OPT_TYPE_WEIGHT
                    } else {
                        OPT_WEIGHT
                    },
                    1,
                );
                for e in x.exp.iter().filter(|e| !e.tuples.is_empty()) {
                    let hier = format!("{}.{}.{}", inst.tyname, x.name, e.name);
                    let mut keys: Vec<(&str, String)> = vec![
                        ("page", page.clone()),
                        ("filename", e.file.clone()),
                        ("lineno", e.line.to_string()),
                        ("column", e.col.to_string()),
                        ("bin", e.name.clone()),
                        ("cross", "1".to_string()),
                    ];
                    match e.kind {
                        Kind::Normal => {}
                        Kind::Ignore => keys.push(("bin_type", "ignore".to_string())),
                        Kind::Illegal => keys.push(("bin_type", "illegal".to_string())),
                    }
                    keys.extend(score("thresh", at, 1));
                    keys.extend(score("weight", wt, 1));
                    keys.extend(score("group_weight", group_w as u128, 1));
                    add(hier, keys, e.count);
                }
                for b in &x.bins {
                    let hier = format!("{}.{}.{}", inst.tyname, x.name, b.name);
                    let mut keys: Vec<(&str, String)> = vec![
                        ("page", page.clone()),
                        ("filename", b.file.clone()),
                        ("lineno", b.line.to_string()),
                        ("column", b.col.to_string()),
                        ("bin", b.name.clone()),
                        ("cross", "1".to_string()),
                    ];
                    let bt = match b.kind {
                        Kind::Normal => "",
                        Kind::Ignore => "ignore",
                        Kind::Illegal => "illegal",
                    };
                    if !bt.is_empty() {
                        keys.push(("bin_type", bt.to_string()));
                    }
                    keys.extend(score("thresh", at, 1));
                    keys.extend(score("weight", wt, 1));
                    keys.extend(score("group_weight", group_w as u128, 1));
                    add(hier, keys, b.count);
                }
            }
        }
        self.pts.collect(&mut events);
        let mut s = String::from("# SystemC::Coverage-3\n");
        for (name, (hier, count)) in events {
            let _ = write!(s, "C '{name}");
            if !hier.is_empty() {
                s.push_str(&kv("h", &hier));
            }
            let _ = writeln!(s, "' {count}");
        }
        s
    }
}

fn escape(text: &str) -> String {
    let mut r = String::new();
    for c in text.bytes() {
        if (0x20..0x7f).contains(&c) && c != b'%' && c != b'"' {
            r.push(c as char);
        } else {
            let _ = write!(r, "%{c:02X}");
        }
    }
    r
}

pub(crate) fn kv(key: &str, value: &str) -> String {
    let k = if key.len() == 1 && key.as_bytes()[0].is_ascii_alphabetic() {
        key.to_string()
    } else {
        escape(key)
    };
    let short = match key {
        "bin" => "B",
        "bin_type" => "Bt",
        "column" => "n",
        "cross" => "C",
        "filename" => "f",
        "group_weight" => "Gw",
        "hier" => "h",
        "lineno" => "l",
        "thresh" => "s",
        "weight" => "w",
        "type" => "t",
        "page" => "page",
        "comment" => "o",
        "linescov" => "S",
        "per_instance" => "P",
        "fsm_var" => "Fv",
        "fsm_from" => "Ff",
        "fsm_to" => "Ft",
        "fsm_tag" => "Fg",
        _ => &k,
    };
    format!("\u{1}{short}\u{2}{}", escape(value))
}

/// `VerilatedCovImp::combineHier` (`verilated_cov.cpp`): the common prefix, a `*`, and the common
/// suffix of the last differing word. It does not back up to a `.`: `q.za` and `q.zb` give `q.z*`.
pub(crate) fn combine_hier(old: &str, add: &str) -> String {
    if old == add || add.is_empty() {
        return old.to_string();
    }
    if old.is_empty() {
        return add.to_string();
    }
    let (a, b) = (old.as_bytes(), add.as_bytes());
    let mut pre = 0;
    while pre < a.len() && pre < b.len() && a[pre] == b[pre] {
        pre += 1;
    }
    let (mut ap, mut bp) = (a.len() - 1, b.len() - 1);
    while a[ap] == b[bp] && ap > pre && bp > pre {
        ap -= 1;
        bp -= 1;
    }
    format!(
        "{}*{}",
        String::from_utf8_lossy(&a[..pre]),
        String::from_utf8_lossy(&b[bp + 1..])
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk() -> (CovDb, u128) {
        let mut db = CovDb::new();
        let h = match db.exec(op::NEW, "t.cg\u{1f}f.v", &[0, 1]) {
            Ret::Int(h) => u128::from(h),
            _ => unreachable!(),
        };
        (db, h)
    }

    #[test]
    fn value_bins_and_coverage() {
        let (mut db, h) = mk();
        db.exec(op::CP, "data\u{1f}f.v\u{1f}1\u{1f}1", &[h, 4, 0]);
        db.exec(
            op::BIN,
            "zero\u{1f}n\u{1f}s\u{1f}f.v\u{1f}2\u{1f}3",
            &[h, 0, 0, 0],
        );
        db.exec(op::RANGE, "", &[h, 0, 0, 0]);
        db.exec(
            op::BIN,
            "low\u{1f}n\u{1f}s\u{1f}f.v\u{1f}3\u{1f}3",
            &[h, 0, 0, 0],
        );
        db.exec(op::RANGE, "", &[h, 0, 1, 3]);
        db.exec(op::FINISH, "", &[h]);
        db.exec(op::SAMPLE, "", &[h, 0, 1]);
        assert_eq!(db.exec(op::INST_COV, "", &[h]), Ret::Real(50.0));
        db.exec(op::SAMPLE, "", &[h, 2, 1]);
        db.exec(op::SAMPLE, "", &[h, 3, 1]);
        assert_eq!(db.exec(op::INST_COV, "", &[h]), Ret::Real(100.0));
        let t = db.write_text();
        assert!(t.contains("\u{1}B\u{2}low"), "{t}");
        assert!(t.contains("\u{1}h\u{2}t.cg.data.low' 2"), "{t}");
    }

    #[test]
    fn hier_combine() {
        assert_eq!(combine_hier("a.b.c", "a.b.c"), "a.b.c");
        assert_eq!(combine_hier("a.x.c", "a.y.c"), "a.*.c");
        assert_eq!(combine_hier("q.a", "q.b"), "q.*");
        // The self test of `verilated_cov.cpp`.
        assert_eq!(combine_hier("a.b.c", "a.b"), "a.b*");
        assert_eq!(combine_hier("a.z.z.z.c", "a.b.c"), "a.*.c");
        assert_eq!(combine_hier("z", "a"), "*");
        assert_eq!(combine_hier("q.za", "q.zb"), "q.z*");
        assert_eq!(combine_hier("1.2.3.a", "9.8.7.a"), "*.a");
    }

    #[test]
    fn bin_guard_gates_only_its_bin() {
        let (mut db, h) = mk();
        db.exec(op::CP, "data\u{1f}f.v\u{1f}1\u{1f}1", &[h, 4, 0]);
        db.exec(
            op::BIN,
            "a\u{1f}n\u{1f}s\u{1f}f.v\u{1f}2\u{1f}3",
            &[h, 0, 0, BIN_IFF],
        );
        db.exec(op::RANGE, "", &[h, 0, 1, 1]);
        db.exec(
            op::BIN,
            "b\u{1f}n\u{1f}s\u{1f}f.v\u{1f}3\u{1f}3",
            &[h, 0, 0, 0],
        );
        db.exec(op::RANGE, "", &[h, 0, 1, 1]);
        db.exec(op::FINISH, "", &[h]);
        // The guard of `a` is off: only `b` counts.
        db.exec(op::SAMPLE, "", &[h, 1, 1, 0]);
        assert_eq!(db.exec(op::INST_COV, "", &[h]), Ret::Real(50.0));
        db.exec(op::SAMPLE, "", &[h, 1, 1, 1]);
        assert_eq!(db.exec(op::INST_COV, "", &[h]), Ret::Real(100.0));
    }

    #[test]
    fn wildcard_array_is_a_bin_per_value_named_by_value() {
        let (mut db, h) = mk();
        db.exec(op::CP, "data\u{1f}f.v\u{1f}1\u{1f}1", &[h, 4, 0]);
        db.exec(
            op::BIN,
            "w\u{1f}n\u{1f}a\u{1f}f.v\u{1f}2\u{1f}3",
            &[h, 0, 0, BIN_WILDCARD],
        );
        // 4'b11??: 12..15.
        db.exec(op::WILD, "", &[h, 0, 0b1100, 0b1100]);
        db.exec(op::WILDX, "", &[h, 0, 0b1100, 0b1100, 4, 0]);
        db.exec(op::FINISH, "", &[h]);
        db.exec(op::SAMPLE, "", &[h, 13, 1]);
        let t = db.write_text();
        assert!(t.contains("t.cg.data.w[13]' 1"), "{t}");
        assert!(t.contains("t.cg.data.w[12]' 0"), "{t}");
        assert!(!t.contains("w[11]"), "{t}");
    }

    #[test]
    fn owner_lookup_finds_only_the_owners_instances() {
        let mut db = CovDb::new();
        let o1 = match db.exec(op::OWNER, "", &[0]) {
            Ret::Int(n) => u128::from(n),
            _ => unreachable!(),
        };
        let o2 = match db.exec(op::OWNER, "", &[0]) {
            Ret::Int(n) => u128::from(n),
            _ => unreachable!(),
        };
        assert_ne!(o1, o2);
        assert_eq!(db.exec(op::OWNER, "", &[o1]), Ret::Int(o1 as u64));
        for o in [o1, o2, o1] {
            db.exec(op::NEW, "t.cg\u{1f}f.v", &[0, 1, 0, o]);
        }
        assert_eq!(db.exec(op::NEXT, "t.cg", &[o1, 0]), Ret::Int(1));
        assert_eq!(db.exec(op::NEXT, "t.cg", &[o1, 1]), Ret::Int(3));
        assert_eq!(db.exec(op::NEXT, "t.cg", &[o1, 3]), Ret::Int(0));
        assert_eq!(db.exec(op::NEXT, "t.cg", &[o2, 0]), Ret::Int(2));
    }

    #[test]
    fn real_keys_order_as_numbers() {
        let k = |x: f64| realkey(x.to_bits());
        assert!(k(-2.5) < k(-1.0) && k(-1.0) < k(0.0) && k(0.0) < k(0.5) && k(0.5) < k(1e20));
        assert_eq!(k(-0.0), k(0.0));
    }

    #[test]
    fn signed_keys_order() {
        assert!(key(0xF, 4, true) < key(1, 4, true));
        assert!(key(0xF, 4, false) > key(1, 4, false));
    }
}
