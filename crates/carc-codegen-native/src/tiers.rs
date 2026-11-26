// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The exact two-tier four-state model (lane v10-tiers, `CARC_TIERS=1`, generation time, default off;
//! `docs/design/fourstate-tiers.md` section 3-4, `docs/spikes/v10-tiers.md`).
//!
//! **Tier G** is the code the generator always emitted (dual path, `xb` bitmap and `cx` counters maintained, exact).
//! **Tier S** is a second set of the clock/comb walkers (`dw<W>_t`, `crun<W>_t`, cluster twins `dc<N>_t`, callee twins)
//! that exists next to tier G and shares its state, dirty marks and NBA machinery.
//!
//! The X region (`xres::is_x_region`, or `CARC_TIER_REGION=allcold|allhot|rand:<seed>` for the tests) splits the
//! variables into *hot* (may hold an unknown bit in steady state) and *cold*. The bitmap `xb` stays exact in BOTH tiers (every
//! store of an unknown plane goes through `xbp`/`xflip`), and tier S's invariant is **per twin** (lane v10-local, no global deopt):
//!
//! * the G -> S test is `xb | nb` AND the cold mask == 0 (`tier_try`);
//! * a twin's constants assume a set of cold bits clear (recorded while the twin is made: `subst`, `subst_nb`, `mask_fold`,
//!   `drop_cold_nx`, callee twins merged). The twin is a dispatch entity; `xflip` (every change of `xb`) and `nbp` (every change of
//!   a shadow-X bit of a cold target) call `tt_set`, which counts the tainted bits (`xb | nb`) of every entity that depends on
//!   the bit and keeps the mask `s.tdk` (counter != 0). The dispatch at every cluster / arm / commit / initialisation is one bit
//!   test: a demoted twin runs tier G's text (exact for any state), a promoted one its constants;
//! * transitive demotion is free (tier G's text taints what it writes), re-promotion is the counter returning to 0;
//! * the hot twins of `tiers_hot` / `tiers_arm` depend on every cold bit (`s.tdc0`, the number of tainted bits).
//!
//! A cold twin is the tier G function with the guards of cold bits made constants (`s.xb[W]` of a word with no hot bit
//! is `0u8`, `s.cx[K]` of a counter whose set has no hot bit is `0u8`, `xbc(s, B)` of a cold bit is `false`: all
//! exact while the invariant holds) and the guarded branches whose guard folds to a constant taken. A function that
//! does not change stays tier G's. No classification of clusters is needed for exactness: a cluster that reads a hot
//! variable keeps its (non-constant) guard; the classification only shows in what folds away.
//!
//! The twins are made by a text pass over the finished source (like `ceil.rs`), the state fields, the runtime
//! (`tier_pick`, `tier_try`, `tt_set`, `tier_verify`, the fuzzer `CARC_TIER_FUZZ`) and the `xflip` hook by the generator.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;

/// `CARC_TIERS`, or `auto` when it is unset and the caller is the self-profile flow of `--binary --build`
/// ([`set_tiers_default_auto`]; `docs/bench/rtlmeter-2026-11-21.md`); anything else that generates (tests, `--lib-create`, no
/// self-profile) keeps the plain generation. `CARC_TIERS=0` is the plain flow everywhere.
fn tiers_env() -> String {
    std::env::var("CARC_TIERS").unwrap_or_else(|_| {
        if DEFAULT_AUTO.load(std::sync::atomic::Ordering::Relaxed) {
            "auto".to_string()
        } else {
            String::new()
        }
    })
}

static DEFAULT_AUTO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The self-profile flow will run for this build: an unset `CARC_TIERS` means `auto` from here on.
pub fn set_tiers_default_auto(on: bool) {
    DEFAULT_AUTO.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Generation-time switch.
pub(crate) fn active() -> bool {
    match tiers_env().as_str() {
        "" | "0" => false,
        // the self-profile flow (`selfpgo`) decides: off for the first generation, on after the training run
        "auto" | "auto1" | "auto2" | "auto3" => AUTO_ON.load(std::sync::atomic::Ordering::Relaxed),
        _ => true,
    }
}

static AUTO_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// `CARC_TIERS=auto|auto2`: the self-profile flow turns tier generation on for the regeneration that follows the training
/// run (the X region is set by [`crate::set_xregion`]) and off again if that build fails.
pub fn set_tiers_auto(on: bool) {
    AUTO_ON.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// `CARC_TIERS` value: `Some(1)` = `auto1` (one instrumented build of the normal source records region and profile),
/// `Some(2)` = `auto2` (a second instrumented build of the tiered source records the profile), `None` otherwise.
pub fn tiers_auto_mode() -> Option<u8> {
    match tiers_env().as_str() {
        "auto1" => Some(1),
        "auto2" => Some(2),
        // `auto3`: as `auto2`, but the first pass is only a recorder build at opt-level 0 (no profile counters)
        "auto3" => Some(3),
        // the default: `auto3`, except for a giant design, which takes the plain self-profile flow: its tiered flow (recorder in
        // the instrumented model, `auto2`: the opt-level-0 recorder of `auto3` is more than 4 GB of code and does not link) made
        // NVDLA gnet 516 s against 377 s plain (v11 analysis section 33); `CARC_TIERS=auto2` still builds it tiered
        "auto" => (!crate::crates::last_design_giant()).then_some(3),
        _ => None,
    }
}

/// `CARC_TIER_FUZZ=<seed>` is set (generation and run time): forced switches and forced mid-step deopts.
pub(crate) fn fuzz_seed() -> Option<u64> {
    std::env::var("CARC_TIER_FUZZ")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|s| *s != 0)
}

/// The plan of the design being generated (set by [`prepare`], read by [`rewrite`]).
pub(crate) struct Plan {
    /// Number of bits of the X-present bitmap (a multiple of 64).
    pub(crate) nbits: usize,
    /// Cold bits, one bit each, in 64-bit words.
    pub(crate) cold: Vec<u64>,
    /// Counter `k` of `s.cx` counts a set of bits none of which is hot.
    pub(crate) cx_cold: Vec<bool>,
    /// Lane v10-local: the (byte, mask) sets of the `cx` counters (what a folded `s.cx[K]` depends on).
    pub(crate) cx_sets: Vec<Vec<(usize, u8)>>,
    /// The bitmap bit of every four-state scalar/wide variable (`qx<v>` fields) and of every array (`arr`).
    pub(crate) var_bit: HashMap<u32, usize>,
    pub(crate) arr_vars: HashSet<u32>,
    /// Variables that have a plane but no bitmap bit (never unknown).
    pub(crate) nobit: HashSet<u32>,
    /// The bits that name a variable.
    pub(crate) bit_names: HashSet<usize>,
    /// Variables wider than a quad (their planes are limb arrays).
    pub(crate) wide: HashSet<u32>,
}

/// Lane v10-local: the cold bits a twin's constants depend on. A twin is valid exactly while all of them are clear
/// (`xb | nb`); the run-time counter `s.tdc[id]` of its dispatch id counts the tainted ones (`docs/spikes/v10-local.md`).
const INF: usize = usize::MAX;
/// Dispatch entities with a bit in the demotion mask of the state (`tdk: [u64; 128]`): the dirty-walk clusters (entity = cluster number, so
/// `DT<W>[b]` finds its bit as `tdk[W] >> b`), then the arms, commits and the shadow initialisation. Entities past the cap depend on every
/// cold bit (`Dem::Any`: exact, only less local).
const ENTCAP: usize = 8192;

/// What a dispatch site tests.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Dem {
    /// The twin folds no cold bit: never demoted.
    Never,
    /// The twin depends on every cold bit (hot twins, entities past the cap): demoted while ANY cold bit is tainted (`s.tdc0`).
    Any,
    /// Demoted while a cold bit of its dependency set is tainted: bit `e` of the mask `tdk`.
    Ent(usize),
}

/// The dependency sets of the dispatch entities of one design.
struct Deps {
    sets: HashMap<usize, BTreeSet<usize>>,
    /// Clusters (below `ENTCAP`) that depend on every cold bit: their mask bit follows the global taint count.
    any_clusters: BTreeSet<usize>,
    /// The next entity of the arms, commits and the initialisation (they start past the cluster numbers).
    next: usize,
}

impl Deps {
    fn new(max_cluster: usize) -> Self {
        let base = (max_cluster + 1).div_ceil(64) * 64;
        Deps {
            sets: HashMap::new(),
            any_clusters: BTreeSet::new(),
            next: base,
        }
    }
    fn classify(d: &BTreeSet<usize>) -> Option<bool> {
        // Some(true) = any, Some(false) = never, None = a set
        if d.contains(&INF) {
            Some(true)
        } else if d.is_empty() {
            Some(false)
        } else {
            None
        }
    }
    /// The dispatch of cluster `c`.
    fn cluster(&mut self, c: usize, d: BTreeSet<usize>) -> Dem {
        match Self::classify(&d) {
            Some(false) => Dem::Never,
            Some(true) => {
                if c < ENTCAP {
                    self.any_clusters.insert(c);
                }
                Dem::Any
            }
            None if c >= ENTCAP => Dem::Any,
            None => {
                self.sets.insert(c, d);
                Dem::Ent(c)
            }
        }
    }
    /// The dispatch of an arm, a commit or the shadow initialisation.
    fn other(&mut self, d: BTreeSet<usize>) -> Dem {
        match Self::classify(&d) {
            Some(false) => Dem::Never,
            Some(true) => Dem::Any,
            None if self.next >= ENTCAP => Dem::Any,
            None => {
                let e = self.next;
                self.next += 1;
                self.sets.insert(e, d);
                Dem::Ent(e)
            }
        }
    }
}

thread_local! {
    /// The scopes of the twin being generated (innermost last); the folds of `subst` / `subst_nb` / `mask_fold` /
    /// `drop_cold_nx` add the bits their constants assume clear.
    static REC: RefCell<Vec<BTreeSet<usize>>> = const { RefCell::new(Vec::new()) };
    /// The dependencies of the callee twins already made (merged into every caller, memo hits included).
    static CALLEE_DEPS: RefCell<HashMap<String, BTreeSet<usize>>> = RefCell::new(HashMap::new());
}

fn rec_push() {
    REC.with(|r| r.borrow_mut().push(BTreeSet::new()));
}

fn rec_pop() -> BTreeSet<usize> {
    REC.with(|r| r.borrow_mut().pop().unwrap_or_default())
}

fn rec_merge(d: &BTreeSet<usize>) {
    REC.with(|r| {
        if let Some(t) = r.borrow_mut().last_mut() {
            t.extend(d.iter().copied());
        }
    });
}

/// The twin depends on every cold bit (the hot-cluster / hot-arm twins of `tiers_hot` / `tiers_arm`: their dispatch id is 0).
fn rec_inf() {
    REC.with(|r| {
        if let Some(t) = r.borrow_mut().last_mut() {
            t.insert(INF);
        }
    });
}

fn rec_bits(p: &Plan, bits: impl Iterator<Item = usize>) {
    REC.with(|r| {
        if let Some(t) = r.borrow_mut().last_mut() {
            t.extend(bits.filter(|b| *b < p.nbits && p.bit_cold(*b) && p.named(*b)));
        }
    });
}

impl Plan {
    fn rec_word8(&self, w: usize) {
        rec_bits(self, w * 8..w * 8 + 8);
    }
    fn rec_word64(&self, k: usize) {
        rec_bits(self, k * 64..k * 64 + 64);
    }
    fn rec_cx(&self, k: usize) {
        if let Some(set) = self.cx_sets.get(k) {
            rec_bits(
                self,
                set.iter().flat_map(|(byte, m)| {
                    (0..8)
                        .filter(move |i| m & (1u8 << i) != 0)
                        .map(move |i| byte * 8 + i)
                }),
            );
        }
    }
}

thread_local! {
    static PLAN: RefCell<Option<Plan>> = const { RefCell::new(None) };
    /// Lane v10-arms2: the cold `cra<w>_<b>_t` twins within the per-arm inline budget, with their source size.
    static INLINE_OK: RefCell<HashMap<String, usize>> = RefCell::new(HashMap::new());
}

thread_local! {
    /// Variables written by a unit with no fast body (it can create X from known inputs: `'x`, an out-of-range select, ..).
    static BIRTH: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
}

/// One unit's data flow: (clocked, variables read, variables written).
type UnitFlow = (bool, Vec<usize>, Vec<usize>);

thread_local! {
    /// Lane v10-eh2t: the data flow of the four-state units: (clocked, variables read, variables written).
    static FLOW: RefCell<Vec<UnitFlow>> = const { RefCell::new(Vec::new()) };
}

/// Lane v10-eh2t: record the reads and writes of one unit (called by the unit emitter), for the hot closure (`CARC_TIER_FLOW`).
pub(crate) fn note_flow(clocked: bool, rd: Vec<usize>, wr: Vec<usize>) {
    if active() && flow_mode().is_some() {
        FLOW.with(|f| f.borrow_mut().push((clocked, rd, wr)));
    }
}

fn flow_mode() -> Option<String> {
    std::env::var("CARC_TIER_FLOW")
        .ok()
        .filter(|v| !v.is_empty() && v != "0")
}

/// Lane v10-tiers2 (step 1): the variables a unit with no fast body writes (called by the unit emitter).
pub(crate) fn note_birth(vars: impl Iterator<Item = usize>) {
    if active() {
        BIRTH.with(|b| b.borrow_mut().extend(vars));
    }
}

/// Lane v10-eh2t: merge neighbouring COLD clusters. `starts` are the cluster boundaries over `order` (`[0, .., order.len()]`); a cluster
/// is cold when no step of it is `live` (reads or writes a variable of the X region, or one a unit with no fast body writes). Cold
/// clusters never take the four-state slow sequence, so a bigger one only saves dirty tests, snapshots, compares and marks (the
/// two-state build's 32 steps against the LRM default's 12). Adjacent cold clusters merge while the result holds at most `cap`
/// steps. Exact: a cluster only decides how many units run per dirty bit, evaluating a clean comb unit again changes nothing.
pub(crate) fn merge_cold_clusters(
    starts: &[usize],
    order: &[usize],
    live: &dyn Fn(usize) -> bool,
    cap: usize,
) -> Vec<usize> {
    if starts.len() < 3 || cap < 2 {
        return starts.to_vec();
    }
    let mut out = vec![starts[0]];
    let mut cur_cold = false;
    let mut cur_len = 0usize;
    for w in starts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let cold = order[a..b].iter().all(|&i| !live(i));
        let len = b - a;
        if cold && cur_cold && cur_len + len <= cap {
            cur_len += len;
        } else {
            if a != starts[0] {
                out.push(a);
            }
            cur_cold = cold;
            cur_len = len;
        }
    }
    out.push(*starts.last().unwrap_or(&0));
    out
}

/// `CARC_TIER_CLUSTER=<cap>`: the step cap of a merged cold cluster (default off).
pub(crate) fn cold_cluster_cap() -> usize {
    if !active() {
        return 0;
    }
    std::env::var("CARC_TIER_CLUSTER")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

/// Lane v10-eh2t: is the variable called `name` in the region, judged by NAME (the cluster planner runs before the plan is mapped)?
/// `None`: no region is known (`CARC_TIER_REGION=hot:a,b` / `allcold`, else a recording).
pub(crate) fn region_hot_name(name: &str) -> Option<bool> {
    match std::env::var("CARC_TIER_REGION").ok().as_deref() {
        Some(r) if r.starts_with("hot:") => Some(
            r[4..]
                .split(',')
                .any(|x| name == x || name.ends_with(&format!(".{x}"))),
        ),
        Some("allcold") => Some(false),
        Some("allhot") => None,
        Some(_) => None,
        None => crate::xres::recorded_x_name(name),
    }
}

/// Is variable `v` one a unit with no fast body writes (the X-creating units of design section 4)?
pub(crate) fn is_birth(v: usize) -> bool {
    BIRTH.with(|b| b.borrow().contains(&v))
}

/// The region the tiers use: `Some(is_hot)` per variable, `None` = no tier S (no recording loaded, or `allhot`).
///
/// A recording of the training run misses the variables that go unknown only in some programs (`decode.op_type` of Vortex is
/// `'x` for an opcode `hello` never decodes: 88 000 deopts in saxpy). The static rule: a variable written by a unit that can
/// CREATE X (no fast body: the X-introducing operations of design section 4) is hot (`CARC_TIER_BIRTH=0` turns the rule off).
fn hot_fn(name_of: &dyn Fn(usize) -> String) -> Option<Box<dyn Fn(usize) -> bool>> {
    let base = hot_fn1(name_of)?;
    if std::env::var("CARC_TIER_BIRTH").is_ok_and(|v| v == "0") {
        return Some(base);
    }
    let mut birth: HashSet<usize> = BIRTH.with(|b| b.borrow().clone());
    // lane v10-eh2t: the hot closure. A variable a unit writes from a hot variable can hold X whatever the training run saw (a
    // register whose D input is X and whose enable never fired in training: EH2 dccm_data_lo_dc3ff.dout, 1 900 deopts per 300
    // iterations of Dhrystone). `CARC_TIER_FLOW=full` follows every unit, `=seq` only clocked units.
    if let Some(mode) = flow_mode() {
        let flows = FLOW.with(|f| f.borrow().clone());
        let seq = mode == "seq";
        let seqcomb = mode == "seqcomb";
        let mut hot: HashSet<usize> = birth.clone();
        // `seqcomb`: the seeds are the cold variables a clocked unit writes from a hot variable (a register whose D input is X and
        // whose enable never fired in training); the closure follows combinational units from the seeds only
        let mut seeds: HashSet<usize> = HashSet::new();
        if seqcomb {
            for (clocked, rd, wr) in &flows {
                if *clocked && rd.iter().any(|v| base(*v) || hot.contains(v)) {
                    for w in wr {
                        if !base(*w) {
                            seeds.insert(*w);
                        }
                    }
                }
            }
            hot.extend(seeds.iter().copied());
        }
        let mut grew = true;
        let mut added = 0usize;
        let mut rounds = 0;
        while grew {
            grew = false;
            rounds += 1;
            for (clocked, rd, wr) in &flows {
                if seq && !*clocked {
                    continue;
                }
                if seqcomb {
                    if *clocked || !rd.iter().any(|v| hot.contains(v) && !base(*v)) {
                        continue;
                    }
                } else if !rd.iter().any(|v| base(*v) || hot.contains(v)) {
                    continue;
                }
                {
                    for w in wr {
                        if !base(*w) && hot.insert(*w) {
                            grew = true;
                            added += 1;
                            birth.insert(*w);
                        }
                    }
                }
            }
        }
        if seqcomb {
            birth.extend(hot.iter().copied());
        }
        if std::env::var_os("CARC_NATIVE_LOG").is_some() {
            eprintln!(
                "carc-native: CARC_TIER_FLOW={mode}: {} units, {} seeds, {added} cold variables become hot in {rounds} rounds",
                flows.len(),
                seeds.len()
            );
        }
    }
    if std::env::var_os("CARC_NATIVE_LOG").is_some() {
        let extra = birth.iter().filter(|v| !base(**v)).count();
        eprintln!(
            "carc-native: CARC_TIERS: {} variables written by X-creating units, {extra} of them widen the region",
            birth.len()
        );
    }
    Some(Box::new(move |v| base(v) || birth.contains(&v)))
}

fn hot_fn1(name_of: &dyn Fn(usize) -> String) -> Option<Box<dyn Fn(usize) -> bool>> {
    let base = hot_fn0(name_of)?;
    // `CARC_TIER_HOT_EXTRA=a,b`: these variables (name suffixes) are hot besides the region (a profile miss found by a run)
    let Some(extra) = std::env::var("CARC_TIER_HOT_EXTRA")
        .ok()
        .filter(|v| !v.is_empty())
    else {
        return Some(base);
    };
    let names: Vec<String> = extra.split(',').map(str::to_string).collect();
    let hot: HashSet<usize> = crate::fast::qsplit_vars()
        .iter()
        .map(|(v, _)| *v)
        .chain(crate::fast::qarr_vars().iter().map(|(v, ..)| *v))
        .filter(|v| {
            let n = name_of(*v);
            !n.is_empty()
                && names
                    .iter()
                    .any(|x| n == *x || n.ends_with(&format!(".{x}")) || n.ends_with(x.as_str()))
        })
        .collect();
    Some(Box::new(move |v| base(v) || hot.contains(&v)))
}

/// Lane v10-foot: which steps of the comb schedule are hot (read or write a variable of the region), for the cluster cut
/// (`mincut::segment_typed`: hot steps in clusters of the build's size, cold ones in their own bounds `CARC_TIER_CMIN`/`CARC_TIER_CMAX`,
/// never mixed). Lane v10-eh1t: default ON under tiers (`CARC_TIER_CLUS=0` off; `CARC_TIER_CLUS_MAXHOT=<percent>` keeps the fixed cut when more than 25 % of the steps are hot: Vortex mini 47 %, EH1 4 %, EH2 5 %):
/// EH1 dhry -12 % cycles (`docs/spikes/v10-eh1t.md`); v10-foot measured the 32..64 setting slower on Vortex saxpy. `vars_of(i)` = the variables step `i` reads or writes. `None`: no tiers, no region, or not a design with two-plane variables.
pub(crate) fn clus_hot(
    n: usize,
    vars_of: &dyn Fn(usize) -> Vec<usize>,
    name_of: &dyn Fn(usize) -> String,
) -> Option<Vec<bool>> {
    if !active()
        || std::env::var("CARC_TIER_CLUS").is_ok_and(|v| v == "0")
        || !crate::fast::quad_native_any()
    {
        return None;
    }
    let steps: Vec<Vec<usize>> = (0..n)
        .map(|i| {
            vars_of(i)
                .into_iter()
                .filter(|v| crate::fast::xbit(*v).is_some())
                .collect()
        })
        .collect();
    let region = std::env::var("CARC_TIER_REGION").ok();
    let hot: Box<dyn Fn(usize) -> bool> = match region.as_deref() {
        Some("allhot") => return None,
        Some("allcold") => Box::new(|_| false),
        Some(r) if r.starts_with("hot:") => {
            let names: Vec<String> = r[4..].split(',').map(str::to_string).collect();
            Box::new(move |v| {
                let nm = name_of(v);
                !nm.is_empty()
                    && names
                        .iter()
                        .any(|x| nm == *x || nm.ends_with(&format!(".{x}")))
            })
        }
        Some(r) if r.starts_with("rand:") => {
            let seed: u64 = r[5..].parse().unwrap_or(1);
            Box::new(move |v| rand_hot(seed, v))
        }
        _ => {
            let mut all: Vec<usize> = steps.iter().flatten().copied().collect();
            all.sort_unstable();
            all.dedup();
            let plan: Vec<(usize, String)> = all.iter().map(|&v| (v, name_of(v))).collect();
            let plan_ref: Vec<(usize, &str, u32, u32)> =
                plan.iter().map(|(v, nm)| (*v, nm.as_str(), 1, 0)).collect();
            crate::xres::map_plan(&plan_ref);
            if !crate::xres::has_map() {
                return None;
            }
            Box::new(crate::xres::is_x_region)
        }
    };
    let h: Vec<bool> = steps.iter().map(|vs| vs.iter().any(|v| hot(*v))).collect();
    let max_hot: usize = std::env::var("CARC_TIER_CLUS_MAXHOT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(25);
    (h.iter().filter(|x| **x).count() * 100 <= max_hot * h.len().max(1)).then_some(h)
}

/// The random region of the fuzzer (`rand:<seed>`): about 35 % of the variables.
pub(crate) fn rand_hot(seed: u64, v: usize) -> bool {
    let mut x = (v as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ seed.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 31;
    x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 29;
    x % 100 < 35
}

fn hot_fn0(name_of: &dyn Fn(usize) -> String) -> Option<Box<dyn Fn(usize) -> bool>> {
    match std::env::var("CARC_TIER_REGION").ok().as_deref() {
        // `hot:a,b`: exactly the variables of these names (suffix of the hierarchical name) are hot (hand tests)
        Some(r) if r.starts_with("hot:") => {
            let names: Vec<String> = r[4..].split(',').map(str::to_string).collect();
            let hot: HashSet<usize> = crate::fast::qsplit_vars()
                .iter()
                .map(|(v, _)| *v)
                .chain(crate::fast::qarr_vars().iter().map(|(v, ..)| *v))
                .filter(|v| {
                    let n = name_of(*v);
                    !n.is_empty()
                        && names
                            .iter()
                            .any(|x| n == *x || n.ends_with(&format!(".{x}")))
                })
                .collect();
            return Some(Box::new(move |v| hot.contains(&v)));
        }
        Some("allhot") => return None,
        Some("allcold") => return Some(Box::new(|_| false)),
        Some(r) if r.starts_with("rand:") => {
            let seed: u64 = r[5..].parse().unwrap_or(1);
            return Some(Box::new(move |v| {
                let mut x = (v as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15)
                    ^ seed.wrapping_mul(0xBF58_476D_1CE4_E5B9);
                x ^= x >> 31;
                x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
                x ^= x >> 29;
                x % 100 < 35
            }));
        }
        _ => {}
    }
    if crate::xres::has_map() {
        return Some(Box::new(crate::xres::is_x_region));
    }
    // the fuzzer without a recording: a random region (every region is exact, a wrong one only deopts)
    if let Some(seed) = fuzz_seed() {
        return Some(Box::new(move |v| {
            let mut x = (v as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15)
                ^ seed.wrapping_mul(0xBF58_476D_1CE4_E5B9);
            x ^= x >> 31;
            x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
            x ^= x >> 29;
            x % 100 < 35
        }));
    }
    None
}

/// Is tier S generated for this design? (`CARC_TIERS`, the design has the X-present bitmap and its counters, a region.)
pub(crate) fn on() -> bool {
    PLAN.with(|p| p.borrow().is_some())
}

/// The counters (`xs` sets) are known and the variables of the plan are mapped: decide the cold mask and return the runtime text.
/// `xs_sets`: for each counter of `cx` its (byte, mask) sets of bitmap bits; `xchk`: `CARC_XB_CHECK` is on.
pub(crate) fn prepare(
    tdi: usize,
    xs_sets: &[Vec<(usize, u8)>],
    xchk: bool,
    name_of: &dyn Fn(usize) -> String,
) -> String {
    PLAN.with(|p| *p.borrow_mut() = None);
    HOT_CHOICE.with(|c| c.set(false));
    if !active() || !crate::fast::xb_present() || !crate::fast::xcount_on() {
        return String::new();
    }
    decide_hot_form();
    let Some(hot) = hot_fn(name_of) else {
        return String::new();
    };
    let nbits = crate::fast::xb_words() * 8;
    let nw = nbits / 64;
    let mut cold = vec![0u64; nw];
    let mut arrays: Vec<(usize, usize, usize)> = Vec::new(); // (var, bit, rank)
    let mut n_cold = 0usize;
    let mut n_all = 0usize;
    let mut var_bit: HashMap<u32, usize> = HashMap::new();
    let mut arr_vars: HashSet<u32> = HashSet::new();
    let mut nobit: HashSet<u32> = HashSet::new();
    let mut bit_names: HashSet<usize> = HashSet::new();
    let mut wide: HashSet<u32> = HashSet::new();
    // the hot scalar variables of the rebuild at a switch back to tier G: (bit, the unknown plane is not zero)
    let mut rb_ents: Vec<String> = Vec::new();
    let mut hot_bits: Vec<usize> = Vec::new();
    for (v, qw) in crate::fast::qsplit_vars() {
        if let Some(b) = crate::fast::xbit(v) {
            var_bit.insert(v as u32, b);
            bit_names.insert(b);
            if qw > crate::fast::MAX_QUAD {
                wide.insert(v as u32);
            }
            if hot(v) {
                hot_bits.push(b);
                rb_ents.push(if qw > crate::fast::MAX_QUAD {
                    format!("({b}, carcilator_rt::native::quad::plane_nz(&s.qx{v}))")
                } else {
                    format!("({b}, s.qx{v} != 0)")
                });
            }
        } else {
            nobit.insert(v as u32);
        }
    }
    for (v, _, _) in crate::fast::qarr_vars() {
        if let Some(b) = crate::fast::xbit(v) {
            var_bit.insert(v as u32, b);
            bit_names.insert(b);
            arr_vars.insert(v as u32);
            if hot(v) {
                hot_bits.push(b);
            }
        }
    }
    for (v, _) in crate::fast::qsplit_vars() {
        if let Some(b) = crate::fast::xbit(v) {
            n_all += 1;
            if !hot(v) {
                cold[b >> 6] |= 1u64 << (b & 63);
                n_cold += 1;
            }
        }
    }
    for (v, _, _) in crate::fast::qarr_vars() {
        if let Some(b) = crate::fast::xbit(v) {
            n_all += 1;
            if !hot(v) {
                cold[b >> 6] |= 1u64 << (b & 63);
                n_cold += 1;
                if let Some(rank) = crate::fast::xarr_rank(v) {
                    arrays.push((v, b, rank));
                }
            }
        }
    }
    if n_cold == 0 {
        return String::new();
    }
    // a bit that names no variable never turns on: it counts as cold
    let known: BTreeSet<usize> = crate::fast::qsplit_vars()
        .iter()
        .map(|(v, _)| *v)
        .chain(crate::fast::qarr_vars().iter().map(|(v, ..)| *v))
        .filter_map(crate::fast::xbit)
        .collect();
    let is_hot_bit = |b: usize| known.contains(&b) && cold[b >> 6] >> (b & 63) & 1 == 0;
    let cx_cold: Vec<bool> = xs_sets
        .iter()
        .map(|set| {
            !set.iter()
                .any(|(byte, m)| (0..8).any(|i| m & (1u8 << i) != 0 && is_hot_bit(byte * 8 + i)))
        })
        .collect();
    if std::env::var_os("CARC_NATIVE_LOG").is_some() {
        eprintln!(
            "carc-native: CARC_TIERS: {n_cold} of {n_all} four-state variables cold, {} of {} cx counters cold",
            cx_cold.iter().filter(|c| **c).count(),
            cx_cold.len()
        );
    }
    let fuzz = fuzz_seed().is_some();
    crate::tiers_fine::note_vars(
        crate::fast::qsplit_vars()
            .iter()
            .map(|(v, qw)| (*v as u32, *qw, name_of(*v))),
    );
    let mut names = vec![String::new(); nbits];
    for (v, _) in crate::fast::qsplit_vars() {
        if let Some(b) = crate::fast::xbit(v) {
            names[b] = name_of(v);
        }
    }
    for (v, _, _) in crate::fast::qarr_vars() {
        if let Some(b) = crate::fast::xbit(v) {
            names[b] = name_of(v);
        }
    }
    let names = names
        .iter()
        .map(|n| format!("{n:?}"))
        .collect::<Vec<_>>()
        .join(", ");
    let words = cold
        .iter()
        .map(|w| format!("{w:#x}u64"))
        .collect::<Vec<_>>()
        .join(", ");
    let mut t = String::new();
    let _ = writeln!(t, "static TXC: [u64; {nw}] = [{words}];");
    if !hot_on() {
        hot_bits.clear();
        rb_ents.clear();
    }
    // tier S keeps every HOT bit of the bitmap set (hot variables are always planes there, `xbp` of a hot bit is not run by the
    // twins): the entry sets them, the exit rebuilds them from the planes
    hot_bits.sort_unstable();
    if mix_on() {
        let mut pin = vec![0u64; nw];
        for &b in &hot_bits {
            pin[b >> 6] |= 1u64 << (b & 63);
        }
        let _ = writeln!(
            t,
            "static TPIN: [u64; {nw}] = [{}];",
            pin.iter()
                .map(|w| format!("{w:#x}u64"))
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    let _ = writeln!(
        t,
        "static THB: [u32; {}] = [{}];",
        hot_bits.len(),
        hot_bits
            .iter()
            .map(|b| b.to_string())
            .collect::<Vec<_>>()
            .join(", ")
    );
    for (k, c) in rb_ents.chunks(256).enumerate() {
        let body: String = c
            .iter()
            .map(|e| {
                let (b, nz) = e[1..e.len() - 1].split_once(", ").unwrap_or(("0", "false"));
                format!("    xbp(s, {b}, {nz});\n")
            })
            .collect();
        let _ = writeln!(
            t,
            "#[inline(never)]\nfn tier_rb{k}(s: &mut D{tdi}) {{\n{body}}}"
        );
    }
    let rb_calls: String = (0..rb_ents.len().div_ceil(256))
        .map(|k| format!("    tier_rb{k}(s);\n"))
        .collect();
    let _ = writeln!(
        t,
        "#[inline(never)]\nfn tier_rebuild(s: &mut D{tdi}) {{\n{rb_calls}}}"
    );
    let _ = writeln!(t, "static TXN: [&str; {nbits}] = [{names}];");
    // `CARC_TIER_DUMP=1` (generation time, lane v10-div): the unknown plane of the variable behind a bitmap bit, for the entry-blocked note
    {
        let mut arms = String::new();
        if std::env::var_os("CARC_TIER_DUMP").is_some() {
            for (v, qw) in crate::fast::qsplit_vars() {
                if let Some(b) = crate::fast::xbit(v) {
                    if qw > crate::fast::MAX_QUAD {
                        let _ = writeln!(
                            arms,
                            "        {b} => format!(\"wide nz={{}}\", carcilator_rt::native::quad::plane_nz(&s.qx{v})),"
                        );
                    } else {
                        let _ = writeln!(
                            arms,
                            "        {b} => format!(\"qv={{:#x}} qx={{:#x}}\", s.qv{v}, s.qx{v}),"
                        );
                    }
                }
            }
        }
        let _ = writeln!(
            t,
            "#[allow(unused_variables)]\nfn tier_dump(s: &D{tdi}, b: usize) -> String {{\n    match b {{\n{arms}        _ => String::new(),\n    }}\n}}"
        );
        // `CARC_TIER_DUMP_SEL=var:width:offset:len,..` (generation time): slices of wide variables, printed with the entry-blocked note
        let mut sel = String::new();
        if let Ok(spec) = std::env::var("CARC_TIER_DUMP_SEL") {
            for item in spec.split(',').filter(|x| !x.is_empty()) {
                let f: Vec<&str> = item.split(':').collect();
                if f.len() == 4 {
                    let (v, w, o, l) = (f[0], f[1], f[2], f[3]);
                    let _ = writeln!(
                        sel,
                        "    {{ let q = carcilator_rt::native::qp::qsel_pl::<u16, {l}>(&s.qv{v}, &s.qx{v}, {w}, {o}i64); eprintln!(\"carc-tier: sel {v}@{o}+{l}: v={{:#x}} u={{:#x}}\", q.v, q.u); }}"
                    );
                }
            }
        }
        let _ = writeln!(
            t,
            "#[allow(unused_variables)]\nfn tier_dump_sel(s: &D{tdi}) {{\n{sel}}}"
        );
    }
    // the rescan of a cold array whose (lazy) bit is still set: the G -> S test needs the bit to be exact
    let mut rescan = String::new();
    for (v, b, _) in &arrays {
        let _ = writeln!(
            rescan,
            "    if s.xb[{}] & {:#x}u8 != 0 {{ let nz = xau{v}(s); xbp(s, {b}, nz); }}",
            b >> 3,
            1u32 << (b & 7)
        );
    }
    let check = if xchk {
        "    xb_check(s, \"tier\");\n"
    } else {
        ""
    };
    let fz = if fuzz {
        "#[inline(never)]\nfn tier_fuzz(s: &mut D{tdi}) {\n    let mut x = s.tfz;\n    x ^= x << 13;\n    x ^= x >> 7;\n    x ^= x << 17;\n    s.tfz = x;\n    if s.tier_s {\n        if x & 3 == 0 {\n            tier_clock(s);\n            s.tier_s = false;\n            tier_rebuild(s);\n            s.tsw[2] += 1;\n        }\n    } else if (x >> 8) & 3 != 3 {\n        tier_try(s);\n    }\n}\n\n#[inline(always)]\nfn tier_fzd(s: &mut D{tdi}) -> bool {\n    let mut x = s.tfz;\n    x ^= x << 13;\n    x ^= x >> 7;\n    x ^= x << 17;\n    s.tfz = x;\n    x & 7 == 0\n}\n"
            .replace("{tdi}", &tdi.to_string())
    } else {
        String::new()
    };
    let fz_call = if fuzz {
        "    if s.tfz != 0 { tier_fuzz(s); }\n"
    } else {
        ""
    };
    let (fc_rt, fc_call) = crate::tiers_fine::census_runtime();
    t.push_str(&fc_rt);
    let _ = write!(
        t,
        r#"#[inline(always)]
fn tier_tsc() -> u64 {{
    #[cfg(target_arch = "x86_64")]
    {{
        // SAFETY: `rdtsc` has no preconditions.
        unsafe {{ core::arch::x86_64::_rdtsc() }}
    }}
    #[cfg(not(target_arch = "x86_64"))]
    {{
        0
    }}
}}

#[inline(never)]
fn tier_clock(s: &mut D{tdi}) {{
    let t = tier_tsc();
    if s.tlast != 0 {{
        s.tts[s.tier_s as usize] += t.wrapping_sub(s.tlast);
    }}
    s.tlast = t;
}}

/// Lane v10-local: the taint of cold bit `b` (`xb | nb`) changed while tier S runs: the twins whose constants depend on it are
/// demoted (counter up) or promoted (counter down). `DEPO`/`DEPL` is the bit -> dispatch ids table the generator emits.
#[inline(never)]
fn tt_set(ttb: &mut [u64], tdc: &mut [u32], tdk: &mut [u64], tdc0: &mut u32, b: usize, on: bool) {{
    let m = 1u64 << (b & 63);
    if (ttb[b >> 6] & m != 0) == on {{
        return;
    }}
    ttb[b >> 6] ^= m;
    let (lo, hi) = (DEPO[b] as usize, DEPO[b + 1] as usize);
    if on {{
        *tdc0 += 1;
        if *tdc0 == 1 {{
            for (k, h) in tdk.iter_mut().zip(HOT0M.iter()) {{
                *k |= *h;
            }}
        }}
        for &e in &DEPL[lo..hi] {{
            let e = e as usize;
            tdc[e] += 1;
            if tdc[e] == 1 {{
                tdk[e >> 6] |= 1u64 << (e & 63);
            }}
        }}
    }} else {{
        *tdc0 -= 1;
        if *tdc0 == 0 {{
            for (k, h) in tdk.iter_mut().zip(HOT0M.iter()) {{
                *k &= !*h;
            }}
        }}
        for &e in &DEPL[lo..hi] {{
            let e = e as usize;
            tdc[e] -= 1;
            if tdc[e] == 0 {{
                tdk[e >> 6] &= !(1u64 << (e & 63));
            }}
        }}
    }}
}}

/// `nb_put` of a bit of a cold variable (lane v10-nba, v10-local): in tier S a change of the shadow-X bit changes the taint of the
/// bit (`xb | nb`), which demotes / promotes the twins that assume it clear.
#[inline(always)]
fn nbp<const N: usize, const M: usize>(nb: &mut [u8; N], xb: &[u8; M], ttb: &mut [u64], tdc: &mut [u32], tdk: &mut [u64], tdc0: &mut u32, ts: bool, b: usize, nz: bool) {{
    let old = (nb[b >> 3] >> (b & 7)) & 1 != 0;
    carcilator_rt::native::quad::nb_put(nb, b, nz);
    if ts && old != nz {{
        nbp_set(xb, ttb, tdc, tdk, tdc0, b, nz);
    }}
}}

#[inline(never)]
fn nbp_set<const M: usize>(xb: &[u8; M], ttb: &mut [u64], tdc: &mut [u32], tdk: &mut [u64], tdc0: &mut u32, b: usize, nz: bool) {{
    if nz {{
        nbp_note(b);
    }}
    tt_set(ttb, tdc, tdk, tdc0, b, nz || (xb[b >> 3] >> (b & 7)) & 1 != 0);
}}

/// `CARC_XB_CHECK`: the taint bitmap and the demotion counters against the bitmaps and the dependency table.
#[inline(never)]
fn tier_verify(s: &D{tdi}, what: &str) {{
    if !s.tier_s {{
        return;
    }}
    let mut want = vec![0u32; TDE];
    let mut want0 = 0u32;
    for k in 0..{nw}usize {{
        let cur = (carcilator_rt::native::quad::xbw(&s.xb, k) | carcilator_rt::native::quad::xbw(&s.nb, k)) & TXC[k];
        assert!(cur == s.ttb[k], "carc-tier: taint bitmap of word {{k}} is {{:#x}}, the bitmaps say {{cur:#x}} ({{what}})", s.ttb[k]);
        for i in 0..64usize {{
            if (cur >> i) & 1 != 0 {{
                let b = k * 64 + i;
                want0 += 1;
                for &c in &DEPL[DEPO[b] as usize..DEPO[b + 1] as usize] {{
                    want[c as usize] += 1;
                }}
            }}
        }}
    }}
    assert!(want0 == s.tdc0, "carc-tier: the global taint counter is {{}}, the bitmaps say {{want0}} ({{what}})", s.tdc0);
    assert!(s.tdc.len() == TDE, "carc-tier: {{}} demotion counters, {{TDE}} expected ({{what}})", s.tdc.len());
    for (id, (w, g)) in want.iter().zip(s.tdc.iter()).enumerate() {{
        assert!(w == g, "carc-tier: demotion counter {{id}} is {{g}}, the dependency table says {{w}} ({{what}})");
    }}
    // the mask: a counter's bit, the global count's bit for the clusters that depend on every cold bit
    let mut mask = [0u64; 128];
    for (e, g) in want.iter().enumerate() {{
        if *g != 0 {{
            mask[e >> 6] |= 1u64 << (e & 63);
        }}
    }}
    if want0 != 0 {{
        for (m, h) in mask.iter_mut().zip(HOT0M.iter()) {{
            *m |= *h;
        }}
    }}
    assert!(mask == s.tdk, "carc-tier: the demotion mask disagrees with the counters ({{what}})");
}}

/// `CARC_TIER_STATS=1`: the first few `nb` bits that made the shadow unknown in tier S.
#[cold]
#[inline(never)]
fn nbp_note(b: usize) {{
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    if std::env::var_os("CARC_TIER_STATS").is_some() && N.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 40 {{
        eprintln!("carc-nbp: deopt on bit {{b}}");
    }}
}}

/// `CARC_XTRACE=<bit>` (lane v10-div, generation with `CARC_TIER_DUMP`): every flip of one bitmap bit.
#[cold]
#[inline(never)]
fn xtrace(s: &D{tdi}, b: usize, on: bool) {{
    static T: std::sync::OnceLock<Vec<usize>> = std::sync::OnceLock::new();
    let t = T.get_or_init(|| std::env::var("CARC_XTRACE").map(|v| v.split(',').filter_map(|x| x.parse().ok()).collect()).unwrap_or_default());
    if t.contains(&b) {{
        eprintln!("carc-xtrace: bit {{b}} on={{on}} eval={{}}", s.tst[0] + s.tst[1]);
    }}
}}

/// `CARC_XTRACE=<bit>`: every `xbp` (kind 0) / `xbc` (kind 1) call on one bit, flip or not.
#[inline(never)]
fn xtrace_call(s: &D{tdi}, b: usize, on: bool, kind: u8) {{
    static T: std::sync::OnceLock<Vec<usize>> = std::sync::OnceLock::new();
    let t = T.get_or_init(|| std::env::var("CARC_XTRACE").map(|v| v.split(',').filter_map(|x| x.parse().ok()).collect()).unwrap_or_default());
    if !t.is_empty() && t.contains(&b) {{
        eprintln!("carc-xcall: bit {{b}} on={{on}} kind={{kind}} now={{}} eval={{}}", if b >= 1_000_000 {{ 0 }} else {{ s.xb[b >> 3] >> (b & 7) & 1 }}, s.tst[0] + s.tst[1]);
    }}
}}

/// `CARC_TIER_STATS=1`: the cold variables that kept the first few entry attempts from succeeding.
#[cold]
#[inline(never)]
fn tier_stuck_note(s: &mut D{tdi}) {{
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    if std::env::var_os("CARC_TIER_STATS").is_none() {{
        return;
    }}
    // the first six attempts, then every eighth up to 40 lines (lane v10-div: a blocker that is still there late is the interesting one)
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    // `CARC_TIER_STATS=2`: one line per attempt (evaluation index, number of blocking bits), the first 20000 attempts
    if std::env::var("CARC_TIER_STATS").is_ok_and(|v| v == "2") {{
        if n < 20000 {{
            let mut cnt = 0u32;
            for k in 0..{nw}usize {{
                cnt += (((carcilator_rt::native::quad::xbw(&s.xb, k) | carcilator_rt::native::quad::xbw(&s.nb, k)) & TXC[k]).count_ones());
            }}
            eprintln!("carc-tier: attempt {{n}} eval {{}} blocked {{cnt}}", s.tst[0]);
        }}
        return;
    }}
    if n >= 6 && (n % 8 != 0 || n >= 320) {{
        return;
    }}
    let mut shown = 0;
    tier_dump_sel(s);
    for k in 0..{nw}usize {{
        let xw = carcilator_rt::native::quad::xbw(&s.xb, k);
        let nw_ = carcilator_rt::native::quad::xbw(&s.nb, k);
        let bad = (xw | nw_) & TXC[k];
        for i in 0..64usize {{
            if (bad >> i) & 1 != 0 && shown < 24 {{
                shown += 1;
                eprintln!(
                    "carc-tier: attempt {{n}} entry blocked by bit {{}} {{}} (xb {{}} nb {{}}) {{}}",
                    k * 64 + i,
                    TXN.get(k * 64 + i).copied().unwrap_or(""),
                    (xw >> i) & 1,
                    (nw_ >> i) & 1,
                    tier_dump(s, k * 64 + i)
                );
            }}
        }}
    }}
}}

#[inline(never)]
fn tier_try(s: &mut D{tdi}) -> bool {{
    s.tcnt = 0;
{rescan}    // lane v10-eh1t: entry with a few tainted cold bits. A twin is dispatched on its own dependency counters (`tt_set`), so a design
    // that holds an unknown bit in a cold variable for good (a profile miss: EH1 cmark_iccm never entered tier S) enters with those
    // bits entered as taint: the twins that fold them run tier G's text, the others run the twin. `CARC_TIER_ENTRY_MAX=<n>` (default
    // 256, 0 = every cold bit must be clear as before) bounds the number of tainted bits at entry.
    let mut bad = 0u64;
    let mut ntaint = 0u32;
    for k in 0..{nw}usize {{
        let w = (carcilator_rt::native::quad::xbw(&s.xb, k) | carcilator_rt::native::quad::xbw(&s.nb, k)) & TXC[k];
        bad |= w;
        ntaint += w.count_ones();
    }}
    if bad != 0 && ntaint > s.tentry {{
        s.tnext = (s.tnext.saturating_mul(2)).min(s.tmax);
        tier_stuck_note(s);
        return false;
    }}
    tier_clock(s);
    for &b in THB.iter() {{
        xbp(s, b as usize, true);
    }}
    s.tier_s = true;
    // the tainted cold bits are entered below; every twin that folds one of them is demoted
    s.tdc.clear();
    s.tdc.resize(TDE, 0);
    s.tdk = [0u64; 128];
    s.tdc0 = 0;
    s.ttb.clear();
    s.ttb.resize({nw}, 0);
    for k in 0..{nw}usize {{
        let mut w = (carcilator_rt::native::quad::xbw(&s.xb, k) | carcilator_rt::native::quad::xbw(&s.nb, k)) & TXC[k];
        while w != 0 {{
            let b = k * 64 + w.trailing_zeros() as usize;
            w &= w - 1;
            tt_set(&mut s.ttb, &mut s.tdc[..], &mut s.tdk[..], &mut s.tdc0, b, true);
        }}
    }}
    s.tsw[0] += 1;
{check}    true
}}

{fz}#[inline(always)]
fn tier_pick(s: &mut D{tdi}) {{
    s.tst[s.tier_s as usize] += 1;
    if !s.tier_s {{
        s.tcnt += 1;
        if s.tcnt >= s.tnext {{
            tier_try(s);
        }}
    }}
{fz_call}}}

fn tier_init(s: &mut D{tdi}) {{
    // `CARC_TIER_EVERY=<n>`: try tier S every n static evaluations, no back-off (the tests)
    if let Some(n) = std::env::var("CARC_TIER_EVERY").ok().and_then(|v| v.parse::<u32>().ok()) {{
        s.tbase = n.max(1);
        s.tmax = s.tbase;
    }}
    if let Some(n) = std::env::var("CARC_TIER_ENTRY_MAX").ok().and_then(|v| v.parse::<u32>().ok()) {{
        s.tentry = n;
    }}
    s.tnext = s.tbase;
    s.tlast = tier_tsc();
    if let Some(v) = std::env::var("CARC_TIER_FUZZ").ok().and_then(|v| v.parse::<u64>().ok()) {{
        s.tfz = v.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    }}
}}

fn tier_report(s: &mut D{tdi}) {{
    // `CARC_TIER_STATS_OUT=<file>` (the self-profile training run, lane v10-hotsel): one line with the switch counts and the static
    // evaluations in each tier, which the flow reads to see whether tier S pays on the training program
    if let Some(f) = std::env::var_os("CARC_TIER_STATS_OUT") {{
        let _ = std::fs::write(f, format!("tier {{}} {{}} {{}} {{}}\n", s.tsw[0], s.tsw[1], s.tst[0], s.tst[1]));
    }}
    if std::env::var_os("CARC_TIER_STATS").is_none() {{
        return;
    }}
    tier_clock(s);
    eprintln!(
        "carc-tier: G->S {{}} S->G deopt {{}} forced {{}}; static evals in G {{}} in S {{}}; tsc in G {{}} in S {{}}",
        s.tsw[0], s.tsw[1], s.tsw[2], s.tst[0], s.tst[1], s.tts[0], s.tts[1]
    );
    eprintln!("carc-tier: taint events {{}}; demoted cluster/arm dispatches {{}}; demoted commits/initialisations {{}}; tainted cold bits {{}}", s.tdb.iter().map(|c| *c as u64).sum::<u64>(), s.tdn, s.tdm, s.tdc0);
    let mut v: Vec<(u32, usize)> = s.tdb.iter().enumerate().filter(|(_, c)| **c != 0).map(|(b, c)| (*c, b)).collect();
    v.sort_unstable_by(|a, b| b.cmp(a));
    for (c, b) in v.iter().take(12) {{
        eprintln!("carc-tier: deopt by bit {{b}} {{}}: {{c}}", TXN.get(*b).copied().unwrap_or(""));
    }}
{fc_call}}}
"#,
        tdi = tdi,
        nw = nw,
        rescan = rescan,
        check = check,
        fz = fz,
        fz_call = fz_call,
        fc_call = fc_call,
    );
    PLAN.with(|p| {
        *p.borrow_mut() = Some(Plan {
            nbits,
            cold,
            cx_cold,
            cx_sets: xs_sets.to_vec(),
            var_bit,
            arr_vars,
            nobit,
            bit_names,
            wide,
        })
    });
    t
}

/// Are the hot-cluster twins on (the hot bits of `xb` are then only a superset in tier S)?
pub(crate) fn hot_twins() -> bool {
    hot_on()
}

/// Is tier S generated and is variable `v` cold there? (`CARC_XB_CHECK` verifies only the cold bits exactly while tier S runs.)
pub(crate) fn var_is_cold(v: usize) -> bool {
    PLAN.with(|p| {
        p.borrow().as_ref().is_some_and(|pl| {
            pl.var_bit
                .get(&(v as u32))
                .is_some_and(|b| (pl.cold[b >> 6] >> (b & 63)) & 1 != 0)
        })
    })
}

/// The first line of `xflip`'s body: a cold bit that turns on in tier S asks for the switch to tier G.
pub(crate) fn xflip_hook() -> &'static str {
    if std::env::var_os("CARC_TIER_DUMP").is_some() && on() {
        // lane v10-div: `CARC_XTRACE=<bit>` (run time) prints every flip of that bitmap bit with the static evaluation index
        let base = if hot_on() {
            "    if s.tier_s {\n        if (TXC[b >> 6] >> (b & 63)) & 1 != 0 {\n            if on {\n                s.tdb[b & 0x1ffff] += 1;\n            }\n            let t = on || (s.nb[b >> 3] >> (b & 7)) & 1 != 0;\n            tt_set(&mut s.ttb, &mut s.tdc[..], &mut s.tdk[..], &mut s.tdc0, b, t);\n        } else if !on {\n            return;\n        }\n    }\n"
        } else {
            "    if s.tier_s && (TXC[b >> 6] >> (b & 63)) & 1 != 0 {\n        if on {\n            s.tdb[b & 0x1ffff] += 1;\n        }\n        let t = on || (s.nb[b >> 3] >> (b & 7)) & 1 != 0;\n        tt_set(&mut s.ttb, &mut s.tdc[..], &mut s.tdk[..], &mut s.tdc0, b, t);\n    }\n"
        };
        return Box::leak(format!("    xtrace(s, b, on);\n{base}").into_boxed_str());
    }
    if on() && hot_on() && mix_on() {
        // a hot bit that some dual cluster reads is exact in tier S (not in `TPIN`): its clear is not ignored
        "    if s.tier_s {\n        if (TXC[b >> 6] >> (b & 63)) & 1 != 0 {\n            if on {\n                s.tdb[b & 0x1ffff] += 1;\n            }\n            let t = on || (s.nb[b >> 3] >> (b & 7)) & 1 != 0;\n            tt_set(&mut s.ttb, &mut s.tdc[..], &mut s.tdk[..], &mut s.tdc0, b, t);\n        } else if !on && (TPIN[b >> 6] >> (b & 63)) & 1 != 0 {\n            // a pinned hot bit stays set while tier S runs\n            return;\n        }\n    }\n"
    } else if on() && hot_on() {
        "    if s.tier_s {\n        if (TXC[b >> 6] >> (b & 63)) & 1 != 0 {\n            if on {\n                s.tdb[b & 0x1ffff] += 1;\n            }\n            let t = on || (s.nb[b >> 3] >> (b & 7)) & 1 != 0;\n            tt_set(&mut s.ttb, &mut s.tdc[..], &mut s.tdk[..], &mut s.tdc0, b, t);\n        } else if !on {\n            // a hot bit stays set while tier S runs\n            return;\n        }\n    }\n"
    } else if on() {
        "    if s.tier_s && (TXC[b >> 6] >> (b & 63)) & 1 != 0 {\n        if on {\n            s.tdb[b & 0x1ffff] += 1;\n        }\n        let t = on || (s.nb[b >> 3] >> (b & 7)) & 1 != 0;\n        tt_set(&mut s.ttb, &mut s.tdc[..], &mut s.tdk[..], &mut s.tdc0, b, t);\n    }\n"
    } else {
        ""
    }
}

/// `xb_check` also verifies the taint state of tier S.
pub(crate) fn verify_call() -> &'static str {
    if on() {
        "    tier_verify(s, what);\n"
    } else {
        ""
    }
}

/// `(field lines, init lines)` of the state struct for the tier state.
pub(crate) fn state_fields() -> (String, String) {
    if !active() || !crate::fast::xb_present() || !crate::fast::xcount_on() {
        return (String::new(), String::new());
    }
    (
        "    pub tier_s: bool,\n    pub tdc0: u32,\n    pub tdn: u64,\n    pub tdm: u64,\n    pub tdk: [u64; 128],\n    pub tdc: Vec<u32>,\n    pub ttb: Vec<u64>,\n    pub tcnt: u32,\n    pub tnext: u32,\n    pub tsw: [u64; 4],\n    pub tst: [u64; 2],\n    pub tts: [u64; 2],\n    pub tlast: u64,\n    pub tfz: u64,\n    pub tdb: Vec<u32>,\n    pub tbase: u32,\n    pub tmax: u32,\n    pub tentry: u32,\n"
            .to_string(),
        "            tier_s: false,\n            tdc0: 0,\n            tdn: 0,\n            tdm: 0,\n            tdk: [0u64; 128],\n            tdc: Vec::new(),\n            ttb: Vec::new(),\n            tcnt: 0,\n            tnext: 16,\n            tsw: [0u64; 4],\n            tst: [0u64; 2],\n            tts: [0u64; 2],\n            tlast: 0,\n            tfz: 0,\n            tdb: vec![0u32; 1 << 17],\n            tbase: 16,\n            tmax: 4096,\n            tentry: 256,\n"
            .to_string(),
    )
}

// ---------------------------------------------------------------------------------------------------------------
// the text pass

/// What [`rewrite`] did.
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stats {
    pub(crate) clusters: usize,
    pub(crate) cluster_twins: usize,
    pub(crate) hot_clusters: usize,
    pub(crate) callee_twins: usize,
    pub(crate) walk_twins: usize,
    pub(crate) arm_twins: usize,
    pub(crate) guards_folded: usize,
    pub(crate) hot: crate::tiers_hot::HotStats,
    /// Lane v10-nba: commit twins (`ccm<w>_t`), the folded shadow-initialisation section, checked `nb_put` sites.
    pub(crate) nba_ccm_twins: usize,
    pub(crate) nba_init: bool,
    pub(crate) nbp_sites: usize,
    /// Lane v10-carm: unit blocks of the clocked arm twins moved into functions.
    pub(crate) carm_blocks: usize,
    /// Lane v10-arms2: cold arm twins inlined into their `crun<w>_t`.
    pub(crate) arm_inlined: usize,
    /// Lane v10-local: the dispatch ids made, the (bit, id) dependency pairs.
    pub(crate) dep_ids: usize,
    pub(crate) dep_pairs: usize,
}

/// The exact straight-sequence hot-cluster twins of `tiers_hot.rs` are on (`CARC_TIER_HOT=twin`; off by default: measured on
/// Vortex saxpy -6.6 % instructions and no cycle gain, BlackParrot cmark +9 % instructions, `docs/spikes/v10-tiers2.md`).
/// Off, tier S is the model of v10-tiers (hot clusters run tier G's dual path, the hot bits of `xb` stay exact).
fn hot_on() -> bool {
    match std::env::var("CARC_TIER_HOT").ok().as_deref() {
        Some(v) => v == "twin" || v == "mix",
        // Lane v10-hotsel: the form the training run chose (`choose_hot_form`); without a choice the dual form (docs/spikes/v10-m4.md:
        // the twin form wins where the inputs of hot clusters are mostly X and loses where they are mostly clean)
        None => HOT_CHOICE.with(|c| c.get()),
    }
}

thread_local! {
    /// The hot form chosen for the design being generated (`prepare`): true = the straight-sequence twins.
    static HOT_CHOICE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The run share (percent) of the guarded slow branch among the runs of the hot clusters from which the twin form is chosen
/// (`CARC_TIER_HOTSEL=<pct>` overrides it (and asks `CARC_TIERS=1` to choose too), `100` = twin only when every hot run is slow, `0` = always).
const HOTSEL_PCT: u64 = 80;

/// What the chooser decided, for the log and the tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HotChoice {
    /// clusters with a slow run in the recording ("hot" clusters)
    pub(crate) hot_clusters: usize,
    /// runs of those clusters on the X-free branch / on the guarded slow branch
    pub(crate) fast: u64,
    pub(crate) slow: u64,
    pub(crate) twin: bool,
}

/// Lane v10-hotsel: choose the hot form from the per-cluster run counts of the training run (`(fast, slow)` per cluster). The twin
/// form replaces a hot cluster's dual path by one straight plane sequence: it wins when most runs of hot clusters have unknown inputs
/// (the slow branch runs anyway), and loses when most are X-free (the dual path's fast branch is far cheaper than plane code).
/// `None` when the recording has no counts.
pub(crate) fn choose_hot_form(
    counts: &std::collections::BTreeMap<usize, (u64, u64)>,
    pct: u64,
) -> Option<HotChoice> {
    let hot: Vec<&(u64, u64)> = counts.values().filter(|c| c.1 > 0).collect();
    if counts.is_empty() {
        return None;
    }
    let fast: u64 = hot.iter().map(|c| c.0).sum();
    let slow: u64 = hot.iter().map(|c| c.1).sum();
    // slow / (slow + fast) >= pct / 100, in integers
    let twin =
        !hot.is_empty() && u128::from(slow) * 100 >= u128::from(pct) * u128::from(slow + fast);
    Some(HotChoice {
        hot_clusters: hot.len(),
        fast,
        slow,
        twin,
    })
}

/// `prepare`: pick the hot form of this generation (an explicit `CARC_TIER_HOT` wins, in `hot_on`).
fn decide_hot_form() {
    let knob = std::env::var("CARC_TIER_HOTSEL")
        .ok()
        .and_then(|v| v.parse::<u64>().ok());
    let pct = knob.unwrap_or(HOTSEL_PCT);
    // the self-profile flow (`CARC_TIERS=auto`) chooses; `CARC_TIERS=1` chooses only when `CARC_TIER_HOTSEL` names a threshold
    let ch = if tiers_auto_mode().is_some() || knob.is_some() {
        choose_hot_form(&crate::xres::cluster_counts(), pct)
    } else {
        None
    };
    HOT_CHOICE.with(|c| c.set(ch.is_some_and(|c| c.twin)));
    if std::env::var_os("CARC_NATIVE_LOG").is_some() || std::env::var_os("CARC_TIER_LOG").is_some()
    {
        match ch {
            Some(c) => eprintln!(
                "carc-native: CARC_TIERS hot form: {} ({} hot clusters, runs {} X-free / {} slow in the training window, threshold {pct} % slow)",
                if c.twin { "twin" } else { "dual" },
                c.hot_clusters,
                c.fast,
                c.slow
            ),
            None => eprintln!(
                "carc-native: CARC_TIERS hot form: dual (no per-cluster counts in the recording)"
            ),
        }
    }
}

/// Lane v10-formsel: the self-profile flow with the twin form asked for (`CARC_TIERS=auto CARC_TIER_HOT=twin`): its defaults are the
/// read-back fix and the per-unit guards (`tiers_fine` mode 4, `CARC_UNIT_GUARD=90`), docs/spikes/v10-formsel.md.
pub(crate) fn auto_twin() -> bool {
    tiers_auto_mode().is_some()
        && std::env::var("CARC_TIER_HOT").is_ok_and(|v| v == "twin" || v == "mix")
}

/// Lane v10-mixform: the mixed form (`CARC_TIER_HOT=mix`): a hot cluster is a straight twin when its recorded runs were mostly slow, and keeps
/// tier G's dual path (cheap fast branch) otherwise; the hot bits of `xb` that a dual cluster reads stay exact in tier S
/// (`tiers_hot::set_exact`), the others are always set as in the twin form.
pub(crate) fn mix_on() -> bool {
    std::env::var("CARC_TIER_HOT").is_ok_and(|v| v == "mix")
}

/// `CARC_TIER_ARM=0` turns the hot clocked-arm twins off (A/B measurements).
fn arm_off() -> bool {
    std::env::var("CARC_TIER_ARM").is_ok_and(|v| v == "0")
        || (mix_on() && std::env::var("CARC_TIER_MIXARM").is_ok_and(|v| v == "0"))
}

/// Lane v10-arms2: a COLD `cra<w>_<b>` twin of at most this many source bytes (after the constants folded its dead branches) is
/// `#[inline(always)]` into the `crun<w>_t` arm that calls it, as the two-state build has its arms inline (no call, no prologue/spill,
/// one snapshot/compare scope, and the PGO layout keeps the arm next to its dispatch). `CARC_TIER_ARMINL=<bytes>` sets the per-arm budget
/// (8192 admits every outlined cold arm of EH2, largest twin 4.6 KB: the generator outlines an arm above 4096 bytes of unfolded text), `0` = off.
/// Lane v10-arm2s: ON by default (8192). It was off in v10-arms2 (EH2 dhry_mt 34.80 -> 34.77 G with the 525-byte per-unit-marks arms); with the
/// merged cold arms of `tiers_cold.rs` (306 bytes for four flops) it is -0.6 % instructions and -1 % cycles more on EH2 (`docs/spikes/v10-arm2s.md`).
fn arm_inline_budget() -> usize {
    std::env::var("CARC_TIER_ARMINL")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(8192)
}

/// `CARC_TIER_ARMINL_CRUN=<bytes>`: the arms of one `crun<w>_t` are inlined only while their twins add up to at most this many source bytes
/// (default 600 000: 64 arms of the per-arm budget is 524 288; a function of a megabyte or more puts its whole crate on opt-level 0, `crates::HUGE_FN_BYTES`).
fn arm_inline_crun_cap() -> usize {
    std::env::var("CARC_TIER_ARMINL_CRUN")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(600_000)
}

/// The names `cra<w>_<b>_t` called in `text`.
fn cra_t_calls(text: &str) -> Vec<String> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i + 3 < b.len() {
        if b[i] == b'c' && text[i..].starts_with("cra") && (i == 0 || !is_ident(b[i - 1])) {
            let mut j = i;
            while j < b.len() && is_ident(b[j]) {
                j += 1;
            }
            let nm = &text[i..j];
            if let Some(base) = nm.strip_suffix("_t")
                && is_cra(base)
            {
                out.push(nm.to_string());
            }
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

/// EXPERIMENT: `cra<w>_<b>` without `s.cm[w] |= ch & (1 << b);` (the arm marking itself when an output changed).
fn drop_self_wake(body: &str, nm: &str) -> String {
    let Some((w, b)) = nm
        .strip_prefix("cra")
        .and_then(|r| r.split_once('_'))
        .and_then(|(w, b)| Some((w.parse::<usize>().ok()?, b.parse::<u32>().ok()?)))
    else {
        return body.to_string();
    };
    body.replace(&format!("s.cm[{w}] |= ch & {:#x}u64;", 1u64 << b), "")
}

/// `body` (an out-of-line arm twin) with `#[inline(never)]` turned into `#[inline(always)]`.
fn inline_arm(body: &str) -> String {
    body.replacen("#[inline(never)]", "#[inline(always)]", 1)
}

/// `CARC_TIER_NBA=0` turns the value-only NBA of cold targets off (A/B measurements; lane v10-nba).
fn nba_off() -> bool {
    std::env::var("CARC_TIER_NBA").is_ok_and(|v| v == "0")
}

/// One-line summary for the log.
/// Lane v10-arm2s: the cold arm twins built from the generator's merged form.
static COLD2S: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static COLD2S_GEN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub(crate) fn describe(st: &Stats) -> String {
    format!(
        "{} cluster twins of {} clusters ({} hot: slow sequence only), {} callee twins, {} dirty-walk twins, {} clocked-run twins, {} guards folded",
        st.cluster_twins,
        st.clusters,
        st.hot_clusters,
        st.callee_twins,
        st.walk_twins,
        st.arm_twins,
        st.guards_folded
    ) + &format!(
        "; hot twins {} ({} direct, {} word-guard, {} gave up): {} plane units, {} fast units, {} cold vars real, {} checked stores, {} xbp dropped",
        st.hot.twins,
        st.hot.direct_twins,
        st.hot.word_twins,
        st.hot.gave_up,
        st.hot.plane_units,
        st.hot.fast_units,
        st.hot.wc_vars,
        st.hot.checked_stores,
        st.hot.dropped_xbp
    ) + &format!(
        "; plane because: no fast body {}, reads hot {}, array {}, reads WC only {}; plane units writing a hot var {}",
        st.hot.why_nofast, st.hot.why_hot, st.hot.why_arr, st.hot.why_wc, st.hot.plane_writes_hot
    ) + &format!(
        "; unit guards (CARC_UNIT_GUARD) {} (gated but plain: {:?}) of {} unit records, eligible units by recorded X-free share (none, 0-9 %, .., 100 %) {:?}",
        st.hot.unit_guards,
        st.hot.unit_guard_fail,
        crate::xres::unit_record_count(),
        st.hot.unit_hist
    ) + &format!(
        "; NBA: {} commit twins, shadow init folded {}, {} checked nb_put sites",
        st.nba_ccm_twins, st.nba_init, st.nbp_sites
    ) + &format!("; {} arm unit blocks outlined", st.carm_blocks)
        + &format!("; {} cold arm twins inlined into crun", st.arm_inlined)
        + &format!(
            "; local demotion: {} dispatch ids, {} (bit, id) dependencies",
            st.dep_ids, st.dep_pairs
        )
        + &format!(
            "; {} cold arm twins in the merged two-state form of {} generated ({} self-wakes left out)",
            COLD2S.load(std::sync::atomic::Ordering::Relaxed),
            COLD2S_GEN.load(std::sync::atomic::Ordering::Relaxed),
            crate::tiers_cold::SELF_DROPPED.load(std::sync::atomic::Ordering::Relaxed)
        )
        + &format!("; {}", crate::tiers_arm::describe())
        + &format!("; not twinned: [{}]", crate::tiers_hot::why_line())
}

pub(crate) fn is_ident(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// The position just after the delimiter closing the one at `open` (`(`, `{`, `[`).
pub(crate) fn close_of(b: &[u8], open: usize) -> Option<usize> {
    let (o, c) = match b[open] {
        b'(' => (b'(', b')'),
        b'{' => (b'{', b'}'),
        b'[' => (b'[', b']'),
        _ => return None,
    };
    let mut depth = 0usize;
    for (k, &x) in b.iter().enumerate().skip(open) {
        if x == o {
            depth += 1;
        } else if x == c {
            depth -= 1;
            if depth == 0 {
                return Some(k + 1);
            }
        }
    }
    None
}

/// Replace every `<prefix><digits><close>` of `src` by `f(digits)` when it returns `Some`.
fn subst_numbered(
    src: &str,
    prefix: &str,
    close: &str,
    f: &dyn Fn(usize) -> Option<&'static str>,
) -> String {
    let mut out = String::with_capacity(src.len());
    let mut rest = src;
    while let Some(i) = rest.find(prefix) {
        let after = &rest[i + prefix.len()..];
        let d = after.bytes().take_while(u8::is_ascii_digit).count();
        let boundary = i == 0 || !is_ident(rest.as_bytes()[i - 1]);
        let n: Option<usize> = after[..d].parse().ok();
        if d > 0 && after[d..].starts_with(close) && boundary {
            let tail = &after[d + close.len()..];
            // not a store target (`s.xb[3] ^= ..`, `s.cx[1] = ..`)
            let t = tail.trim_start();
            let store = (t.starts_with('=') && !t.starts_with("=="))
                || t.starts_with("|=")
                || t.starts_with("&=")
                || t.starts_with("^=")
                || t.starts_with("+=")
                || t.starts_with("-=");
            if let (Some(n), false) = (n, store)
                && let Some(w) = f(n)
            {
                out.push_str(&rest[..i]);
                out.push_str(w);
                rest = tail;
                continue;
            }
        }
        out.push_str(&rest[..i + prefix.len()]);
        rest = after;
    }
    out.push_str(rest);
    out
}

impl Plan {
    fn word8_cold(&self, w: usize) -> bool {
        // byte `w` of the bitmap: bits 8w..8w+8. Bits past the bitmap never turn on.
        (0..8).all(|i| {
            let b = w * 8 + i;
            b >= self.nbits || (self.cold[b >> 6] >> (b & 63)) & 1 != 0 || !self.named(b)
        })
    }
    fn word64_cold(&self, w: usize) -> bool {
        (0..64).all(|i| {
            let b = w * 64 + i;
            b >= self.nbits || (self.cold[b >> 6] >> (b & 63)) & 1 != 0 || !self.named(b)
        })
    }
    fn bit_cold(&self, b: usize) -> bool {
        b >= self.nbits || (self.cold[b >> 6] >> (b & 63)) & 1 != 0 || !self.named(b)
    }
    /// Does bit `b` name a variable? (a bit that does not never turns on)
    fn named(&self, b: usize) -> bool {
        // (the NAMED set is built from the generator's lists at rewrite time and misses variables of some crates: 10838 of Vortex, a hot
        // bit that the constants then took for cold; `bit_names` is the plan's own, `CARC_TIER_NBA=0` keeps the old set for A/B)
        NAMED.with(|n| n.borrow().contains(&b)) || (!nba_off() && self.bit_names.contains(&b))
    }
}

thread_local! {
    static NAMED: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
}

fn set_named() {
    let s: HashSet<usize> = crate::fast::qsplit_vars()
        .iter()
        .map(|(v, _)| *v)
        .chain(crate::fast::qarr_vars().iter().map(|(v, ..)| *v))
        .filter_map(crate::fast::xbit)
        .collect();
    NAMED.with(|n| *n.borrow_mut() = s);
}

/// The guards of cold bits as constants (see the module doc).
fn subst(t: &str, p: &Plan) -> String {
    let t = subst_numbered(t, "s.xb[", "]", &|w| {
        p.word8_cold(w).then(|| {
            p.rec_word8(w);
            "0u8"
        })
    });
    let t = subst_numbered(&t, "carcilator_rt::native::quad::xbw(&s.xb, ", ")", &|w| {
        p.word64_cold(w).then(|| {
            p.rec_word64(w);
            "0u64"
        })
    });
    let t = subst_numbered(&t, "s.cx[", "]", &|k| {
        p.cx_cold.get(k).copied().unwrap_or(false).then(|| {
            p.rec_cx(k);
            "0u8"
        })
    });
    // `xbc(s, B)` of a cold bit: its bit is clear (tier S invariant), so it flips nothing and says no
    subst_numbered(&t, "xbc(s, ", ")", &|b| {
        p.bit_cold(b).then(|| {
            rec_bits(p, std::iter::once(b));
            "false"
        })
    })
}

/// Lane v10-nba: the shadow-X bitmap `nb` of cold bits as constants. Exact while the invariant holds: in tier S every `nb`
/// bit of a cold variable is clear (`tier_try` requires it, and every `nb_put` of a cold bit that could set it is the checked
/// `nbp`, which raises the deopt flag), so the walkers that test it run tier G's text for the rest of the pass.
fn subst_nb(t: &str, p: &Plan) -> String {
    let t = subst_numbered(t, "s.nb[", "]", &|w| {
        p.word8_cold(w).then(|| {
            p.rec_word8(w);
            "0u8"
        })
    });
    subst_numbered(&t, "carcilator_rt::native::quad::xbw(&s.nb, ", ")", &|w| {
        p.word64_cold(w).then(|| {
            p.rec_word64(w);
            "0u64"
        })
    })
}

impl Plan {
    /// The hot bits of byte `w` of the bitmap (a bit that names a variable and is not cold).
    fn hot_mask8(&self, w: usize) -> u64 {
        (0..8).fold(0u64, |m, i| m | (u64::from(!self.bit_cold(w * 8 + i)) << i))
    }
    fn hot_mask64(&self, k: usize) -> u64 {
        (0..64).fold(0u64, |m, i| {
            m | (u64::from(!self.bit_cold(k * 64 + i)) << i)
        })
    }
}

/// The literal `0x<hex>[u8|u64..]` at the start of `s` (after blanks): (value, bytes consumed).
fn hex_lit(s: &str) -> Option<(u64, usize)> {
    let t = s.trim_start();
    let lead = s.len() - t.len();
    let r = t.strip_prefix("0x")?;
    let d = r.bytes().take_while(u8::is_ascii_hexdigit).count();
    if d == 0 {
        return None;
    }
    let v = u64::from_str_radix(&r[..d], 16).ok()?;
    let suf = r[d..]
        .bytes()
        .take_while(|c| c.is_ascii_alphanumeric())
        .count();
    Some((v, lead + 2 + d + suf))
}

/// Reads of the bitmaps masked by bits that are all cold (`(s.nb[W] | s.xb[W]) & M`, `s.xb[W] & M`, `xbw(&s.nb, K) & M`) are
/// zero in tier S whatever else the byte holds: the shadow-X and X-present bits of cold variables are clear.
fn mask_fold(t: &str, p: &Plan) -> String {
    const XBW: &str = "carcilator_rt::native::quad::xbw(&s.";
    let b = t.as_bytes();
    let mut out = String::with_capacity(t.len());
    let mut pos = 0usize;
    let mut i = 0usize;
    while i < b.len() {
        // candidate starts: `(s.nb[`, `(s.xb[`, `s.nb[`, `s.xb[`, `xbw(&s.nb, `, `xbw(&s.xb, `
        let rest = &t[i..];
        let at = i == 0 || !is_ident(b[i - 1]);
        let mut hit: Option<(usize, u64, bool, usize)> = None; // (end of the read, hot mask, wide, word)
        if at && (rest.starts_with("(s.nb[") || rest.starts_with("(s.xb[")) {
            let d = rest[6..].bytes().take_while(u8::is_ascii_digit).count();
            if d > 0
                && let Ok(w) = rest[6..6 + d].parse::<usize>()
            {
                let g = format!("(s.nb[{w}] | s.xb[{w}])");
                let g2 = format!("(s.xb[{w}] | s.nb[{w}])");
                if rest.starts_with(&g) || rest.starts_with(&g2) {
                    hit = Some((i + g.len(), p.hot_mask8(w), false, w));
                }
            }
        }
        if hit.is_none() && at && (rest.starts_with("s.nb[") || rest.starts_with("s.xb[")) {
            let d = rest[5..].bytes().take_while(u8::is_ascii_digit).count();
            if d > 0
                && rest[5 + d..].starts_with(']')
                && let Ok(w) = rest[5..5 + d].parse::<usize>()
            {
                hit = Some((i + 5 + d + 1, p.hot_mask8(w), false, w));
            }
        }
        if hit.is_none()
            && at
            && rest.starts_with(XBW)
            && (rest[XBW.len()..].starts_with("nb, ") || rest[XBW.len()..].starts_with("xb, "))
        {
            let o = XBW.len() + 4;
            let d = rest[o..].bytes().take_while(u8::is_ascii_digit).count();
            if d > 0
                && rest[o + d..].starts_with(')')
                && let Ok(k) = rest[o..o + d].parse::<usize>()
            {
                hit = Some((i + o + d + 1, p.hot_mask64(k), true, k));
            }
        }
        let Some((end, hot, wide, word)) = hit else {
            i += 1;
            continue;
        };
        // ` & <hex>` follows, and nothing that binds tighter or is left-associative with `&` / `^` comes after
        let tail = &t[end..];
        let tt = tail.trim_start();
        let folded = (|| {
            let m = tt.strip_prefix('&')?;
            if m.starts_with('&') || m.starts_with('=') {
                return None;
            }
            let (v, used) = hex_lit(m)?;
            let after = m[used..].trim_start();
            if after.starts_with('&') || after.starts_with('^') || after.starts_with('.') {
                return None;
            }
            let prev = t[..i].trim_end().chars().next_back();
            if !matches!(prev, Some('(' | '|' | ',' | '{' | ';') | None) {
                return None;
            }
            (v & hot == 0).then_some(end + (tail.len() - tt.len()) + 1 + used)
        })();
        match folded {
            Some(e) => {
                if wide {
                    p.rec_word64(word);
                } else {
                    p.rec_word8(word);
                }
                out.push_str(&t[pos..i]);
                out.push_str(if wide { "0u64" } else { "0u8" });
                pos = e;
                i = e;
            }
            None => i = end,
        }
    }
    out.push_str(&t[pos..]);
    out
}

/// `| (xl(<constant false>) && ..)` removed (the unknown-plane compare of an NBA commit whose flags folded to clear).
fn drop_false_and(t: &str) -> String {
    const PAT: &str = "| (carcilator_rt::native::quad::xl(";
    let b = t.as_bytes();
    let mut out = String::with_capacity(t.len());
    let mut pos = 0usize;
    while let Some(i) = t[pos..].find(PAT).map(|x| pos + x) {
        let gopen = i + PAT.len() - 1;
        let outer = i + 2;
        let cut = (|| {
            let gend = close_of(b, gopen)?;
            if const_guard(&t[gopen + 1..gend - 1]) != Some(false) {
                return None;
            }
            if !t[gend..].trim_start().starts_with("&&") {
                return None;
            }
            close_of(b, outer)
        })();
        match cut {
            Some(end) => {
                out.push_str(&t[pos..i]);
                pos = end;
            }
            None => {
                out.push_str(&t[pos..i + PAT.len()]);
                pos = i + PAT.len();
            }
        }
    }
    out.push_str(&t[pos..]);
    out
}

/// The `nb` constants applied to a twin text that is otherwise final. Unless `force` (the commit and the shadow
/// initialisation, whose `nb_put` sit behind the very guards that fold), a text that still sets an `nb` bit keeps its real tests
/// (a store of the bit in the middle of the function would make the constant wrong for the rest of it).
fn nb_fold(t: &str, p: &Plan, force: bool, n: &mut usize) -> String {
    if nba_off() || (!force && t.contains("nb_put(")) {
        return t.to_string();
    }
    let u = subst_nb(&mask_fold(t, p), p);
    if u == t {
        return u;
    }
    fold(&drop_false_and(&u), n)
}

/// Every `nb_put(&mut s.nb, B, nz)` of a cold bit `B` becomes the checked `nbp`: setting the shadow-X bit of a cold target makes
/// the NBA state of tier S's constants wrong, so it raises the deopt flag (`tdeopt`; the walkers finish the pass in tier G).
fn check_nb_put(src: &str, p: &Plan, count: &mut usize) -> String {
    const PAT: &str = "carcilator_rt::native::quad::nb_put(&mut s.nb, ";
    let mut out = String::with_capacity(src.len() + 1024);
    let mut pos = 0usize;
    while let Some(i) = src[pos..].find(PAT).map(|x| pos + x) {
        let after = &src[i + PAT.len()..];
        let d = after.bytes().take_while(u8::is_ascii_digit).count();
        let b: Option<usize> = after[..d].parse().ok();
        out.push_str(&src[pos..i]);
        if let Some(b) = b
            && after[d..].starts_with(", ")
            && p.bit_cold(b)
        {
            out.push_str("nbp(&mut s.nb, &s.xb, &mut s.ttb, &mut s.tdc[..], &mut s.tdk[..], &mut s.tdc0, s.tier_s, ");
            *count += 1;
        } else {
            out.push_str(PAT);
        }
        pos = i + PAT.len();
    }
    out.push_str(&src[pos..]);
    out
}

/// `CARC_TIER_NBX=0` keeps the unknown-plane copies of cold targets in the folded shadow initialisation (A/B; lane v10-carm).
fn nbx_off() -> bool {
    std::env::var("CARC_TIER_NBX").is_ok_and(|v| v == "0")
}

/// Lane v10-carm: in the shadow initialisation of tier S the statement pair `nx<N> = qx<N>; { let nz = nx<N> != 0; nb_put(B, nz); }`
/// of a COLD target is dropped. Exact under the invariants of tier S: `qx<N>` is zero (the variable is X-free), and `nx<N>` is zero
/// whenever its `nb` bit is clear (every store of `nx` is followed by `nb_put(.., nz)`, and `tier_try` requires the cold `nb` bits clear
/// on entry), so the pair stores 0 over 0 and clears a clear bit. A store that breaks it is a checked `nbp` (deopt) and the section is
/// only run by `tier_on`. The flag blocks that held many cold targets next to one hot one (21 of them on Vortex, 158 cold targets) ran
/// the pair for every target at every clock edge.
fn drop_cold_nx(t: &str, p: &Plan, n: &mut usize) -> String {
    if nba_off() || nbx_off() {
        return t.to_string();
    }
    const OPEN: &str = "{ let nz = ";
    const PUT: &str = "carcilator_rt::native::quad::nb_put(&mut s.nb, ";
    let mut out = String::with_capacity(t.len());
    let mut pos = 0usize;
    let mut from = 0usize;
    while let Some(i) = t[from..].find(OPEN).map(|x| from + x) {
        from = i + OPEN.len();
        let rest = &t[from..];
        // `<X> != 0; nb_put(&mut s.nb, <B>, nz); }`
        let Some(xe) = rest.find(" != 0; ") else {
            continue;
        };
        let x = &rest[..xe];
        if x.is_empty() || !x.contains(".nx") || x.contains(' ') || x.contains(';') {
            continue;
        }
        let after = &rest[xe + " != 0; ".len()..];
        let Some(a2) = after.strip_prefix(PUT) else {
            continue;
        };
        let d = a2.bytes().take_while(u8::is_ascii_digit).count();
        let Ok(b) = a2[..d].parse::<usize>() else {
            continue;
        };
        if !a2[d..].starts_with(", nz); }") || !p.bit_cold(b) {
            continue;
        }
        let end = from + xe + " != 0; ".len() + PUT.len() + d + ", nz); }".len();
        // the copy just before: `<X> = s.<..>.qx<N>; `
        let head = &t[pos..i];
        let Some(cs) = head.rfind(&format!("{x} = ")) else {
            continue;
        };
        let copy = &head[cs + x.len() + 3..];
        if !copy.starts_with("s.")
            || !copy.ends_with("; ")
            || copy[..copy.len() - 2].contains(';')
            || !copy.contains(".qx")
        {
            continue;
        }
        rec_bits(p, std::iter::once(b));
        out.push_str(&t[pos..pos + cs]);
        pos = end;
        // swallow one separating space
        if t[pos..].starts_with(' ') {
            pos += 1;
        }
        from = pos;
        *n += 1;
    }
    out.push_str(&t[pos..]);
    out
}

/// The shadow initialisation of `static_eval` (`if g<k> { nv = qv; if xl(flags) { nx = qx; .. } .. }` per clock group): tier S
/// runs the section with the flags of cold targets folded away.
fn nba_init_twin(
    src: &str,
    p: &Plan,
    folded: &mut usize,
    alloc: &mut dyn FnMut(BTreeSet<usize>) -> Dem,
) -> Option<String> {
    let h = src.find("fn static_eval(w: &mut World, k: &mut Kernel<World>) {")?;
    let a_pat = "        k.static_nba = true;\n";
    let a = h + src[h..].find(a_pat)? + a_pat.len();
    let e = a + src[a..].find("        if k.ctx.assert_changed() {")?;
    let sec = &src[a..e];
    // the section must be whole blocks: in the sparse evaluation form (NVDLA) the end marker lies after the loop the section is in,
    // so the section closes a brace it did not open and `if .. { section } else { section }` is not Rust (v11 analysis section 33)
    if !balanced(sec) {
        return None;
    }
    rec_push();
    let t = subst(sec, p);
    let t = fold(&t, folded);
    let t = nb_fold(&t, p, true, folded);
    let t = drop_cold_nx(&t, p, folded);
    let deps = rec_pop();
    if t == sec {
        return None;
    }
    let id = alloc(deps);
    let dc = dem_cond(id);
    Some(format!(
        "{}        if s.tier_s && !({dc}) {{\n{t}        }} else {{\n{}{sec}        }}\n{}",
        &src[..a],
        cnt_dem2(),
        &src[e..]
    ))
}

/// Do the braces of `t` (outside string and char literals) never close one they did not open, and end closed?
fn balanced(t: &str) -> bool {
    let b = t.as_bytes();
    let mut depth = 0i64;
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
            }
            b'\'' if b.get(i + 2) == Some(&b'\'') => i += 2,
            b'\'' if b.get(i + 1) == Some(&b'\\') => {
                i += 2;
                while i < b.len() && b[i] != b'\'' {
                    i += 1;
                }
            }
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
        i += 1;
    }
    depth == 0
}

// ---- a tiny evaluator for the guards that fold to constants --------------------------------------------------

struct Ev<'a> {
    b: &'a [u8],
    i: usize,
}

impl Ev<'_> {
    fn ws(&mut self) {
        while self.i < self.b.len() && self.b[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }
    fn eat(&mut self, s: &str) -> bool {
        self.ws();
        if self.b[self.i..].starts_with(s.as_bytes()) {
            self.i += s.len();
            true
        } else {
            false
        }
    }
    fn peek_is(&mut self, s: &str) -> bool {
        self.ws();
        self.b[self.i..].starts_with(s.as_bytes())
    }
    fn or(&mut self) -> Option<u64> {
        let mut v = self.and()?;
        loop {
            if self.peek_is("||") {
                self.eat("||");
                let r = self.and()?;
                v = u64::from(v != 0 || r != 0);
            } else {
                return Some(v);
            }
        }
    }
    fn and(&mut self) -> Option<u64> {
        let mut v = self.cmp()?;
        loop {
            if self.peek_is("&&") {
                self.eat("&&");
                let r = self.cmp()?;
                v = u64::from(v != 0 && r != 0);
            } else {
                return Some(v);
            }
        }
    }
    fn cmp(&mut self) -> Option<u64> {
        let v = self.bitor()?;
        if self.peek_is("!=") {
            self.eat("!=");
            let r = self.bitor()?;
            return Some(u64::from(v != r));
        }
        if self.peek_is("==") {
            self.eat("==");
            let r = self.bitor()?;
            return Some(u64::from(v == r));
        }
        Some(v)
    }
    fn bitor(&mut self) -> Option<u64> {
        let mut v = self.bitxor()?;
        loop {
            self.ws();
            if self.peek_is("|") && !self.peek_is("||") {
                self.eat("|");
                v |= self.bitxor()?;
            } else {
                return Some(v);
            }
        }
    }
    fn bitxor(&mut self) -> Option<u64> {
        let mut v = self.bitand()?;
        while self.peek_is("^") {
            self.eat("^");
            v ^= self.bitand()?;
        }
        Some(v)
    }
    fn bitand(&mut self) -> Option<u64> {
        let mut v = self.unary()?;
        loop {
            if self.peek_is("&") && !self.peek_is("&&") {
                self.eat("&");
                v &= self.unary()?;
            } else {
                return Some(v);
            }
        }
    }
    fn unary(&mut self) -> Option<u64> {
        if self.peek_is("!") && !self.peek_is("!=") {
            self.eat("!");
            let v = self.unary()?;
            return Some(u64::from(v == 0));
        }
        let mut v = self.atom()?;
        loop {
            if self.peek_is("as ") || self.peek_is("as(") {
                self.eat("as");
                self.ws();
                let s = self.i;
                while self.i < self.b.len() && is_ident(self.b[self.i]) {
                    self.i += 1;
                }
                let ty = std::str::from_utf8(&self.b[s..self.i]).ok()?;
                v = match ty {
                    "u8" | "i8" => v & 0xff,
                    "u16" | "i16" => v & 0xffff,
                    "u32" | "i32" => v & 0xffff_ffff,
                    "u64" | "usize" | "i64" | "isize" => v,
                    "bool" => return None,
                    _ => return None,
                };
            } else {
                return Some(v);
            }
        }
    }
    fn atom(&mut self) -> Option<u64> {
        self.ws();
        if self.i >= self.b.len() {
            return None;
        }
        let c = self.b[self.i];
        if c == b'(' {
            self.i += 1;
            let v = self.or()?;
            if !self.eat(")") {
                return None;
            }
            return Some(v);
        }
        if c.is_ascii_digit() {
            let s = self.i;
            let hex = self.b[self.i..].starts_with(b"0x");
            if hex {
                self.i += 2;
                while self.i < self.b.len()
                    && (self.b[self.i].is_ascii_hexdigit() || self.b[self.i] == b'_')
                {
                    // a type suffix starts with `u`/`i`, which is no hex digit
                    self.i += 1;
                }
            } else {
                while self.i < self.b.len()
                    && (self.b[self.i].is_ascii_digit() || self.b[self.i] == b'_')
                {
                    self.i += 1;
                }
            }
            let digits: String = std::str::from_utf8(&self.b[s..self.i])
                .ok()?
                .chars()
                .filter(|c| *c != '_')
                .collect();
            let v = if hex {
                u64::from_str_radix(&digits[2..], 16).ok()?
            } else {
                digits.parse::<u64>().ok()?
            };
            // type suffix
            let s2 = self.i;
            while self.i < self.b.len() && is_ident(self.b[self.i]) {
                self.i += 1;
            }
            let suf = std::str::from_utf8(&self.b[s2..self.i]).ok()?;
            return match suf {
                "" | "u64" | "usize" | "u128" | "i64" => Some(v),
                "u8" | "i8" => Some(v & 0xff),
                "u16" | "i16" => Some(v & 0xffff),
                "u32" | "i32" => Some(v & 0xffff_ffff),
                _ => None,
            };
        }
        for w in [
            "carcilator_rt::native::quad::xl(",
            "carcilator_rt::native::quad::xh(",
        ] {
            if self.b[self.i..].starts_with(w.as_bytes()) {
                self.i += w.len();
                let v = self.or()?;
                if !self.eat(")") {
                    return None;
                }
                return Some(v);
            }
        }
        for (w, v) in [("true", 1u64), ("false", 0u64)] {
            if self.b[self.i..].starts_with(w.as_bytes())
                && !self.b.get(self.i + w.len()).is_some_and(|c| is_ident(*c))
            {
                self.i += w.len();
                return Some(v);
            }
        }
        None
    }
}

/// The value of the guard expression `g` when it is a constant of the forms the substitution makes.
pub(crate) fn const_guard(g: &str) -> Option<bool> {
    let mut e = Ev {
        b: g.as_bytes(),
        i: 0,
    };
    let v = e.or()?;
    e.ws();
    (e.i == e.b.len()).then_some(v != 0)
}

/// `if carcilator_rt::native::quad::xl(G) { A } else { B }` whose `G` is a constant becomes the branch taken (recursively).
fn fold(t: &str, n: &mut usize) -> String {
    const PS: [&str; 2] = [
        "if carcilator_rt::native::quad::xl(",
        "if carcilator_rt::native::quad::xh(",
    ];
    let b = t.as_bytes();
    let mut out = String::with_capacity(t.len());
    let mut pos = 0usize;
    loop {
        let found = PS
            .iter()
            .filter_map(|p| t[pos..].find(p).map(|i| (pos + i, p.len())))
            .min();
        let Some((i, plen)) = found else {
            break;
        };
        let boundary = i == 0 || !is_ident(b[i - 1]);
        let gopen = i + plen - 1;
        let folded = (|| {
            if !boundary {
                return None;
            }
            let gend = close_of(b, gopen)?;
            let v = const_guard(&t[gopen + 1..gend - 1])?;
            let rest = &t[gend..];
            let a0 = gend + rest.find('{')?;
            if !t[gend..a0].trim().is_empty() {
                return None;
            }
            let a1 = close_of(b, a0)?;
            let tail = &t[a1..];
            let tt = tail.trim_start();
            if let Some(e) = tt.strip_prefix("else") {
                let e = e.trim_start();
                if !e.starts_with('{') {
                    return None; // `else if`
                }
                let off = a1 + (tail.len() - tt.len()) + 4;
                let b0 = off + t[off..].find('{')?;
                if !t[off..b0].trim().is_empty() {
                    return None;
                }
                let b1 = close_of(b, b0)?;
                Some(if v {
                    (a0, b1, &t[a0 + 1..a1 - 1])
                } else {
                    (a0, b1, &t[b0 + 1..b1 - 1])
                })
            } else if v {
                Some((a0, a1, &t[a0 + 1..a1 - 1]))
            } else {
                Some((a0, a1, ""))
            }
        })();
        match folded {
            Some((_a0, end, inner)) => {
                out.push_str(&t[pos..i]);
                out.push_str("{ ");
                out.push_str(&fold(inner, n));
                out.push_str(" }");
                *n += 1;
                pos = end;
            }
            None => {
                out.push_str(&t[pos..i + 2]);
                pos = i + 2;
            }
        }
    }
    out.push_str(&t[pos..]);
    out
}

/// Can the text make an unknown bit (a four-state body, a slow sequence, a bail, a store of an unknown plane)? A twin that
/// can may not use the cold constants: once an X is made into a cold variable in the middle of the function the constants
/// (and the compare that sees no unknown plane) are wrong for the rest of it. Such a function stays tier G's text.
fn can_x(t: &str) -> bool {
    if t.contains("bail") || t.contains("xbp(") || t.contains("xflip(") {
        return true;
    }
    let b = t.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if (b[i].is_ascii_alphabetic() || b[i] == b'_') && (i == 0 || !is_ident(b[i - 1])) {
            let s = i;
            while i < b.len() && is_ident(b[i]) {
                i += 1;
            }
            if i < b.len() && b[i] == b'(' {
                let n = &t[s..i];
                if n.ends_with("_s")
                    || n.ends_with("_qn")
                    || n.ends_with("_qx")
                    || n.ends_with("_qc")
                    || n.ends_with("_q")
                    || n.starts_with("shs")
                    || (n.starts_with("dc") && n.ends_with("_x"))
                {
                    return true;
                }
            }
            continue;
        }
        i += 1;
    }
    false
}

/// A cluster whose guard is still live after the substitution reads or writes a hot variable: it keeps its slow sequence
/// only (the four-state path runs for every input, known or not, exactly: it tests per unit what it needs). This is the one
/// function per hot cluster that a lighter plane body replaces (`CARC_TIER_HOT=slow`; the default keeps the guarded dual form).
fn slow_only(t: &str, n: &mut usize) -> String {
    // measured: the slow-only form is 14 % slower than the dual form on Vortex saxpy while the plane bodies keep `xb` exact
    // (`docs/spikes/v10-tiers.md`): opt-in with `CARC_TIER_HOT=slow`
    if !std::env::var("CARC_TIER_HOT").is_ok_and(|v| v == "slow") {
        return t.to_string();
    }
    slow_only_forced(t, n)
}

/// [`slow_only`] without the knob.
pub(crate) fn slow_only_forced(t: &str, n: &mut usize) -> String {
    const PS: [&str; 2] = [
        "if carcilator_rt::native::quad::xl(",
        "if carcilator_rt::native::quad::xh(",
    ];
    let b = t.as_bytes();
    let Some((i, plen)) = PS
        .iter()
        .filter_map(|p| t.find(p).map(|i| (i, p.len())))
        .min()
    else {
        return t.to_string();
    };
    let gopen = i + plen - 1;
    let Some(gend) = close_of(b, gopen) else {
        return t.to_string();
    };
    let g = &t[gopen + 1..gend - 1];
    // the cluster guard tests its counters of set bitmap bits
    if !g.contains("s.cx[") {
        return t.to_string();
    }
    let ok = (|| {
        let a0 = gend + t[gend..].find('{')?;
        if !t[gend..a0].trim().is_empty() {
            return None;
        }
        let a1 = close_of(b, a0)?;
        let tail = &t[a1..];
        let tt = tail.trim_start();
        let e = tt.strip_prefix("else")?;
        let off = a1 + (tail.len() - tt.len()) + 4;
        let b0 = off + t[off..].find('{')?;
        if !e.trim_start().starts_with('{') || !t[off..b0].trim().is_empty() {
            return None;
        }
        let b1 = close_of(b, b0)?;
        Some((a0, a1, b1))
    })();
    let Some((a0, a1, b1)) = ok else {
        return t.to_string();
    };
    *n += 1;
    format!("{}{{ {} }}{}", &t[..i], &t[a0 + 1..a1 - 1], &t[b1..])
}

/// One function item of the source: attribute lines + head + body.
pub(crate) struct Item {
    /// Byte offset of the first attribute line (or of the head).
    pub(crate) start: usize,
    /// Byte offset just after the closing brace of the body.
    pub(crate) end: usize,
    pub(crate) name: String,
}

fn fn_name(line: &str) -> Option<&str> {
    let l = line
        .strip_prefix("pub(crate) ")
        .or_else(|| line.strip_prefix("pub "))
        .unwrap_or(line);
    let r = l.strip_prefix("fn ")?;
    let e = r.bytes().take_while(|&c| is_ident(c)).count();
    (e > 0 && r[e..].starts_with('(')).then_some(&r[..e])
}

/// The function items whose name `keep` accepts, in source order.
fn items(src: &str, keep: &dyn Fn(&str) -> bool) -> Vec<Item> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut off = 0usize;
    let mut attr_start: Option<usize> = None;
    for line in src.split_inclusive('\n') {
        let l = line.trim_end_matches('\n');
        if l.starts_with("#[") {
            if attr_start.is_none() {
                attr_start = Some(off);
            }
        } else {
            if let Some(nm) = fn_name(l)
                && keep(nm)
            {
                // the head's `{`: the first one after the parameter list's closing parenthesis
                let p = off + l.find('(').unwrap_or(0);
                if let Some(pe) = close_of(b, p)
                    && let Some(o) = src[pe..].find('{')
                    && let Some(end) = close_of(b, pe + o)
                {
                    out.push(Item {
                        start: attr_start.unwrap_or(off),
                        end,
                        name: nm.to_string(),
                    });
                }
            }
            attr_start = None;
        }
        off += line.len();
    }
    out
}

fn num_of(name: &str, prefix: &str) -> Option<usize> {
    let r = name.strip_prefix(prefix)?;
    (!r.is_empty() && r.bytes().all(|c| c.is_ascii_digit())).then(|| r.parse().ok())?
}

/// `cra<w>_<b>`: the out-of-line clocked arm of bit `b` of word `w` (the generator's name; `cra<n>` alone was never emitted).
fn is_cra(name: &str) -> bool {
    name.strip_prefix("cra")
        .and_then(|r| r.split_once('_'))
        .is_some_and(|(a, b)| {
            !a.is_empty()
                && !b.is_empty()
                && a.bytes().all(|c| c.is_ascii_digit())
                && b.bytes().all(|c| c.is_ascii_digit())
        })
}

/// Names a cluster/arm twin may call whose twins are cold too (the fast bodies and the out-of-line arms).
fn is_callee(name: &str) -> bool {
    num_of(name, "cra").is_some()
        || is_cra(name)
        || num_of(name, "fast").is_some()
        || name
            .strip_prefix('u')
            .and_then(|r| r.strip_suffix("_f"))
            .is_some_and(|r| {
                let mut it = r.splitn(2, '_');
                matches!((it.next(), it.next()), (Some(a), Some(b)) if !a.is_empty() && !b.is_empty() && a.bytes().all(|c| c.is_ascii_digit()) && b.bytes().all(|c| c.is_ascii_digit()))
            })
}

/// `name(` calls of `t` whose callee satisfies `is_callee`, as (start, end of the name).
fn calls(t: &str) -> Vec<(usize, usize)> {
    let b = t.as_bytes();
    let mut v = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if (b[i].is_ascii_alphabetic() || b[i] == b'_') && (i == 0 || !is_ident(b[i - 1])) {
            let s = i;
            while i < b.len() && is_ident(b[i]) {
                i += 1;
            }
            if i < b.len() && b[i] == b'(' && is_callee(&t[s..i]) {
                v.push((s, i));
            }
            continue;
        }
        i += 1;
    }
    v
}

pub(crate) fn rename_head(item: &str, from: &str, to: &str) -> String {
    // the first occurrence of `fn <from>(`
    let pat = format!("fn {from}(");
    match item.find(&pat) {
        Some(i) => format!("{}fn {to}({}", &item[..i], &item[i + pat.len()..]),
        None => item.to_string(),
    }
}

/// The twin pass over the finished source `src`.
pub(crate) fn rewrite(src: &str) -> (String, Stats) {
    let mut st = Stats::default();
    // lane v10-div (`CARC_TIER_DUMP=1`): every run of a plain cluster `dc<N>` calls `xtrace_call(s, 1000000 + N, true, 3)`, so
    // `CARC_XTRACE=<1000000 + N>` prints its static-evaluation indices
    let traced;
    let src = if std::env::var_os("CARC_TIER_DUMP").is_some() {
        let mut o = String::with_capacity(src.len() + (1 << 20));
        let mut rest = src;
        while let Some(i) = rest.find("fn dc") {
            let (a, b) = rest.split_at(i + 5);
            o.push_str(a);
            let nd = b.bytes().take_while(u8::is_ascii_digit).count();
            let tail = &b[nd..];
            let head = if nd > 0 && tail.starts_with("(s: &mut D") {
                tail.find("Kernel<World>) {")
                    .filter(|h| !tail[..*h].contains('\n'))
            } else {
                None
            };
            if let Some(h) = head {
                let n: usize = b[..nd].parse().unwrap_or(0);
                let cut = nd + h + "Kernel<World>) {".len();
                o.push_str(&b[..cut]);
                o.push_str(&format!(" xtrace_call(s, {}, true, 3);", 1_000_000 + n));
                rest = &b[cut..];
                continue;
            }
            rest = b;
        }
        o.push_str(rest);
        traced = o;
        traced.as_str()
    } else {
        src
    };
    let plan = PLAN.with(|p| p.borrow_mut().take());
    // lane v10-arm2s: the merged cold forms of the outlined clocked arms (`tiers_cold.rs`) leave the source here, whatever the plan
    let (cold_src, cold_arms) = match crate::tiers_cold::split(src) {
        Some((t, m)) => (Some(t), m),
        None => (None, HashMap::new()),
    };
    let src = cold_src.as_deref().unwrap_or(src);
    COLD2S_GEN.store(cold_arms.len(), std::sync::atomic::Ordering::Relaxed);
    let Some(plan) = plan else {
        return (src.to_string(), st);
    };
    set_named();
    INLINE_OK.with(|c| c.borrow_mut().clear());
    CALLEE_DEPS.with(|c| c.borrow_mut().clear());
    REC.with(|r| r.borrow_mut().clear());
    let its = items(src, &|nm| {
        num_of(nm, "dc").is_some()
            || num_of(nm, "dw").is_some()
            || num_of(nm, "crun").is_some()
            || num_of(nm, "ccm").is_some()
            || is_callee(nm)
            || (hot_on()
                && (crate::tiers_hot::is_unit_fn(nm)
                    || (nm.starts_with("dc") && nm.ends_with("_x"))))
    });
    let by_name: HashMap<&str, &Item> = its.iter().map(|i| (i.name.as_str(), i)).collect();
    // lane v10-local: the dispatch entities (clusters keep their number)
    let mut deps_tab = Deps::new(
        its.iter()
            .filter_map(|i| num_of(&i.name, "dc"))
            .max()
            .unwrap_or(0),
    );
    let text = |it: &Item| &src[it.start..it.end];
    let fuzz = fuzz_seed().is_some();

    // twin of a callee (memoised): Some(twin name) when its text changes
    let mut callee_twin: HashMap<String, Option<String>> = HashMap::new();
    let mut twin_text: Vec<String> = Vec::new();
    let mut folded = 0usize;

    // `t` with every callee that has a changed twin renamed
    #[allow(clippy::too_many_arguments)]
    fn rewire(
        t: &str,
        by_name: &HashMap<&str, &Item>,
        src: &str,
        plan: &Plan,
        memo: &mut HashMap<String, Option<String>>,
        out: &mut Vec<String>,
        folded: &mut usize,
        depth: usize,
        cold: &HashMap<String, String>,
    ) -> String {
        let cs = calls(t);
        let mut r = String::with_capacity(t.len());
        let mut last = 0;
        for (s, e) in cs {
            let nm = &t[s..e];
            if depth > 6 {
                continue;
            }
            let tw = if let Some(x) = memo.get(nm) {
                x.clone()
            } else {
                memo.insert(nm.to_string(), None); // (recursion guard)
                rec_push();
                let res = by_name.get(nm).and_then(|it| {
                    let orig = &src[it.start..it.end];
                    let body = subst(orig, plan);
                    let body = rewire(
                        &body,
                        by_name,
                        src,
                        plan,
                        memo,
                        out,
                        folded,
                        depth + 1,
                        cold,
                    );
                    let body = fold(&body, folded);
                    let body = if can_x(&body) {
                        body
                    } else {
                        nb_fold(&body, plan, false, folded)
                    };
                    // lane v10-arm2s: a cold outlined arm (the X-free branch after the folding) takes the generator's merged form
                    let body = match cold.get(&format!("{nm}_c")) {
                        Some(c) if body != *orig && !can_x(&body) => {
                            let c = subst(c, plan);
                            let c =
                                rewire(&c, by_name, src, plan, memo, out, folded, depth + 1, cold);
                            let c = fold(&c, folded);
                            if can_x(&c) {
                                body
                            } else {
                                COLD2S.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                rename_head(
                                    &nb_fold(&c, plan, false, folded),
                                    &format!("{nm}_c"),
                                    nm,
                                )
                            }
                        }
                        _ => body,
                    };
                    if body == *orig || can_x(&body) {
                        // a hot clocked arm: the per-unit exact twin of `tiers_arm.rs` (from the ORIGINAL text: the cold constants
                        // above are not valid for an arm that can make X)
                        if hot_on() && !arm_off() && nm.starts_with("cra") && can_x(orig) {
                            let hcx = crate::tiers_hot::Ctx { plan, src, by_name };
                            if let Some((text, units)) = crate::tiers_arm::twin(&hcx, orig) {
                                rec_inf();
                                let tn = format!("{nm}_t");
                                out.extend(units);
                                out.push(rename_head(&text, nm, &tn));
                                return Some(tn);
                            }
                        }
                        return None;
                    }
                    let tn = format!("{nm}_t");
                    // EXPERIMENT (lane v10-arms2, INEXACT, `CARC_TIER_NOSELF=1`): drop the arm's wake of its own `cm` bit
                    let body = if is_cra(nm) && std::env::var_os("CARC_TIER_NOSELF").is_some() {
                        drop_self_wake(&body, nm)
                    } else {
                        body
                    };
                    if is_cra(nm) && body.len() <= arm_inline_budget() {
                        INLINE_OK.with(|c| c.borrow_mut().insert(tn.clone(), body.len()));
                    }
                    out.push(rename_head(&body, nm, &tn));
                    Some(tn)
                });
                let deps = rec_pop();
                if res.is_some() {
                    CALLEE_DEPS.with(|c| c.borrow_mut().insert(nm.to_string(), deps));
                }
                memo.insert(nm.to_string(), res.clone());
                res
            };
            if let Some(tn) = tw {
                CALLEE_DEPS.with(|c| {
                    if let Some(d) = c.borrow().get(nm) {
                        rec_merge(d);
                    }
                });
                r.push_str(&t[last..s]);
                r.push_str(&tn);
                last = e;
            }
        }
        r.push_str(&t[last..]);
        r
    }

    // lane v10-mixform (`CARC_TIER_HOT=mix`): which hot clusters are straight twins and which keep the dual path; the hot bits the latter read
    // stay exact in tier S
    crate::tiers_hot::set_exact(HashSet::new());
    let mut mix_dual: HashSet<usize> = HashSet::new();
    let mix = hot_on() && mix_on();
    if mix {
        let hcx = crate::tiers_hot::Ctx {
            plan: &plan,
            src,
            by_name: &by_name,
        };
        let mut dual: Vec<usize> = Vec::new();
        let mut n_twin = 0usize;
        for it in &its {
            if let Some(c) = num_of(&it.name, "dc") {
                if crate::tiers_hot::mix_twin(&hcx, c) {
                    n_twin += 1;
                } else {
                    dual.push(c);
                }
            }
        }
        let ex = crate::tiers_hot::exact_of(&hcx, &dual);
        if std::env::var_os("CARC_NATIVE_LOG").is_some() {
            eprintln!(
                "carc-native: CARC_TIERS mix: {n_twin} twin clusters, {} dual clusters, {} hot bits exact in tier S",
                dual.len(),
                ex.len()
            );
        }
        mix_dual = dual.into_iter().collect();
        crate::tiers_hot::set_exact(ex);
    }
    // 1. cluster twins
    let mut cl_twin: HashMap<usize, String> = HashMap::new();
    let mut cl_id: HashMap<usize, Dem> = HashMap::new();
    for it in &its {
        let Some(c) = num_of(&it.name, "dc") else {
            continue;
        };
        st.clusters += 1;
        let orig = text(it);
        rec_push();
        let body = subst(orig, &plan);
        let body = rewire(
            &body,
            &by_name,
            src,
            &plan,
            &mut callee_twin,
            &mut twin_text,
            &mut folded,
            0,
            &cold_arms,
        );
        let body = fold(&body, &mut folded);
        // a cluster that is one function of per-unit dual wrappers (no `dc<N>_x`) is hot while a wrapper keeps its guard
        let direct_hot = hot_on()
            && !std::env::var("CARC_TIER_DIRECT").is_ok_and(|v| v == "0")
            && !by_name.contains_key(format!("dc{c}_x").as_str())
            && crate::tiers_hot::has_plain_unit_call(&body);
        let body = if can_x(&body) || direct_hot {
            // a hot cluster: the exact straight-sequence twin of `tiers_hot.rs`, else tier G's own text (slow sequence only
            // with `CARC_TIER_HOT=slow`)
            if hot_on() && !mix_dual.contains(&c) {
                let hcx = crate::tiers_hot::Ctx {
                    plan: &plan,
                    src,
                    by_name: &by_name,
                };
                if let Some(texts) = crate::tiers_hot::cluster_twin(&hcx, c, &mut st.hot) {
                    rec_pop();
                    cl_id.insert(c, deps_tab.cluster(c, BTreeSet::from([INF])));
                    twin_text.extend(texts);
                    cl_twin.insert(c, format!("{}_t", it.name));
                    st.cluster_twins += 1;
                    st.hot_clusters += 1;
                    continue;
                }
            }
            slow_only(orig, &mut st.hot_clusters)
        } else {
            nb_fold(&body, &plan, false, &mut folded)
        };
        let deps = rec_pop();
        if body == orig {
            continue;
        }
        // (a slow-only text of a hot cluster folds nothing: its recorded set is empty and the id never demotes it)
        let tn = format!("{}_t", it.name);
        twin_text.push(rename_head(&body, &it.name, &tn));
        cl_id.insert(c, deps_tab.cluster(c, deps));
        cl_twin.insert(c, tn);
        st.cluster_twins += 1;
    }
    // 2. dirty walks and clocked runs
    let mut walk_names: HashMap<String, String> = HashMap::new();
    let mut run_names: HashMap<String, String> = HashMap::new();
    let mut run_calls: Vec<Vec<String>> = Vec::new();
    let tab_re = |w: usize| format!("DT{w}");
    for it in &its {
        if let Some(w) = num_of(&it.name, "dw") {
            let orig = text(it);
            let mut t = orig.to_string();
            // each cluster call is followed by the deopt test
            let mut out = String::with_capacity(t.len() + 256);
            let b = t.as_bytes();
            let mut i = 0usize;
            let mut last = 0usize;
            while i < b.len() {
                let at_ident = (b[i].is_ascii_alphabetic()) && (i == 0 || !is_ident(b[i - 1]));
                if !at_ident {
                    i += 1;
                    continue;
                }
                let s = i;
                while i < b.len() && is_ident(b[i]) {
                    i += 1;
                }
                let nm = &t[s..i];
                // `dc<N>(s, k)`: the twin while tier S runs, the cluster of tier G once a deopt is pending (the pass goes on in
                // the same order, so nothing is visited twice or early)
                if let Some(c) = num_of(nm, "dc")
                    && t[i..].starts_with("(s, k)")
                {
                    if let Some(tw) = cl_twin.get(&c) {
                        out.push_str(&t[last..s]);
                        let _ = write!(
                            out,
                            "{{ if {}{} {{ {}{nm}(s, k); }} else {{ {tw}(s, k); }} }}",
                            dem_cond(cl_id.get(&c).copied().unwrap_or(Dem::Never)),
                            fz_dem(fuzz),
                            cnt_dem()
                        );
                        last = i + "(s, k)".len();
                    }
                    i += "(s, k)".len();
                    continue;
                }
                // `DT<W>[b](s, k)`: the table of this word, twinned below
                if nm == tab_re(w)
                    && t[i..].starts_with('[')
                    && let Some(e) = close_of(b, i)
                    && t[e..].starts_with("(s, k)")
                {
                    out.push_str(&t[last..s]);
                    let _ = write!(
                        out,
                        "{{ if {}{} {{ {}DT{w}[{idx}](s, k); }} else {{ DT{w}_t[{idx}](s, k); }} }}",
                        if w < ENTCAP / 64 {
                            format!("(s.tdk[{w}] >> ({} & 63)) & 1 != 0", &t[i + 1..e - 1])
                        } else {
                            "s.tdc0 != 0".to_string()
                        },
                        fz_dem(fuzz),
                        cnt_dem(),
                        idx = &t[i + 1..e - 1]
                    );
                    last = e + "(s, k)".len();
                    i = last;
                    continue;
                }
            }
            out.push_str(&t[last..]);
            t = out;
            let tn = format!("dw{w}_t");
            let mut tw = rename_head(&t, &it.name, &tn);
            // the table of the word
            let tname = tab_re(w);
            let decl = format!("static {tname}: ");
            if let Some(di) = src.find(&decl) {
                let de = di + src[di..].find(";\n").map_or(0, |x| x + 2);
                let mut d = src[di..de].replacen(&tname, &format!("{tname}_t"), 1);
                // names of clusters in the table
                for (c, tn2) in &cl_twin {
                    d = d.replace(&format!("dc{c}, "), &format!("{tn2}, "));
                }
                tw = format!("{d}{tw}");
            }
            twin_text.push(tw);
            walk_names.insert(it.name.clone(), tn);
            st.walk_twins += 1;
        } else if num_of(&it.name, "crun").is_some() {
            let orig = text(it);
            let cw = num_of(&it.name, "crun").unwrap_or(0);
            let cn = it.name.as_str();
            // the arms of the loop's `match b { N => { .. } .. }` one by one: an arm that cannot make X takes the constants
            let Some(mi) = orig.find("match b {") else {
                continue;
            };
            let open = mi + "match b ".len();
            let Some(me) = close_of(orig.as_bytes(), open) else {
                continue;
            };
            let ob = orig.as_bytes();
            let mut arms_out = String::with_capacity(orig.len());
            let mut p = open + 1;
            arms_out.push_str(&orig[..p]);
            let mut changed_arms = 0usize;
            while p < me - 1 {
                // `<pat> => { .. }` (and an optional comma)
                let Some(ar) = orig[p..me - 1].find("=>") else {
                    break;
                };
                let a0 = p + ar + 2;
                let Some(bo) = orig[a0..me - 1].find('{').map(|x| a0 + x) else {
                    break;
                };
                if !orig[a0..bo].trim().is_empty() {
                    break;
                }
                let Some(be) = close_of(ob, bo) else { break };
                arms_out.push_str(&orig[p..bo]);
                let arm = &orig[bo..be];
                rec_push();
                let t = subst(arm, &plan);
                let t = rewire(
                    &t,
                    &by_name,
                    src,
                    &plan,
                    &mut callee_twin,
                    &mut twin_text,
                    &mut folded,
                    0,
                    &cold_arms,
                );
                let t = fold(&t, &mut folded);
                let t = if can_x(&t) {
                    t
                } else {
                    nb_fold(&t, &plan, false, &mut folded)
                };
                let deps = rec_pop();
                // lane v10-local: a demoted arm runs tier G's text, through the arm's own bit of the G run of this word
                let wrap = |id: Dem, twin: &str| {
                    format!(
                        "{{ if {}{} {{ let bt = 1u64 << b; {} s.cm[{cw}] |= bt; {cn}(s, k, bt); }} else {twin} }}",
                        dem_cond(id),
                        fz_dem(fuzz),
                        cnt_dem()
                    )
                };
                if !can_x(&t) && t != arm {
                    arms_out.push_str(&wrap(deps_tab.other(deps), &t));
                    changed_arms += 1;
                } else if hot_on()
                    && !arm_off()
                    && let Some((text, units)) = crate::tiers_arm::twin(
                        &crate::tiers_hot::Ctx {
                            plan: &plan,
                            src,
                            by_name: &by_name,
                        },
                        arm,
                    )
                {
                    twin_text.extend(units);
                    arms_out.push_str(&wrap(Dem::Any, &text));
                    changed_arms += 1;
                } else {
                    arms_out.push_str(arm);
                }
                p = be;
            }
            arms_out.push_str(&orig[p..]);
            if changed_arms == 0 {
                continue;
            }
            let body = arms_out;
            let tn = format!("{}_t", it.name);
            run_calls.push(cra_t_calls(&body));
            twin_text.push(rename_head(&body, &it.name, &tn));
            run_names.insert(it.name.clone(), tn);
            st.arm_twins += 1;
        }
    }
    // 2a. lane v10-arms2: the cold arm twins of a `crun<w>_t` whose twins fit the cap are inlined into it
    if arm_inline_budget() > 0 {
        let ok = INLINE_OK.with(|c| c.borrow().clone());
        let mut inl: HashSet<String> = HashSet::new();
        for calls in &run_calls {
            let names: Vec<&String> = calls.iter().filter(|n| ok.contains_key(*n)).collect();
            let total: usize = names.iter().map(|n| ok[*n]).sum();
            if total <= arm_inline_crun_cap() {
                inl.extend(names.into_iter().cloned());
            }
        }
        for t in twin_text.iter_mut() {
            let Some(h) = t.find("fn cra") else { continue };
            let nm: String = t[h + 3..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            if inl.contains(&nm) && t[..h].contains("#[inline(never)]") {
                *t = inline_arm(t);
            }
        }
        st.arm_inlined = inl.len();
    }
    // 2b. lane v10-nba: the commit of the non-blocking targets (`ccm<w>`): the cold targets commit their value planes only
    let mut ccm_names: HashMap<String, String> = HashMap::new();
    let mut ccm_ids: HashMap<String, Dem> = HashMap::new();
    if !nba_off() {
        for it in &its {
            if num_of(&it.name, "ccm").is_none() {
                continue;
            }
            let orig = text(it);
            rec_push();
            let body = subst(orig, &plan);
            let body = fold(&body, &mut folded);
            let body = nb_fold(&body, &plan, true, &mut folded);
            let deps = rec_pop();
            if body == orig {
                continue;
            }
            let tn = format!("{}_t", it.name);
            twin_text.push(rename_head(&body, &it.name, &tn));
            ccm_ids.insert(it.name.clone(), deps_tab.other(deps));
            ccm_names.insert(it.name.clone(), tn);
        }
    }
    st.nba_ccm_twins = ccm_names.len();
    st.callee_twins = callee_twin.values().filter(|v| v.is_some()).count();
    st.guards_folded = folded;
    if walk_names.is_empty() && run_names.is_empty() {
        let statics = dep_statics(plan.nbits, &deps_tab);
        return (format!("{src}\n{statics}"), st);
    }

    // 3. the dispatch at every call site of a walker / clocked run outside the walkers themselves
    let mut skip: Vec<(usize, usize)> = its
        .iter()
        .filter(|i| num_of(&i.name, "dw").is_some() || num_of(&i.name, "crun").is_some())
        .map(|i| (i.start, i.end))
        .collect();
    skip.sort_unstable();
    let in_skip = |p: usize| {
        skip.binary_search_by(|(s, e)| {
            if p < *s {
                std::cmp::Ordering::Greater
            } else if p >= *e {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok()
    };
    let b = src.as_bytes();
    let mut out =
        String::with_capacity(src.len() + twin_text.iter().map(String::len).sum::<usize>() + 4096);
    let mut last = 0usize;
    let mut i = 0usize;
    while i < b.len() {
        // call sites start at an identifier
        if !(b[i].is_ascii_alphabetic() && (i == 0 || !is_ident(b[i - 1]))) {
            i += 1;
            continue;
        }
        let s = i;
        while i < b.len() && is_ident(b[i]) {
            i += 1;
        }
        let nm = &src[s..i];
        let is_dw = walk_names.contains_key(nm);
        let is_run = run_names.contains_key(nm);
        let is_ccm = ccm_names.contains_key(nm);
        if !(is_dw || is_run || is_ccm) || b.get(i) != Some(&b'(') || in_skip(s) {
            continue;
        }
        // a call, not the definition head (`fn dw0(`)
        if src[..s].ends_with("fn ") {
            continue;
        }
        let Some(e) = close_of(b, i) else { continue };
        if !src[e..].starts_with(';') {
            continue;
        }
        let args = &src[i..e];
        out.push_str(&src[last..s]);
        if is_ccm {
            let tn = &ccm_names[nm];
            let _ = write!(
                out,
                "{{ if s.tier_s && !({}) {{ {tn}{args}; }} else {{ {}{nm}{args}; }} }}",
                dem_cond(ccm_ids.get(nm).copied().unwrap_or(Dem::Never)),
                cnt_dem2()
            );
        } else if is_dw {
            let tn = &walk_names[nm];
            let _ = write!(
                out,
                "{{ if s.tier_s {{ {tn}{args}; }} else {{ {nm}{args}; }} }}"
            );
        } else {
            let tn = &run_names[nm];
            let _ = write!(
                out,
                "{{ if s.tier_s {{ {tn}{args}; }} else {{ {nm}{args}; }} }}"
            );
        }
        last = e + 1;
        i = last;
    }
    out.push_str(&src[last..]);
    // 4. entry points: the tier decision at the start of every static evaluation, the state at construction, the report
    out = insert_after_line(
        &out,
        "pub fn static_eval(w: &mut World, k: &mut Kernel<World>) {",
        "    let s = &mut w.sd;",
        "    tier_pick(s);",
    );
    out = insert_after_line(
        &out,
        "fn make(mut ctx: Context) -> (Kernel<World>, World) {",
        "    let mut w = World::new();",
        "    tier_init(&mut w.sd);",
    );
    out = insert_after_line(
        &out,
        "fn real_main() -> i32 {",
        "    let exit = run_kernel(&mut k, &mut w);",
        "    tier_report(&mut w.sd);",
    );
    out.push('\n');
    // lane v10-carm: the unit blocks of the clocked arm twins become functions (the two-state arm's shape)
    let mut carm_fns: Vec<String> = Vec::new();
    let mut carm_known: HashMap<String, String> = HashMap::new();
    for t in &mut twin_text {
        let head_end = t.find('{').unwrap_or(0);
        let head = &t[..head_end];
        if head.contains("fn cra") || head.contains("fn crun") {
            let (nt, n) = crate::tiers_carm::outline(t, &mut carm_fns, &mut carm_known);
            st.carm_blocks += n;
            *t = nt;
        }
    }
    twin_text.extend(carm_fns);
    for t in twin_text {
        out.push_str(&t);
        out.push_str("\n\n");
    }
    // lane v10-nba: the shadow initialisation of the static evaluation, and the checked `nb_put` of cold bits (last: the twins above
    // match the plain `nb_put` text)
    if !nba_off() {
        if let Some(t) = nba_init_twin(&out, &plan, &mut folded, &mut |d| deps_tab.other(d)) {
            out = t;
            st.nba_init = true;
        }
        out = check_nb_put(&out, &plan, &mut st.nbp_sites);
    }
    st.dep_ids = deps_tab.sets.len();
    st.dep_pairs = deps_tab.sets.values().map(BTreeSet::len).sum();
    let statics = dep_statics(plan.nbits, &deps_tab);
    out.push_str(&statics);
    if mix {
        out = patch_pins(&out, &crate::tiers_hot::exact_bits());
    }
    (out, st)
}

/// Lane v10-mixform: take the exact hot bits out of the entry list `THB` (tier S does not pin them) and out of the mask `TPIN` (`xflip` honours
/// their clears).
fn patch_pins(src: &str, exact: &HashSet<usize>) -> String {
    let mut out = src.to_string();
    if let Some(a) = out.find("static THB: [u32; ")
        && let Some(e) = out[a..].find("];\n")
    {
        let line = &out[a..a + e + 3];
        let lb = line.find("= [").map_or(0, |i| i + 3);
        let list: Vec<usize> = line[lb..line.len() - 3]
            .split(',')
            .filter_map(|x| x.trim().parse().ok())
            .filter(|b| !exact.contains(b))
            .collect();
        let new = format!(
            "static THB: [u32; {}] = [{}];\n",
            list.len(),
            list.iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        );
        out.replace_range(a..a + e + 3, &new);
    }
    if let Some(a) = out.find("static TPIN: [u64; ")
        && let Some(e) = out[a..].find("];\n")
    {
        let line = out[a..a + e + 3].to_string();
        let lb = line.find("= [").map_or(0, |i| i + 3);
        let mut words: Vec<u64> = line[lb..line.len() - 3]
            .split(',')
            .filter_map(|x| {
                u64::from_str_radix(
                    x.trim().trim_end_matches("u64").trim_start_matches("0x"),
                    16,
                )
                .ok()
            })
            .collect();
        for &b in exact {
            if let Some(w) = words.get_mut(b >> 6) {
                *w &= !(1u64 << (b & 63));
            }
        }
        let new = format!(
            "static TPIN: [u64; {}] = [{}];\n",
            words.len(),
            words
                .iter()
                .map(|w| format!("{w:#x}u64"))
                .collect::<Vec<_>>()
                .join(", ")
        );
        out.replace_range(a..a + e + 3, &new);
    }
    out
}

/// The demotion test of a dispatch site: one load, like the old deopt flag (a bit of the mask `tdk`, or the global taint count).
fn dem_cond(d: Dem) -> String {
    match d {
        Dem::Never => "false".to_string(),
        Dem::Any => "s.tdc0 != 0".to_string(),
        Dem::Ent(e) => format!("s.tdk[{}] & {:#x}u64 != 0", e >> 6, 1u64 << (e & 63)),
    }
}

/// `CARC_TIER_STATS` at generation time: the demoted dispatches are counted (`s.tdn`); off, the dispatch carries no counter.
fn cnt_dem() -> &'static str {
    if std::env::var_os("CARC_TIER_STATS").is_some() {
        "s.tdn += 1; "
    } else {
        ""
    }
}

/// The same for the commit and the shadow initialisation (`s.tdm`, counted only while tier S runs).
fn cnt_dem2() -> &'static str {
    if std::env::var_os("CARC_TIER_STATS").is_some() {
        "if s.tier_s { s.tdm += 1; } "
    } else {
        ""
    }
}

/// The fuzzer's forced demotion of a twin at its dispatch (generation-time `CARC_TIER_FUZZ`): tier G's text is always valid.
fn fz_dem(fuzz: bool) -> &'static str {
    if fuzz { " || tier_fzd(s)" } else { "" }
}

/// The run-time dependency table: for every bit the entities whose twin assumes it clear (`DEPO` offsets into `DEPL`, CSR), `TDE` the
/// number of counters, `HOT0M` the mask bits of the clusters that depend on every cold bit.
fn dep_statics(nbits: usize, deps: &Deps) -> String {
    let mut per_bit: Vec<Vec<u32>> = vec![Vec::new(); nbits];
    let mut ents: Vec<(&usize, &BTreeSet<usize>)> = deps.sets.iter().collect();
    ents.sort();
    for (e, d) in &ents {
        for b in *d {
            if *b < nbits {
                per_bit[*b].push(**e as u32);
            }
        }
    }
    let tde = deps.sets.keys().max().map_or(0, |m| m + 1);
    let mut offs = Vec::with_capacity(nbits + 1);
    let mut list: Vec<u32> = Vec::new();
    for l in &per_bit {
        offs.push(list.len() as u32);
        list.extend(l);
    }
    offs.push(list.len() as u32);
    let mut hot0 = [0u64; ENTCAP / 64];
    for c in &deps.any_clusters {
        hot0[c >> 6] |= 1u64 << (c & 63);
    }
    let join = |v: &[u32]| v.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
    format!(
        "static TDE: usize = {tde};\nstatic HOT0M: [u64; {}] = [{}];\nstatic DEPO: [u32; {}] = [{}];\nstatic DEPL: [u32; {}] = [{}];\n",
        hot0.len(),
        hot0.iter()
            .map(|w| format!("{w:#x}"))
            .collect::<Vec<_>>()
            .join(","),
        offs.len(),
        join(&offs),
        list.len(),
        join(&list)
    )
}

/// Insert `new` (a line) after the first line equal to `anchor` that follows the line `head`.
fn insert_after_line(src: &str, head: &str, anchor: &str, new: &str) -> String {
    let Some(h) = src.find(head) else {
        return src.to_string();
    };
    let Some(a) = src[h..].find(&format!("\n{anchor}\n")) else {
        return src.to_string();
    };
    let at = h + a + 1 + anchor.len() + 1;
    let mut s = String::with_capacity(src.len() + new.len() + 1);
    s.push_str(&src[..at]);
    s.push_str(new);
    s.push('\n');
    s.push_str(&src[at..]);
    s
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_section_that_closes_an_outer_block_is_not_balanced() {
        assert!(balanced(
            "        if g { s.a = 1; }\n        let x = '}';\n"
        ));
        assert!(!balanced(
            "        s.a = 1;\n    }\n    let mut fw = [0u64; 3];\n"
        ));
        assert!(!balanced("        if g {\n"));
        assert!(balanced("        let s = \"}{\";\n"));
    }

    /// Lane v10-hotsel: the hot form follows the share of slow runs among the runs of the clusters that had any slow run.
    #[test]
    fn the_hot_form_follows_the_slow_share_of_hot_clusters() {
        use std::collections::BTreeMap;
        let m = |v: &[(usize, (u64, u64))]| -> BTreeMap<usize, (u64, u64)> {
            v.iter().copied().collect()
        };
        // no counts: no choice
        assert_eq!(choose_hot_form(&BTreeMap::new(), 80), None);
        // mostly X: twin; cold clusters (no slow run) do not count
        let c =
            choose_hot_form(&m(&[(1, (10, 90)), (2, (5, 45)), (3, (1_000_000, 0))]), 80).unwrap();
        assert!(
            c.twin && c.hot_clusters == 2 && c.fast == 15 && c.slow == 135,
            "{c:?}"
        );
        // mostly clean: dual
        let c = choose_hot_form(&m(&[(1, (90, 10)), (2, (50, 50))]), 80).unwrap();
        assert!(!c.twin, "{c:?}");
        // the threshold is inclusive; 100 never twins a design with a clean run, 0 always twins a design with a hot cluster
        assert!(choose_hot_form(&m(&[(1, (20, 80))]), 80).unwrap().twin);
        assert!(!choose_hot_form(&m(&[(1, (21, 79))]), 80).unwrap().twin);
        assert!(!choose_hot_form(&m(&[(1, (1, 99))]), 100).unwrap().twin);
        assert!(choose_hot_form(&m(&[(1, (99, 1))]), 0).unwrap().twin);
        // nothing is hot: dual
        assert!(!choose_hot_form(&m(&[(1, (5, 0))]), 0).unwrap().twin);
    }

    #[test]
    fn the_cold_arm_calls_of_a_clocked_run_are_found_and_inlined_by_attribute() {
        let run = "fn crun3_t(s: &mut D0) { match b { 0 => { cra3_0_t(s, k); } 1 => { cra3_1(s, k); } 2 => { xcra3_2_t(s, k); cra3_12_t(s, k); } } }";
        assert_eq!(
            super::cra_t_calls(run),
            vec!["cra3_0_t".to_string(), "cra3_12_t".to_string()]
        );
        let arm = "#[allow(unused_variables)]\n#[inline(never)]\nfn cra3_0_t(s: &mut D0) {}";
        assert!(super::inline_arm(arm).contains("#[inline(always)]\nfn cra3_0_t"));
    }

    #[test]
    fn neighbouring_cold_clusters_merge_up_to_the_cap() {
        // steps 0..12 in order, clusters of 3; steps 4 and 10 are live
        let order: Vec<usize> = (0..12).collect();
        let starts = vec![0, 3, 6, 9, 12];
        let live = |i: usize| i == 4 || i == 10;
        // clusters: [0..3) cold, [3..6) live, [6..9) cold, [9..12) live: nothing merges
        assert_eq!(merge_cold_clusters(&starts, &order, &live, 8), starts);
        // no live step: [0..3) + [3..6) merge up to the cap of 6, then [6..9) + [9..12)
        assert_eq!(
            merge_cold_clusters(&starts, &order, &|_| false, 6),
            vec![0, 6, 12]
        );
        assert_eq!(merge_cold_clusters(&starts, &order, &|_| false, 5), starts);
        assert_eq!(
            merge_cold_clusters(&starts, &order, &|_| false, 12),
            vec![0, 12]
        );
        // a live cluster is a boundary on both sides
        let live2 = |i: usize| (3..6).contains(&i);
        assert_eq!(
            merge_cold_clusters(&starts, &order, &live2, 12),
            vec![0, 3, 6, 12]
        );
    }

    use super::*;

    fn plan(cold: &[usize], cx_cold: &[bool]) -> Plan {
        let mut w = vec![0u64; 1];
        for b in cold {
            w[b >> 6] |= 1u64 << (b & 63);
        }
        NAMED.with(|n| *n.borrow_mut() = (0..64).collect());
        Plan {
            nbits: 64,
            cold: w,
            cx_cold: cx_cold.to_vec(),
            cx_sets: vec![vec![(0, 0x1u8)], vec![(1, 0x2u8)]],
            var_bit: HashMap::new(),
            arr_vars: HashSet::new(),
            nobit: HashSet::new(),
            bit_names: (0..64).collect(),
            wide: HashSet::new(),
        }
    }

    #[test]
    fn the_nba_commit_of_a_cold_target_is_value_only() {
        // bits 0..8 cold (byte 0), bit 9 hot (byte 1)
        let p = plan(&[0, 1, 2, 3, 4, 5, 6, 7, 8, 10], &[]);
        let cold = "{ let ch = ((((s.qv3 != s.nv3) | (carcilator_rt::native::quad::xl((s.nb[0] | s.xb[0]) & 0x8 != 0) && carcilator_rt::native::quad::xld(&s.qx3) != carcilator_rt::native::quad::xld(&s.nx3)))) as u64).wrapping_neg(); { s.qv3 = s.nv3; if carcilator_rt::native::quad::xl((s.nb[0] | s.xb[0]) & 0x8 != 0) { s.qx3 = s.nx3; let on = s.nx3 != 0; xbp(s, 3, on); } } s.dm[6] |= ch & 0x2u64; }";
        let mut n = 0;
        let r = nb_fold(&subst(cold, &p), &p, true, &mut n);
        assert!(
            !r.contains("xbp") && !r.contains("xld") && !r.contains("nx3"),
            "{r}"
        );
        assert!(
            r.contains("s.qv3 != s.nv3") && r.contains("s.qv3 = s.nv3;"),
            "{r}"
        );
        // the hot byte keeps its tests
        let hot = cold.replace("[0]", "[1]");
        let r = nb_fold(&subst(&hot, &p), &p, true, &mut n);
        assert!(r.contains("xbp(s, 3, on)") && r.contains("xld"), "{r}");
        // mixed bytes: a guard whose mask holds cold bits only folds too
        let mixed = "if carcilator_rt::native::quad::xl((s.nb[1] | s.xb[1]) & 0x1 != 0) { A } if carcilator_rt::native::quad::xl((s.nb[1] | s.xb[1]) & 0x6 != 0) { B } if carcilator_rt::native::quad::xl(((carcilator_rt::native::quad::xbw(&s.xb, 0) & 0x7u64) | (carcilator_rt::native::quad::xbw(&s.nb, 0) & 0x7u64)) != 0) { C }";
        let r = nb_fold(mixed, &p, true, &mut n);
        assert!(
            !r.contains(" A ") && r.contains(" B ") && !r.contains(" C "),
            "{r}"
        );
        // a text that sets an nb bit keeps its tests unless forced
        let sets = "if xl(s.nb[0] & 1 != 0) { A } nb_put(&mut s.nb, 3, nz);";
        assert_eq!(nb_fold(sets, &p, false, &mut n), sets);
        // the initialisation: the flag block of a cold target is gone, the value copy stays
        let init = "{ s.nv3 = s.qv3; if carcilator_rt::native::quad::xl((s.nb[0] | s.xb[0]) & 0x8 != 0) { s.nx3 = s.qx3; { let nz = s.nx3 != 0; carcilator_rt::native::quad::nb_put(&mut s.nb, 3, nz); } } }";
        let r = nb_fold(&subst(init, &p), &p, true, &mut n);
        assert!(
            r.contains("s.nv3 = s.qv3;") && !r.contains("nb_put") && !r.contains("nx3"),
            "{r}"
        );
    }

    #[test]
    fn the_unknown_copies_of_cold_targets_leave_a_mixed_flag_block() {
        // bits 0..8 cold, bit 9 hot
        let p = plan(&[0, 1, 2, 3, 4, 5, 6, 7, 8, 10], &[]);
        let blk = "{ s.g6.nv3 = s.g3.qv3; s.g6.nv9 = s.g3.qv9; if carcilator_rt::native::quad::xl((s.nb[1] | s.xb[1]) & 0x2 != 0) { s.g8.nx3 = s.g8.qx3; { let nz = s.g8.nx3 != 0; carcilator_rt::native::quad::nb_put(&mut s.nb, 3, nz); } s.g8.nx9 = s.g8.qx9; { let nz = s.g8.nx9 != 0; carcilator_rt::native::quad::nb_put(&mut s.nb, 9, nz); } } }";
        let mut n = 0;
        let r = drop_cold_nx(blk, &p, &mut n);
        assert_eq!(n, 1, "{r}");
        assert!(
            !r.contains("nx3")
                && r.contains("nx9 = s.g8.qx9")
                && r.contains("nb_put(&mut s.nb, 9, nz)"),
            "{r}"
        );
        assert!(
            r.contains("s.g6.nv3 = s.g3.qv3;") && r.contains("s.g6.nv9 = s.g3.qv9;"),
            "{r}"
        );
        // nothing but a hot target: unchanged
        let hot = "if A { s.g8.nx9 = s.g8.qx9; { let nz = s.g8.nx9 != 0; carcilator_rt::native::quad::nb_put(&mut s.nb, 9, nz); } }";
        assert_eq!(drop_cold_nx(hot, &p, &mut n), hot);
    }

    #[test]
    fn nb_put_of_a_cold_bit_is_checked() {
        let p = plan(&[0, 1, 2, 3, 4, 5, 6, 7, 8, 10], &[]);
        let mut c = 0;
        let r = check_nb_put(
            "carcilator_rt::native::quad::nb_put(&mut s.nb, 3, nz); carcilator_rt::native::quad::nb_put(&mut s.nb, 9, nz);",
            &p,
            &mut c,
        );
        assert_eq!(c, 1);
        assert!(
            r.starts_with("nbp(&mut s.nb, &s.xb, &mut s.ttb, &mut s.tdc[..], &mut s.tdk[..], &mut s.tdc0, s.tier_s, 3, nz);"),
            "{r}"
        );
        assert!(
            r.contains("carcilator_rt::native::quad::nb_put(&mut s.nb, 9, nz);"),
            "{r}"
        );
    }

    #[test]
    fn guards_of_cold_bits_are_constants() {
        // bits 0..8 cold, bit 9 hot
        let p = plan(&[0, 1, 2, 3, 4, 5, 6, 7, 8, 10], &[true, false]);
        let t = subst(
            "a s.xb[0] b s.xb[1] c s.cx[0] d s.cx[1] e xbc(s, 3) f xbc(s, 9) g s.xb[0] ^= 1;",
            &p,
        );
        assert!(
            t.contains("a 0u8 b s.xb[1] c 0u8 d s.cx[1] e false f xbc(s, 9) g s.xb[0] ^= 1;"),
            "{t}"
        );
        let t = subst("x carcilator_rt::native::quad::xbw(&s.xb, 0) y", &p);
        assert!(t.contains("s.xb, 0"), "{t}"); // word 0 holds the hot bit 9
    }

    #[test]
    fn constant_guards_fold() {
        let mut n = 0;
        let t = "x; if carcilator_rt::native::quad::xl(((0u8 as u64)) != 0) { SLOW } else { FAST } y; if carcilator_rt::native::quad::xl(((s.cx[1] as u64)) != 0) { A } else { B }";
        let r = fold(t, &mut n);
        assert_eq!(n, 1);
        assert!(r.contains("{  FAST  }") && !r.contains("SLOW"), "{r}");
        assert!(r.contains("A } else { B"), "{r}");
        let r = fold(
            "if carcilator_rt::native::quad::xl((0u64 | 0x8) != 0) { T }",
            &mut n,
        );
        assert!(r.contains("{  T  }"), "{r}");
        let r = fold(
            "if carcilator_rt::native::quad::xl(xo1 | (((0u8 as u64)) != 0)) { T } else { E }",
            &mut n,
        );
        assert!(r.contains("xl(xo1"), "variables do not fold: {r}");
    }

    #[test]
    fn a_live_cluster_guard_keeps_its_slow_sequence_only() {
        let mut n = 0;
        let t = "{ let a = 1; if carcilator_rt::native::quad::xl(((s.cx[3] as u64)) != 0) { SLOW { x } } else { FAST } tail }";
        let r = slow_only_forced(t, &mut n);
        assert_eq!(n, 1);
        assert_eq!(r, "{ let a = 1; {  SLOW { x }  } tail }");
        // a guard that is not a counter test stays
        let u = "if carcilator_rt::native::quad::xl(xo1) { A } else { B }";
        assert_eq!(slow_only_forced(u, &mut n), u);
    }

    #[test]
    fn twins_and_dispatch() {
        let p = plan(&[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11], &[true]);
        PLAN.with(|c| *c.borrow_mut() = Some(p));
        let src = "\
#[inline(never)]
fn dc0(s: &mut D0, k: &mut Kernel<World>) { if carcilator_rt::native::quad::xl(((s.cx[0] as u64)) != 0) { SLOW } else { FAST } }
#[inline(never)]
fn dc1(s: &mut D0, k: &mut Kernel<World>) { PLAIN }
#[inline(never)]
fn dw0(s: &mut D0, k: &mut Kernel<World>) {
    while s.dm[0] != 0 {
        if s.dm[0] & 0x1u64 != 0 { s.dm[0] &= !0x1u64; dc0(s, k); }
        if s.dm[0] & 0x2u64 != 0 { s.dm[0] &= !0x2u64; dc1(s, k); }
    }
}
#[inline(never)]
fn run_dirty_go(s: &mut D0, k: &mut Kernel<World>) {
    loop { if s.dm[0] != 0 { dw0(s, k); } break; }
}
pub fn static_eval(w: &mut World, k: &mut Kernel<World>) {
    k.x();
    let s = &mut w.sd;
    go();
}
";
        let (t, st) = rewrite(src);
        assert_eq!(
            (st.clusters, st.cluster_twins, st.walk_twins),
            (2, 1, 1),
            "{t}"
        );
        assert!(t.contains("fn dc0_t("), "{t}");
        let dc0t = t.lines().find(|l| l.contains("fn dc0_t(")).unwrap();
        assert!(dc0t.contains("FAST") && !dc0t.contains("SLOW"), "{dc0t}");
        assert!(
            t.contains("{ if s.tdk[0] & 0x1u64 != 0 { dc0(s, k); } else { dc0_t(s, k); } }"),
            "{t}"
        );
        assert!(t.contains("dc1(s, k); }"), "{t}");
        assert!(
            t.contains("if s.tier_s { dw0_t(s, k); } else { dw0(s, k); }"),
            "{t}"
        );
        assert!(t.contains("static DEPO: [u32;"), "{t}");
        assert!(t.contains("let s = &mut w.sd;\n    tier_pick(s);"), "{t}");
    }

    /// Lane v10-local: the dependency table of the twins. Each cluster depends on the cold bits of the words its folded guards read
    /// and on nothing else; a callee twin's bits reach every caller; a hot-arm / hot-cluster twin depends on every bit (id 0).
    #[test]
    fn each_twin_depends_on_the_cold_bits_it_folds() {
        let p = plan(&(0..64).collect::<Vec<_>>(), &[true, true]);
        PLAN.with(|c| *c.borrow_mut() = Some(p));
        let src = "\
#[inline(never)]
fn dc0(s: &mut D0, k: &mut Kernel<World>) { if carcilator_rt::native::quad::xl(((s.xb[0] as u64)) != 0) { SLOW0 } else { FAST0 } }
#[inline(never)]
fn dc1(s: &mut D0, k: &mut Kernel<World>) { if carcilator_rt::native::quad::xl(((s.xb[2] as u64)) != 0) { SLOW1 } else { FAST1 } }
#[inline(never)]
fn dc2(s: &mut D0, k: &mut Kernel<World>) { if carcilator_rt::native::quad::xl(((s.cx[1] as u64)) != 0) { SLOW2 } else { FAST2 } }
#[inline(never)]
fn dc3(s: &mut D0, k: &mut Kernel<World>) { PLAIN }
#[inline(never)]
fn dw0(s: &mut D0, k: &mut Kernel<World>) {
    while s.dm[0] != 0 {
        if s.dm[0] & 0x1u64 != 0 { s.dm[0] &= !0x1u64; dc0(s, k); }
        if s.dm[0] & 0x2u64 != 0 { s.dm[0] &= !0x2u64; dc1(s, k); }
        if s.dm[0] & 0x4u64 != 0 { s.dm[0] &= !0x4u64; dc2(s, k); }
        if s.dm[0] & 0x8u64 != 0 { s.dm[0] &= !0x8u64; dc3(s, k); }
    }
}
pub fn static_eval(w: &mut World, k: &mut Kernel<World>) {
    let s = &mut w.sd;
    dw0(s, k);
}
";
        let (t, st) = rewrite(src);
        assert_eq!(st.cluster_twins, 3, "{t}");
        // the entities of the clusters are their numbers: dc0 -> 0, dc1 -> 1, dc2 -> 2
        assert!(
            t.contains("if s.tdk[0] & 0x1u64 != 0 { dc0(s, k); }"),
            "{t}"
        );
        assert!(
            t.contains("if s.tdk[0] & 0x2u64 != 0 { dc1(s, k); }"),
            "{t}"
        );
        assert!(
            t.contains("if s.tdk[0] & 0x4u64 != 0 { dc2(s, k); }"),
            "{t}"
        );
        assert!(t.contains("dc3(s, k); }"), "{t}");
        let list = |name: &str| -> Vec<u32> {
            let l = t
                .lines()
                .find(|l| l.starts_with(&format!("static {name}:")))
                .unwrap();
            let body = l.split("= [").nth(1).unwrap().trim_end_matches("];");
            body.split(',')
                .filter(|x| !x.is_empty())
                .map(|x| x.parse().unwrap())
                .collect()
        };
        let (offs, ids) = (list("DEPO"), list("DEPL"));
        let deps = |b: usize| -> Vec<u32> { ids[offs[b] as usize..offs[b + 1] as usize].to_vec() };
        // byte 0 (bits 0..8) -> dc0 only, byte 2 (bits 16..24) -> dc1 only, the counter set of dc2 (cx[1] = byte 1, mask 0x2: bit 9)
        for b in 0..8 {
            assert_eq!(deps(b), vec![0], "bit {b}");
        }
        for b in 16..24 {
            assert_eq!(deps(b), vec![1], "bit {b}");
        }
        assert_eq!(deps(9), vec![2]);
        assert!(deps(8).is_empty() && deps(10).is_empty() && deps(40).is_empty());
    }
}
