// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The X region of a design: the state variables that hold an unknown bit in the steady state of a training run
//! (lane v10-xres, `docs/spikes/v10-xres.md`, `docs/design/fourstate-tiers.md` section 3).
//!
//! The recorder is `carcilator_rt::native::xres` (compiled into the model only with `--cfg carc_xres`; it writes the
//! file named by `CARC_XRES_OUT` at exit). This module reads that file ([`XRegion::parse`], [`XRegion::load`]),
//! maps it onto the variables of the plan being generated ([`XRegion::map`]) and answers [`is_x_region`] for the
//! tiered code generator. `CARC_XRES_IN=<file>` feeds it by hand at generation time; [`set_xregion`] feeds it from code
//! (the self-profile flow).
//!
//! The identity of a variable is its hierarchical name (and, for an array, the element range), never a layout offset,
//! so a file recorded from one generation applies to the next. A variable the file does not mention counts as X
//! (conservative: its readers are hot).

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::rc::Rc;

/// Which window of the training run decides membership (the flags of the file).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Window {
    /// an unknown bit at any sample of the second half of the run
    #[default]
    SecondHalf,
    /// an unknown bit at any sample since an X-present bit last fell
    SinceClear,
    /// an unknown bit in the last sample
    Final,
}

impl Window {
    fn mask(self) -> u8 {
        match self {
            Window::SecondHalf => 1,
            Window::SinceClear => 2,
            Window::Final => 4,
        }
    }
}

/// One recorded variable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct XEntry {
    /// bit 0: second half, bit 1: since the last clear, bit 2: final
    pub flags: u8,
    /// logical width (of one element for an array)
    pub width: u32,
    /// element count of an array, 0 for a scalar
    pub len: u32,
    /// OR of the unknown plane over the window, limbs least significant first; empty = only the flag is known (all bits)
    pub mask: Vec<u64>,
    /// elements with an unknown bit (inclusive ranges); `None` = unknown (all elements) or not an array
    pub elems: Option<Vec<(u32, u32)>>,
}

/// The header line of a recording.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct XHeader {
    pub samples: u64,
    pub every: u64,
    pub last_clear: u64,
    pub quiet: u64,
    pub window_start: u64,
    pub vars: u64,
    pub names: u64,
}

/// A recording: per variable name, what the training run saw.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct XRegion {
    pub header: XHeader,
    pub vars: HashMap<String, XEntry>,
    /// Lane v10-hotsel: cluster number -> (runs that took the X-free branch, runs of the guarded slow branch) in the recorded run
    pub clusters: std::collections::BTreeMap<usize, (u64, u64)>,
    /// Lane v10-formsel: unit key (`def << 17 | unit`) -> (runs of the X-free body, runs of the four-state body) in the recorded run
    pub units: std::collections::BTreeMap<u32, (u64, u64)>,
    /// Lane v11: the scalars that were unknown in every bit at every sample of the window (`F` records): constant all-X state
    pub full: std::collections::BTreeSet<String>,
    /// Lane v11: the scalars whose unknown plane was the same non-zero value at every plane scan of the window and whose X-present
    /// bit was set at every sample (`K` records): name -> the plane, big-endian hex
    pub kplane: std::collections::BTreeMap<String, String>,
}

/// What mapping a recording onto a plan found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct XMapStats {
    /// variables of the plan with an X-present bit
    pub total: usize,
    /// of them in the X region
    pub region: usize,
    /// of them the recording does not mention (counted as X)
    pub unknown: usize,
    /// bits of the plan's variables, and of the X-region ones (an array counts every element)
    pub bits_total: u64,
    pub bits_region: u64,
}

fn hex_limbs(s: &str) -> Result<Vec<u64>, String> {
    if s == "*" {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    let b = s.as_bytes();
    let mut end = b.len();
    while end > 0 {
        let start = end.saturating_sub(16);
        let part = std::str::from_utf8(&b[start..end]).map_err(|e| e.to_string())?;
        out.push(u64::from_str_radix(part, 16).map_err(|e| format!("bad mask {s:?}: {e}"))?);
        end = start;
    }
    while out.last() == Some(&0) {
        out.pop();
    }
    Ok(out)
}

fn limbs_hex(m: &[u64]) -> String {
    let mut n = m.len();
    while n > 0 && m[n - 1] == 0 {
        n -= 1;
    }
    if n == 0 {
        return "0".into();
    }
    let mut s = format!("{:x}", m[n - 1]);
    for l in m[..n - 1].iter().rev() {
        s.push_str(&format!("{l:016x}"));
    }
    s
}

impl XRegion {
    /// Read a recording (the text of `CARC_XRES_OUT`).
    pub fn parse(text: &str) -> Result<XRegion, String> {
        let mut lines = text.lines();
        if lines.next() != Some("carc-xres 1") {
            return Err("not a carc-xres 1 file".into());
        }
        let mut r = XRegion::default();
        let head = lines.next().ok_or("missing header line")?;
        for kv in head.split(' ') {
            let (k, v) = kv
                .split_once('=')
                .ok_or_else(|| format!("bad header field {kv:?}"))?;
            let n = |r: u32| u64::from_str_radix(v, r).map_err(|e| format!("header {k}: {e}"));
            match k {
                "samples" => r.header.samples = n(10)?,
                "every" => r.header.every = n(10)?,
                "last_clear" => r.header.last_clear = n(10)?,
                "quiet" => r.header.quiet = n(10)?,
                "window_start" => r.header.window_start = n(10)?,
                "vars" => r.header.vars = n(10)?,
                "names" => r.header.names = n(16)?,
                _ => {}
            }
        }
        for l in lines {
            let f: Vec<&str> = l.split('\t').collect();
            let flags = |s: &str| u8::from_str_radix(s, 16).map_err(|e| format!("{l:?}: {e}"));
            let num = |s: &str| s.parse::<u32>().map_err(|e| format!("{l:?}: {e}"));
            let (name, e) = match f.as_slice() {
                ["V", fl, qw, name, mask] => (
                    *name,
                    XEntry {
                        flags: flags(fl)?,
                        width: num(qw)?,
                        len: 0,
                        mask: hex_limbs(mask)?,
                        elems: None,
                    },
                ),
                ["A", fl, qw, len, name, mask, ranges] => {
                    let elems = if *ranges == "*" {
                        None
                    } else {
                        let mut v = Vec::new();
                        for r in ranges.split(',').filter(|r| !r.is_empty()) {
                            let (a, b) = r
                                .split_once('-')
                                .ok_or_else(|| format!("{l:?}: bad range"))?;
                            v.push((num(a)?, num(b)?));
                        }
                        Some(v)
                    };
                    (
                        *name,
                        XEntry {
                            flags: flags(fl)?,
                            width: num(qw)?,
                            len: num(len)?,
                            mask: hex_limbs(mask)?,
                            elems,
                        },
                    )
                }
                ["W" | "E", ..] => continue,
                ["F", name] => {
                    r.full.insert((*name).to_string());
                    continue;
                }
                ["K", name, plane] => {
                    r.kplane.insert((*name).to_string(), (*plane).to_string());
                    continue;
                }
                ["U", k, fast, slow] => {
                    let n = |s: &str| s.parse::<u64>().map_err(|e| format!("{l:?}: {e}"));
                    let e = r.units.entry(n(k)? as u32).or_default();
                    e.0 += n(fast)?;
                    e.1 += n(slow)?;
                    continue;
                }
                ["C", c, fast, slow] => {
                    let n = |s: &str| s.parse::<u64>().map_err(|e| format!("{l:?}: {e}"));
                    let e = r.clusters.entry(n(c)? as usize).or_default();
                    e.0 += n(fast)?;
                    e.1 += n(slow)?;
                    continue;
                }
                _ => return Err(format!("bad record {l:?}")),
            };
            // two variables of one name (a generate scope that repeats): the union
            match r.vars.get_mut(name) {
                Some(o) => {
                    o.flags |= e.flags;
                    o.mask = if o.mask.is_empty() || e.mask.is_empty() {
                        Vec::new()
                    } else {
                        let mut m = o.mask.clone();
                        if m.len() < e.mask.len() {
                            m.resize(e.mask.len(), 0);
                        }
                        for (a, b) in m.iter_mut().zip(&e.mask) {
                            *a |= *b;
                        }
                        m
                    };
                    o.elems = None;
                }
                None => {
                    r.vars.insert(name.to_string(), e);
                }
            }
        }
        Ok(r)
    }

    /// Read the recording in `path`.
    pub fn load(path: &Path) -> Result<XRegion, String> {
        let t = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        XRegion::parse(&t)
    }

    /// The recording as text (the format the recorder writes; `parse(to_text())` is the identity).
    pub fn to_text(&self) -> String {
        let h = &self.header;
        let mut out = format!(
            "carc-xres 1\nsamples={} every={} last_clear={} quiet={} window_start={} vars={} names={:x}\n",
            h.samples, h.every, h.last_clear, h.quiet, h.window_start, h.vars, h.names
        );
        let mut names: Vec<&String> = self.vars.keys().collect();
        names.sort();
        for n in names {
            let e = &self.vars[n];
            let mask = if e.mask.is_empty() {
                "*".to_string()
            } else {
                limbs_hex(&e.mask)
            };
            if e.len == 0 {
                out.push_str(&format!("V\t{:x}\t{}\t{n}\t{mask}\n", e.flags, e.width));
            } else {
                let rs = match &e.elems {
                    None => "*".to_string(),
                    Some(v) => v
                        .iter()
                        .map(|(a, b)| format!("{a}-{b}"))
                        .collect::<Vec<_>>()
                        .join(","),
                };
                out.push_str(&format!(
                    "A\t{:x}\t{}\t{}\t{n}\t{mask}\t{rs}\n",
                    e.flags, e.width, e.len
                ));
            }
        }
        for (c, (f, s)) in &self.clusters {
            out.push_str(&format!("C\t{c}\t{f}\t{s}\n"));
        }
        for (k, (f, s)) in &self.units {
            out.push_str(&format!("U\t{k}\t{f}\t{s}\n"));
        }
        for (n, k) in &self.kplane {
            out.push_str(&format!("K\t{n}\t{k}\n"));
        }
        for n in &self.full {
            out.push_str(&format!("F\t{n}\n"));
        }
        out
    }

    /// Is the variable `name` in the X region for `window`? `None`: the recording does not mention it.
    pub fn is_x(&self, name: &str, window: Window) -> Option<bool> {
        self.vars.get(name).map(|e| e.flags & window.mask() != 0)
    }

    /// Map the recording onto a plan: `vars` are (variable index, name, logical width, element count or 0).
    pub fn map(&self, vars: &[(usize, &str, u32, u32)], window: Window) -> XPlanMap {
        let mut m = XPlanMap {
            window,
            region: BTreeSet::new(),
            unknown: BTreeSet::new(),
            stats: XMapStats::default(),
            names: HashMap::new(),
            rec: None,
        };
        for &(v, name, w, len) in vars {
            m.names.insert(v, name.to_string());
            let bits = u64::from(w) * u64::from(len.max(1));
            m.stats.total += 1;
            m.stats.bits_total += bits;
            match self.vars.get(name) {
                None => {
                    m.unknown.insert(v);
                    m.region.insert(v);
                    m.stats.unknown += 1;
                    m.stats.region += 1;
                    m.stats.bits_region += bits;
                }
                Some(e) if e.flags & window.mask() != 0 => {
                    m.region.insert(v);
                    m.stats.region += 1;
                    m.stats.bits_region += region_bits(e, bits);
                }
                Some(_) => {}
            }
        }
        m
    }
}

/// Bits of an X-region entry: the set bits of the unknown mask, times the elements that had one.
fn region_bits(e: &XEntry, all: u64) -> u64 {
    let per = if e.mask.is_empty() {
        u64::from(e.width)
    } else {
        e.mask.iter().map(|x| u64::from(x.count_ones())).sum()
    };
    if e.len == 0 {
        return per;
    }
    match &e.elems {
        None => all,
        Some(r) => r.iter().map(|(a, b)| u64::from(b - a + 1)).sum::<u64>() * per,
    }
}

/// A recording mapped onto the variables of one plan.
#[derive(Clone, Debug)]
pub struct XPlanMap {
    pub window: Window,
    /// variable indices in the X region (the unknown ones included)
    pub region: BTreeSet<usize>,
    /// variable indices the recording did not mention
    pub unknown: BTreeSet<usize>,
    pub stats: XMapStats,
    /// variable index -> hierarchical name (lane v10-fine: per-bit queries of the recording)
    pub names: HashMap<usize, String>,
    /// the recording itself (set by [`map_plan`])
    pub rec: Option<Rc<XRegion>>,
}

thread_local! {
    /// The recording to apply to the next plan (`set_xregion`, else `CARC_XRES_IN`).
    static XREGION: RefCell<Option<Rc<XRegion>>> = const { RefCell::new(None) };
    /// The mapping of the plan being generated.
    static XMAP: RefCell<Option<XPlanMap>> = const { RefCell::new(None) };
}

/// Feed a recording to the generator (this thread): the next generation maps it onto its variables. `None` removes it.
pub fn set_xregion(r: Option<XRegion>) {
    XREGION.with(|c| *c.borrow_mut() = r.map(Rc::new));
    XMAP.with(|c| *c.borrow_mut() = None);
}

/// The window the generator uses (`CARC_XRES_WINDOW=half|clear|final`, default [`Window::default`]).
fn window_from_env() -> Window {
    match std::env::var("CARC_XRES_WINDOW").as_deref() {
        Ok("clear") => Window::SinceClear,
        Ok("final") => Window::Final,
        _ => Window::default(),
    }
}

/// Map the recording (`set_xregion`, else the file `CARC_XRES_IN`) onto the variables of the plan being generated:
/// (variable index, name, logical width, element count or 0). Prints the sizes with `CARC_NATIVE_LOG`.
pub(crate) fn map_plan(vars: &[(usize, &str, u32, u32)]) {
    let r = XREGION.with(|c| c.borrow().clone()).or_else(|| {
        let p = std::env::var_os("CARC_XRES_IN").filter(|v| !v.is_empty())?;
        match XRegion::load(Path::new(&p)) {
            Ok(r) => Some(Rc::new(r)),
            Err(e) => {
                eprintln!("%Warning: carc-native: CARC_XRES_IN: {e}; no X region");
                None
            }
        }
    });
    let m = r.map(|r| {
        let mut m = r.map(vars, window_from_env());
        m.rec = Some(r.clone());
        m
    });
    if let (Some(m), true) = (&m, std::env::var_os("CARC_NATIVE_LOG").is_some()) {
        eprintln!(
            "carc-native: x region ({:?}): {} of {} variables ({} unrecorded, counted as X), {} of {} bits",
            m.window,
            m.stats.region,
            m.stats.total,
            m.stats.unknown,
            m.stats.bits_region,
            m.stats.bits_total
        );
    }
    XMAP.with(|c| *c.borrow_mut() = m);
}

/// The recording to apply (`set_xregion`, else the file `CARC_XRES_IN`).
fn recording() -> Option<Rc<XRegion>> {
    XREGION.with(|c| c.borrow().clone()).or_else(|| {
        ENV_REC.with(|c| {
            c.borrow_mut()
                .get_or_insert_with(|| {
                    let p = std::env::var_os("CARC_XRES_IN").filter(|v| !v.is_empty())?;
                    XRegion::load(Path::new(&p)).ok().map(Rc::new)
                })
                .clone()
        })
    })
}

/// Lane v10-hotsel: the per-cluster run counts of the recording (cluster -> (fast, slow)); empty when there is no recording or it
/// has none (a recorder of an older generation).
pub(crate) fn cluster_counts() -> std::collections::BTreeMap<usize, (u64, u64)> {
    recording().map(|r| r.clusters.clone()).unwrap_or_default()
}

/// Lane v10-formsel: the share (percent, rounded down) of the recorded runs of unit `name` (`u<def>_<unit>`) that took the X-free body;
/// `None` when the recording has no run of it (or no unit records).
pub(crate) fn unit_clean_pct(name: &str) -> Option<u64> {
    let k = unit_key(name)?;
    let r = recording()?;
    let (f, s) = *r.units.get(&k)?;
    (f + s > 0).then(|| f * 100 / (f + s))
}

/// Lane v10-mixform: the recorded (X-free runs, slow runs) of unit `name` (`u<def>_<unit>`); `None` when the recording has no record of it.
pub(crate) fn unit_counts(name: &str) -> Option<(u64, u64)> {
    let k = unit_key(name)?;
    recording()?.units.get(&k).copied()
}

/// The number of per-unit records of the loaded recording.
pub(crate) fn unit_record_count() -> usize {
    recording().map_or(0, |r| r.units.len())
}

/// The recorder's key of unit `name` (`u<def>_<unit>`): `def << 17 | unit` (`None` for def >= 128 or unit >= 131072).
pub(crate) fn unit_key(name: &str) -> Option<u32> {
    let (d, u) = name.strip_prefix('u')?.split_once('_')?;
    let (d, u): (u32, u32) = (d.parse().ok()?, u.parse().ok()?);
    // no key (no per-unit record) beyond the table's range, rather than two units sharing one counter
    (d < 128 && u < 0x20000).then_some(d << 17 | u)
}

/// The mapping of the plan being generated, when a recording is loaded.
pub fn xmap_stats() -> Option<XMapStats> {
    XMAP.with(|c| c.borrow().as_ref().map(|m| m.stats.clone()))
}

/// The X-region variable indices of the plan being generated (lane v10-light, `CARC_CEIL_REGION`): `None` when `want` is off or no
/// recording is loaded.
pub(crate) fn region_ids_if(want: bool) -> Option<std::collections::HashSet<u32>> {
    if !want {
        return None;
    }
    XMAP.with(|c| {
        c.borrow()
            .as_ref()
            .map(|m| m.region.iter().map(|&v| v as u32).collect())
    })
}

/// What the recording says about variable `v` of the plan being generated: (name, entry). `None` without a recording or for a
/// variable it does not mention.
pub(crate) fn var_entry(v: usize) -> Option<(String, XEntry)> {
    XMAP.with(|c| {
        let c = c.borrow();
        let m = c.as_ref()?;
        let n = m.names.get(&v)?;
        let e = m.rec.as_ref()?.vars.get(n)?;
        Some((n.clone(), e.clone()))
    })
}

thread_local! {
    /// The recording read by name before the plan is mapped (the cluster planner runs earlier than `map_plan`).
    static ENV_REC: RefCell<Option<Option<Rc<XRegion>>>> = const { RefCell::new(None) };
}

/// Lane v10-eh2t: is the variable `name` in the recorded X region (`set_xregion`, else the file `CARC_XRES_IN`)? `None` without a
/// recording. A variable the recording does not mention counts as X, as in [`XRegion::map`].
pub(crate) fn recorded_x_name(name: &str) -> Option<bool> {
    let r = recording()?;
    Some(r.is_x(name, window_from_env()).unwrap_or(true))
}

/// Lane v11-xsub: the constant unknown plane the recording saw for variable `v` (`K` record; big-endian hex), if any.
pub(crate) fn kplane_of(v: usize) -> Option<String> {
    XMAP.with(|c| {
        let c = c.borrow();
        let m = c.as_ref()?;
        let n = m.names.get(&v)?;
        m.rec.as_ref()?.kplane.get(n).cloned()
    })
}

/// Is a recording mapped onto the plan being generated?
pub(crate) fn has_map() -> bool {
    XMAP.with(|c| c.borrow().is_some())
}

/// Is variable `v` (an index into the top definition's variables) in the X region? With no recording loaded every
/// variable is (the generator then has nothing to specialise: tier G everywhere).
pub(crate) fn is_x_region(v: usize) -> bool {
    XMAP.with(|c| c.borrow().as_ref().is_none_or(|m| m.region.contains(&v)))
}

/// Does the generated source contain the recorder (`#[cfg(carc_xres)]` items)? Only when something will compile it with the cfg: the
/// regeneration from the X region (`CARC_XRES_REGEN`), a saved recording (`CARC_XRES_SAVE`), `CARC_XRES_REC=1`, or a caller's own
/// `--cfg carc_xres` in `RUSTFLAGS`. Otherwise it is bytes rustc parses for nothing (VeeR-EH1: 0.6 MB of functions and a table).
pub fn recorder_wanted() -> bool {
    let on = |k: &str| std::env::var_os(k).is_some_and(|v| !v.is_empty() && v != "0");
    on("CARC_XRES_REGEN")
        || crate::tiers_auto_mode().is_some()
        || on("CARC_XRES_SAVE")
        || on("CARC_XRES_REC")
        || std::env::var("RUSTFLAGS").is_ok_and(|f| f.contains("carc_xres"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "carc-xres 1\nsamples=100 every=8 last_clear=3 quiet=97 window_start=32 vars=4 names=abc\n\
A\t7\t8\t4\tmem\tf0\t0-1,3-3\n\
V\t0\t1\ttb.clean\t0\n\
V\t4\t70\ttb.wide\t20000000000000000\n\
V\t3\t4\ttb.half\t*\n";

    #[test]
    fn a_recording_round_trips() {
        let r = XRegion::parse(FILE).unwrap();
        assert_eq!(r.header.samples, 100);
        assert_eq!(r.header.names, 0xabc);
        assert_eq!(r.vars.len(), 4);
        assert_eq!(r.vars["tb.wide"].mask, vec![0, 2]);
        assert_eq!(r.vars["mem"].elems, Some(vec![(0, 1), (3, 3)]));
        assert!(r.vars["tb.half"].mask.is_empty());
        let t = r.to_text();
        assert_eq!(XRegion::parse(&t).unwrap(), r);
    }

    /// Lane v10-hotsel: `C` records (cluster, fast unit runs, slow unit runs) are read and written back; `W` / `E` records are skipped.
    #[test]
    fn cluster_run_counts_round_trip() {
        let text = format!("{FILE}C\t3\t10\t90\nC\t3\t1\t1\nC\t7\t0\t5\nW\t3\t4\t4\nE\t0\t9\t9\n");
        let r = XRegion::parse(&text).unwrap();
        assert_eq!(r.clusters.len(), 2);
        assert_eq!(r.clusters[&3], (11, 91), "records of one cluster add up");
        assert_eq!(r.clusters[&7], (0, 5));
        assert_eq!(XRegion::parse(&r.to_text()).unwrap(), r);
        assert!(XRegion::parse(&format!("{FILE}C\t3\tx\t1\n")).is_err());
    }

    /// Lane v10-formsel: `U` records (unit key, X-free runs, four-state runs) round-trip and give the clean share of a unit by name.
    #[test]
    fn unit_run_counts_round_trip() {
        let text = format!("{FILE}U\t{}\t90\t10\nU\t5\t0\t7\n", 2 << 17 | 9);
        let r = XRegion::parse(&text).unwrap();
        assert_eq!(r.units[&(2 << 17 | 9)], (90, 10));
        assert_eq!(unit_key("u2_9"), Some(2 << 17 | 9));
        assert_eq!(unit_key("dc3"), None);
        assert_eq!(XRegion::parse(&r.to_text()).unwrap(), r);
    }

    #[test]
    fn membership_follows_the_window_and_unknown_names_count_as_x() {
        let r = XRegion::parse(FILE).unwrap();
        assert_eq!(r.is_x("tb.clean", Window::SecondHalf), Some(false));
        assert_eq!(r.is_x("tb.wide", Window::SecondHalf), Some(false));
        assert_eq!(r.is_x("tb.wide", Window::Final), Some(true));
        assert_eq!(r.is_x("tb.half", Window::SinceClear), Some(true));
        assert_eq!(r.is_x("nope", Window::Final), None);
        let plan = [
            (0, "tb.clean", 1, 0),
            (1, "tb.half", 4, 0),
            (2, "mem", 8, 4),
            (3, "new_var", 2, 0),
        ];
        let m = r.map(&plan, Window::SecondHalf);
        assert_eq!(m.region.iter().copied().collect::<Vec<_>>(), vec![1, 2, 3]);
        assert_eq!(m.unknown.iter().copied().collect::<Vec<_>>(), vec![3]);
        assert_eq!(m.stats.total, 4);
        assert_eq!(m.stats.region, 3);
        // half: 4 bits; mem: 3 elements x 4 mask bits; new_var: 2 bits
        assert_eq!(m.stats.bits_region, 4 + 12 + 2);
        set_xregion(Some(r));
        map_plan(&plan);
        assert!(!is_x_region(0));
        assert!(is_x_region(2));
        set_xregion(None);
        map_plan(&plan);
        assert!(is_x_region(0), "no recording: everything is X");
    }

    #[test]
    fn a_bad_file_is_an_error() {
        assert!(XRegion::parse("nope").is_err());
        assert!(XRegion::parse("carc-xres 1\nsamples=1\nV\tzz\t1\t1\tx\t0\n").is_err());
    }
}
