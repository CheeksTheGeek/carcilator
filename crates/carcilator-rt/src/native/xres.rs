// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The X-residency recorder (lane v10-xres, `docs/spikes/v10-xres.md`).
//!
//! The profile-tiered four-state design (`docs/design/fourstate-tiers.md`) needs, at generation time, the set of state
//! variables that hold an unknown bit in the steady state of a training run. This module records it. The generated model
//! calls [`tick`] at the end of every static evaluation, but only when it was built with `--cfg carc_xres` (the
//! instrumented self-profile build adds it; a normal build contains no recorder code at all, so the measured binary pays
//! nothing). At run time the recorder is off unless `CARC_XRES_OUT=<file>` is set; `CARC_XRES_EVERY=<k>` (default 8)
//! samples every `k`-th call.
//!
//! A sample ORs the X-present bitmap `xb` (one bit per two-plane variable, exact for scalars, a superset for arrays) into
//! three accumulators, so a sample is a few hundred word operations and no plane is read:
//!
//! * **A, the second half**: the samples from the last power-of-two sample index at or below half the run (two rolling
//!   epochs `[2^(m-1), 2^m)` and `[2^m, now]`, so the window is known without knowing the run length);
//! * **B, since the last clear**: the samples since an X-present bit last fell (the bitmap is restarted from the
//!   current state at every fall), `quiet` = samples since then;
//! * **F, final**: the bitmap of the last sample.
//!
//! The unknown planes themselves (which bits of a variable, which elements of an array) are read at power-of-two samples
//! and every 64th (arrays: every 256th, those up to 16384 elements) and OR-ed over the second-half window.
//! The file is written at process exit from the data of the last sample, so it never reads the model state
//! from another thread (the self-profile watchdog calls `exit` from a thread of its own).
//!
//! File format (text, one record per line, tab separated, sorted by name):
//! ```text
//! carc-xres 1
//! samples=<n> every=<k> last_clear=<s> quiet=<q> window_start=<s> vars=<n> names=<fnv hex>
//! V <flags hex> <qw> <name> <mask>            scalar two-plane variable
//! F <name>                                     the scalar before it was unknown in every bit at every plane scan
//! K <name> <plane>                             the scalar before it had this one non-zero unknown plane at every plane scan
//! A <flags hex> <qw> <len> <name> <mask> <ranges>   two-plane array
//! ```
//! `flags`: bit 0 = A, bit 1 = B, bit 2 = F. `mask` = the OR of the unknown plane over the window, big-endian hex without
//! leading zeros, or `*` when only the flag is known (the whole width). `ranges` = `lo-hi,...` the elements that had an
//! unknown bit, or `*`.

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

/// A four-state state variable of the generated model, as the recorder sees it.
pub struct XVar {
    /// hierarchical variable name (stable between generations of the same design)
    pub name: &'static str,
    /// bit of the variable in the X-present bitmap
    pub bit: u32,
    /// logical width in bits (of one element for an array)
    pub qw: u32,
    /// 0 for a scalar, else the element count of an array
    pub len: u32,
}

/// The unknown planes of the elements of one array found by a scan.
pub struct ArrAcc<'a> {
    elems: &'a mut Vec<u64>,
    mask: &'a mut Vec<u64>,
}

impl ArrAcc<'_> {
    /// Element `i` has the unknown plane `unk` (limbs, least significant first; not all zero).
    pub fn add(&mut self, i: usize, unk: &[u64]) {
        let w = i >> 6;
        if self.elems.len() <= w {
            self.elems.resize(w + 1, 0);
        }
        self.elems[w] |= 1u64 << (i & 63);
        or_into(self.mask, unk);
    }
}

fn or_into(dst: &mut Vec<u64>, src: &[u64]) {
    if dst.len() < src.len() {
        dst.resize(src.len(), 0);
    }
    for (a, b) in dst.iter_mut().zip(src) {
        *a |= *b;
    }
}

struct Cfg {
    out: std::path::PathBuf,
    every: u64,
}

#[derive(Default, Clone)]
struct ArrSeen {
    elems: Vec<u64>,
    mask: Vec<u64>,
}

#[derive(Default)]
struct State {
    calls: u64,
    samples: u64,
    /// per accumulator: one bit per xb bit, as u64 words
    cur: Vec<u64>,
    prev_epoch: Vec<u64>,
    since_clear: Vec<u64>,
    last: Vec<u64>,
    last_clear: u64,
    epoch_start: u64,
    vars: Option<&'static [XVar]>,
    /// xb bit -> index in `vars`
    by_bit: HashMap<u32, usize>,
    mask_cur: HashMap<usize, Vec<u64>>,
    mask_prev: HashMap<usize, Vec<u64>>,
    /// AND of the X-present bitmap over the samples of the epoch / the previous one (a bit set in every sample); empty = no sample yet
    always_cur: Vec<u64>,
    always_prev: Vec<u64>,
    /// per scalar: every plane scan of the epoch / the previous one saw every bit of it unknown (a constant all-X variable)
    full_cur: HashMap<usize, bool>,
    full_prev: HashMap<usize, bool>,
    /// per scalar: the unknown plane every plane scan of the epoch / the previous one saw (`None` once two scans differed)
    kpl_cur: HashMap<usize, Option<Vec<u64>>>,
    kpl_prev: HashMap<usize, Option<Vec<u64>>>,
    arr_cur: HashMap<usize, ArrSeen>,
    arr_prev: HashMap<usize, ArrSeen>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn cfg() -> Option<&'static Cfg> {
    static CFG: std::sync::OnceLock<Option<Cfg>> = std::sync::OnceLock::new();
    CFG.get_or_init(|| {
        let out = std::env::var_os("CARC_XRES_OUT").filter(|v| !v.is_empty())?;
        let every = std::env::var("CARC_XRES_EVERY")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(8)
            .max(1);
        Some(Cfg {
            out: out.into(),
            every,
        })
    })
    .as_ref()
}

/// Is the recorder on (`CARC_XRES_OUT` is set)?
pub fn enabled() -> bool {
    cfg().is_some()
}

fn words(xb: &[u8]) -> impl Iterator<Item = u64> + '_ {
    xb.chunks(8).map(|c| {
        let mut b = [0u8; 8];
        b[..c.len()].copy_from_slice(c);
        u64::from_le_bytes(b)
    })
}

fn ensure<'a>(g: &'a mut Option<State>, xb: &[u8], vars: &'static [XVar]) -> &'a mut State {
    g.get_or_insert_with(|| {
        crate::native::kernel::at_exit(dump);
        let n = xb.len().div_ceil(8);
        State {
            cur: vec![0; n],
            prev_epoch: vec![0; n],
            since_clear: vec![0; n],
            last: vec![0; n],
            vars: Some(vars),
            by_bit: vars.iter().enumerate().map(|(i, v)| (v.bit, i)).collect(),
            ..Default::default()
        }
    })
}

/// A call between the rounds of a static evaluation (after a round's commit): the X-present bitmap `xb` and the shadow
/// bitmap `nb` (a non-blocking store's pending unknown plane) are OR-ed into the window and since-clear accumulators.
/// The end-of-step sample [`tick`] misses a variable that is unknown only inside a step (Vortex: the MSHR address tables
/// are X in 75 % of the entries the units see, and never at the end of a step).
pub fn mid(xb: &[u8], nb: &[u8], vars: &'static [XVar]) {
    if cfg().is_none() {
        return;
    }
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let st = ensure(&mut g, xb, vars);
    for (i, (a, b)) in words(xb).zip(words(nb)).enumerate() {
        st.cur[i] |= a | b;
        st.since_clear[i] |= a | b;
    }
}

/// One call at the end of a static evaluation. `plane(i, out)` pushes the limbs of the unknown plane of scalar variable
/// `i` of `vars`; `arr(i, acc)` reports the elements of array `i` with an unknown bit.
pub fn tick(
    xb: &[u8],
    vars: &'static [XVar],
    plane: &dyn Fn(usize, &mut Vec<u64>),
    arr: &dyn Fn(usize, &mut ArrAcc),
) {
    let Some(cfg) = cfg() else { return };
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let st = ensure(&mut g, xb, vars);
    st.calls += 1;
    if !st.calls.is_multiple_of(cfg.every) {
        return;
    }
    st.samples += 1;
    let s = st.samples;
    let boundary = s.is_power_of_two();
    if boundary {
        // epoch [2^(m-1), 2^m) is complete: it becomes the previous one, the window is it plus the new one
        st.prev_epoch = std::mem::take(&mut st.cur);
        st.cur = vec![0; st.prev_epoch.len()];
        st.mask_prev = std::mem::take(&mut st.mask_cur);
        st.always_prev = std::mem::take(&mut st.always_cur);
        st.full_prev = std::mem::take(&mut st.full_cur);
        st.kpl_prev = std::mem::take(&mut st.kpl_cur);
        st.arr_prev = std::mem::take(&mut st.arr_cur);
        st.epoch_start = s;
        cl_snapshot();
    }
    let mut cleared = false;
    if st.always_cur.is_empty() {
        st.always_cur = vec![!0u64; st.cur.len()];
    }
    for (i, x) in words(xb).enumerate() {
        st.cur[i] |= x;
        cleared |= st.last[i] & !x != 0;
        st.last[i] = x;
        st.always_cur[i] &= x;
    }
    if cleared {
        st.since_clear.copy_from_slice(&st.last);
        st.last_clear = s;
    } else {
        for (a, b) in st.since_clear.iter_mut().zip(&st.last) {
            *a |= *b;
        }
    }
    let scan_planes = boundary || s.is_multiple_of(64);
    let scan_arrays = boundary || s.is_multiple_of(256);
    if scan_planes || scan_arrays {
        let cands: Vec<usize> = st
            .last
            .iter()
            .enumerate()
            .flat_map(|(w, &x)| {
                (0..64)
                    .filter(move |k| x >> k & 1 != 0)
                    .map(move |k| (w * 64 + k) as u32)
            })
            .filter_map(|b| st.by_bit.get(&b).copied())
            .collect();
        for i in cands {
            let v = &vars[i];
            if v.len == 0 {
                if scan_planes {
                    let mut buf = Vec::new();
                    plane(i, &mut buf);
                    if buf.iter().any(|x| *x != 0) {
                        or_into(st.mask_cur.entry(i).or_default(), &buf);
                    }
                    let all = (0..v.qw).all(|b| bit(&buf, b));
                    *st.full_cur.entry(i).or_insert(true) &= all;
                    let e = st.kpl_cur.entry(i).or_insert_with(|| Some(buf.clone()));
                    if e.as_ref().is_some_and(|k| *k != buf) {
                        *e = None;
                    }
                }
            } else if scan_arrays && (boundary || v.len <= 16384) {
                let mut fresh = ArrSeen::default();
                arr(
                    i,
                    &mut ArrAcc {
                        elems: &mut fresh.elems,
                        mask: &mut fresh.mask,
                    },
                );
                let e = st.arr_cur.entry(i).or_default();
                or_into(&mut e.elems, &fresh.elems);
                or_into(&mut e.mask, &fresh.mask);
            }
        }
    }
}

fn hex_be(limbs: &[u64]) -> String {
    let mut n = limbs.len();
    while n > 0 && limbs[n - 1] == 0 {
        n -= 1;
    }
    if n == 0 {
        return "0".to_string();
    }
    let mut s = format!("{:x}", limbs[n - 1]);
    for l in limbs[..n - 1].iter().rev() {
        s.push_str(&format!("{l:016x}"));
    }
    s
}

fn runs(elems: &[u64]) -> String {
    let mut out: Vec<(usize, usize)> = Vec::new();
    for (w, &x) in elems.iter().enumerate() {
        if x == 0 {
            continue;
        }
        for k in 0..64 {
            if x >> k & 1 != 0 {
                let i = w * 64 + k;
                match out.last_mut() {
                    Some(l) if l.1 + 1 == i => l.1 = i,
                    _ => out.push((i, i)),
                }
            }
        }
    }
    if out.len() > 4096 {
        return "*".to_string();
    }
    out.iter()
        .map(|(a, b)| format!("{a}-{b}"))
        .collect::<Vec<_>>()
        .join(",")
}

fn bit(words: &[u64], b: u32) -> bool {
    words
        .get((b >> 6) as usize)
        .is_some_and(|w| w >> (b & 63) & 1 != 0)
}

/// FNV-1a of the variable names, in file order: a second generation can tell a file of another design from its own.
pub fn names_hash<'a>(names: impl Iterator<Item = &'a str>) -> u64 {
    names.fold(0xcbf29ce484222325u64, |h, n| {
        n.bytes()
            .chain(std::iter::once(0))
            .fold(h, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100000001b3))
    })
}

fn render(st: &State, every: u64) -> String {
    let vars = st.vars.unwrap_or(&[]);
    let mut win = st.cur.clone();
    for (a, b) in win.iter_mut().zip(&st.prev_epoch) {
        *a |= *b;
    }
    let mut lines: BTreeMap<(&str, usize), String> = BTreeMap::new();
    for (i, v) in vars.iter().enumerate() {
        let mask_of = |m: Option<&Vec<u64>>, n: Option<&Vec<u64>>| {
            let mut all: Vec<u64> = Vec::new();
            for x in [m, n].into_iter().flatten() {
                or_into(&mut all, x);
            }
            all
        };
        let line = if v.len == 0 {
            let flags = u8::from(bit(&win, v.bit))
                | u8::from(bit(&st.since_clear, v.bit)) << 1
                | u8::from(bit(&st.last, v.bit)) << 2;
            let m = mask_of(st.mask_cur.get(&i), st.mask_prev.get(&i));
            let mask = if flags == 0 {
                "0".to_string()
            } else if m.iter().all(|x| *x == 0) {
                "*".to_string()
            } else {
                hex_be(&m)
            };
            let line = format!("V\t{flags:x}\t{}\t{}\t{mask}", v.qw, v.name);
            // a constant all-X variable: its bit was set in every sample of the window and every plane scan saw all of its bits
            // unknown (at least one scan)
            let always = bit(&st.always_cur, v.bit)
                && (st.always_prev.is_empty() || bit(&st.always_prev, v.bit));
            let full = match (st.full_cur.get(&i), st.full_prev.get(&i)) {
                (None, None) => false,
                (a, b) => a.copied().unwrap_or(true) && b.copied().unwrap_or(true),
            };
            // a constant unknown plane: the bit set in every sample and every plane scan of the window saw the same plane
            let kpl = match (st.kpl_cur.get(&i), st.kpl_prev.get(&i)) {
                (Some(Some(a)), Some(Some(b))) if a == b => Some(a),
                (Some(Some(a)), None) if st.always_prev.is_empty() => Some(a),
                _ => None,
            };
            let mut line = line;
            if always && full {
                line = format!("{line}\nF\t{}", v.name);
            }
            if always && let Some(k) = kpl {
                line = format!("{line}\nK\t{}\t{}", v.name, hex_be(k));
            }
            line
        } else {
            let (mut el, mut mk) = (Vec::new(), Vec::new());
            for s in [st.arr_cur.get(&i), st.arr_prev.get(&i)]
                .into_iter()
                .flatten()
            {
                or_into(&mut el, &s.elems);
                or_into(&mut mk, &s.mask);
            }
            let any = el.iter().any(|x| *x != 0);
            // the flags are the array's X-present bit like a scalar's. The bit is a superset (it falls only at a lazy
            // rescan), so an array can be in the region without a scan having seen an element: over-approximating is
            // safe; the scans (rare) only add the elements and bits when they caught the unknown planes.
            let flags = u8::from(bit(&win, v.bit))
                | u8::from(bit(&st.since_clear, v.bit)) << 1
                | u8::from(bit(&st.last, v.bit)) << 2;
            let (mask, rs) = if flags == 0 {
                ("0".to_string(), String::new())
            } else if any {
                (hex_be(&mk), runs(&el))
            } else {
                ("*".to_string(), "*".to_string())
            };
            format!(
                "A\t{flags:x}\t{}\t{}\t{}\t{mask}\t{rs}",
                v.qw, v.len, v.name
            )
        };
        lines.insert((v.name, i), line);
    }
    let mut out = String::from("carc-xres 1\n");
    out.push_str(&format!(
        "samples={} every={every} last_clear={} quiet={} window_start={} vars={} names={:x}\n",
        st.samples,
        st.last_clear,
        st.samples - st.last_clear,
        st.epoch_start / 2,
        vars.len(),
        names_hash(vars.iter().map(|v| v.name)),
    ));
    for l in lines.values() {
        out.push_str(l);
        out.push('\n');
    }
    out
}

/// Lane v10-hotsel: per cluster the runs that took the X-free branch (`[2c]`) and the guarded slow branch (`[2c+1]`) in the recorded run.
/// The generated model calls [`cl_hit`] from its cluster functions (only in a model built with `--cfg carc_xres`).
const NCL: usize = 1 << 16;
static CL_HITS: [std::sync::atomic::AtomicU64; 2 * NCL] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 2 * NCL];

/// Per cluster run, the unit runs that took their X-free (fast) body and their four-state body: the generated code calls
/// [`cl_enter`] before the cluster, [`unit_fast`] / [`slow_mark`] at a unit run and [`cl_leave`] after the cluster, which adds the
/// run's counts to the cluster's totals (`CL_HITS[2c]` fast unit runs, `[2c+1]` slow ones).
static UNIT_FAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static UNIT_SLOW: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Lane v10-formsel: per UNIT the runs that took the X-free body (`[2k]`) and the four-state body (`[2k+1]`), `k` = `def << 17 | unit`.
const NUK: usize = 1 << 24;
static UNIT_HITS: [std::sync::atomic::AtomicU32; 2 * NUK] =
    [const { std::sync::atomic::AtomicU32::new(0) }; 2 * NUK];

#[inline]
fn uk_bump(k: u32, slow: bool) {
    use std::sync::atomic::Ordering::Relaxed;
    let i = (k as usize & (NUK - 1)) * 2 + slow as usize;
    let v = UNIT_HITS[i].load(Relaxed);
    if v != u32::MAX {
        UNIT_HITS[i].store(v + 1, Relaxed);
    }
}

/// A run of unit `k` took its four-state body (`slow`) or its X-free one.
pub fn unit_mark(k: u32, slow: bool) {
    if slow {
        slow_mark();
    } else {
        unit_fast(1);
    }
    uk_bump(k, slow);
}

/// A cluster run took the X-free branch: every unit `ks` of it ran its X-free body.
pub fn units_fast(ks: &[u32]) {
    unit_fast(ks.len() as u64);
    for k in ks {
        uk_bump(*k, false);
    }
}

/// A cluster run took the slow sequence: every unit `ks` of it ran its four-state body (no wrapper marks it).
pub fn units_slow(ks: &[u32]) {
    unit_slow(ks.len() as u64);
    for k in ks {
        uk_bump(*k, true);
    }
}

fn unit_lines(out: &mut String) {
    use std::sync::atomic::Ordering::Relaxed;
    for k in 0..NUK {
        let (f, s) = (
            UNIT_HITS[2 * k].load(Relaxed),
            UNIT_HITS[2 * k + 1].load(Relaxed),
        );
        if f | s != 0 {
            out.push_str(&format!("U\t{k}\t{f}\t{s}\n"));
        }
    }
}

/// A unit run (a wrapper's four-state body) took the plane form.
pub fn slow_mark() {
    UNIT_SLOW.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// `n` unit runs took the four-state form (a guarded cluster's slow branch counts all its dual units).
pub fn unit_slow(n: u64) {
    UNIT_SLOW.fetch_add(n, std::sync::atomic::Ordering::Relaxed);
}

/// `n` unit runs took the X-free form.
pub fn unit_fast(n: u64) {
    UNIT_FAST.fetch_add(n, std::sync::atomic::Ordering::Relaxed);
}

pub fn cl_enter() {
    UNIT_FAST.store(0, std::sync::atomic::Ordering::Relaxed);
    UNIT_SLOW.store(0, std::sync::atomic::Ordering::Relaxed);
}

/// End of a run of cluster `c`.
pub fn cl_leave(c: usize) {
    use std::sync::atomic::Ordering::Relaxed;
    let i = (c & (NCL - 1)) * 2;
    CL_HITS[i].fetch_add(UNIT_FAST.load(Relaxed), Relaxed);
    CL_HITS[i + 1].fetch_add(UNIT_SLOW.load(Relaxed), Relaxed);
}

/// The counters at the start of the current and of the previous epoch (the recorder's window is the previous epoch plus the current
/// one, so the window counts are the runs since the PREVIOUS snapshot), and per boundary the (fast, slow) totals of the epoch that ended.
#[derive(Default)]
struct ClSnaps {
    cur: Vec<u64>,
    prev: Vec<u64>,
    epochs: Vec<(u64, u64)>,
}
static CL_SNAPS: Mutex<Option<ClSnaps>> = Mutex::new(None);

fn cl_snapshot() {
    use std::sync::atomic::Ordering::Relaxed;
    let now: Vec<u64> = CL_HITS.iter().map(|c| c.load(Relaxed)).collect();
    let mut g = CL_SNAPS.lock().unwrap_or_else(|e| e.into_inner());
    let sn = g.get_or_insert_with(Default::default);
    let (mut f, mut s) = (0u64, 0u64);
    for (i, v) in now.iter().enumerate() {
        let d = v - sn.cur.get(i).copied().unwrap_or(0);
        if i % 2 == 0 {
            f += d;
        } else {
            s += d;
        }
    }
    sn.epochs.push((f, s));
    sn.prev = std::mem::replace(&mut sn.cur, now);
}

fn cl_lines(out: &mut String) {
    use std::sync::atomic::Ordering::Relaxed;
    let g = CL_SNAPS.lock().unwrap_or_else(|e| e.into_inner());
    let base = |i: usize| g.as_ref().and_then(|s| s.prev.get(i).copied()).unwrap_or(0);
    for c in 0..NCL {
        let (f, s) = (
            CL_HITS[2 * c].load(Relaxed),
            CL_HITS[2 * c + 1].load(Relaxed),
        );
        if f + s > 0 {
            out.push_str(&format!("C\t{c}\t{f}\t{s}\n"));
            let (wf, ws) = (f - base(2 * c), s - base(2 * c + 1));
            if wf + ws > 0 {
                out.push_str(&format!("W\t{c}\t{wf}\t{ws}\n"));
            }
        }
    }
    if let Some(sn) = g.as_ref() {
        for (m, (f, s)) in sn.epochs.iter().enumerate() {
            out.push_str(&format!("E\t{m}\t{f}\t{s}\n"));
        }
    }
}

fn dump() {
    let Some(cfg) = cfg() else { return };
    let g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(st) = g.as_ref() else { return };
    let mut text = render(st, cfg.every);
    cl_lines(&mut text);
    unit_lines(&mut text);
    let _ = std::fs::write(&cfg.out, text);
}

/// The file text for the state `st` is only reachable through [`tick`]; this renders the records of a hand-made state
/// for the tests of the reader (`carc-codegen-native`'s `XRegion`).
#[doc(hidden)]
pub fn render_test_file(
    names: &'static [XVar],
    flags_bits: &[(u32, bool, bool, bool)],
    samples: u64,
) -> String {
    let n = names
        .iter()
        .map(|v| v.bit)
        .max()
        .map_or(0, |b| b as usize / 64 + 1);
    let mut st = State {
        samples,
        vars: Some(names),
        cur: vec![0; n],
        prev_epoch: vec![0; n],
        since_clear: vec![0; n],
        last: vec![0; n],
        ..Default::default()
    };
    for &(b, a, bb, f) in flags_bits {
        let w = (b >> 6) as usize;
        if a {
            st.cur[w] |= 1 << (b & 63);
        }
        if bb {
            st.since_clear[w] |= 1 << (b & 63);
        }
        if f {
            st.last[w] |= 1 << (b & 63);
        }
    }
    render(&st, 1)
}
