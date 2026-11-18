// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Shared four-state unit bodies (lane v9-sshare).
//!
//! A flattened design holds the same RTL in many instances: XuanTie-C906 emits 43 120 four-state unit bodies `u<d>_<u>_s`, and
//! once the names of the state fields they address, the numbers of their local values, the bit of the X-present bitmap they
//! set and their integer constants are set aside, only 4 500 of them differ. Verilator emits one function per module and
//! passes the instance; the flattened text carries a copy per instance, and the slow path (which runs wherever an unknown bit
//! is present, 19 % of the cycles of C906) executes 200 KB of copies against a 1 MB L2.
//!
//! This pass runs on the whole text after the state is split (`s.g<N>.qv<V>` fields are known with their types) and before the
//! crates are cut. Per `_s` function of the form `fn u<d>_<u>_s(s: &mut D<k>)` it
//!
//! * replaces every state field of the body (`s.g<N>.<f>`, `s.<f>`) by `(*sh_p<i>)`, a pointer the shared function computes
//!   from the byte offset of the field (`offset_of!`), the same offset for every field at the same position of the key;
//! * replaces the integer literals that carry a type suffix, the bit of the bitmap (`xbp(s, N, ..)`, `xbc(s, N)`,
//!   `s.xb[N] & M`) and the callee of a call `xaa<N>(s)` / `xat<N>(s)` by entries of two tables;
//! * renames the locals declared by `let` that end in digits (`v12`) by order of declaration.
//!
//! Bodies that are the same text after that are one function `shs<K>(s, &T, &C)`; each unit keeps its name as a one-statement
//! `#[inline(always)]` function holding its tables (`static T: [u32; N]` offsets and bits, `static K: [u64; L]` literals, `static C:
//! [fn(&mut D<k>); M]` callees) that calls it, so no caller changes. Nothing else in the text moves. Bodies with a string, a char, a
//! literal pattern or a `const`/`static` item keep their literals; a body alone in its class is left as it was, and so is a body shorter
//! than [`S_MIN_BYTES`]. The pass applies to designs of at least [`MIN_BYTES`] of generated source (C906 113 MB, EH2 98 MB, BlackParrot 63 MB: executed
//! `_s` footprint 250 KB of 64-byte lines -> 137 KB; E902 31 MB, EH1 asic 38 MB and EL2 48 MB fit the L2 and pay the call instead, +1.9 / +5.1 / +6.9 % cycles).
//! `CARC_NO_SSHARE=1` (generation time) turns the pass off; `CARC_SSHARE_MIN=<bytes>` is the size of generated source from which it applies (default [`MIN_BYTES`]);
//! `CARC_SSHARE_ARGS=1` passes the values as arguments of a tail call instead of tables (measured not better);
//! `CARC_SSHARE_S_MIN=<bytes>` leaves the bodies shorter than this alone; `CARC_SSHARE_UNSAFE=1` (test only) makes every unit of a class pass the table of the first one, which breaks the result.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;

/// Distinct bytes of four-state body source ([`Footprint::s_unique`]) from which the pass applies (`CARC_SSHARE_FP_MIN=<bytes>`).
///
/// The pass pays when the executed `_s` code outgrows the 1 MB L2 and sharing brings it back under; the call and the table loads cost 15 %
/// more instructions and only a footprint over the L2 gets them back (cyclic sweeps of code larger than the cache get no LRU hits). The
/// size of the whole generated source stood for that footprint (49 MB, lane v9-vtx), a cliff 1.9 % from EL2 and 2.8 % from Vortex that two
/// unrelated generator changes crossed (v9-dom). The quantity read from the text itself, `s_unique` = bytes of all four-state bodies minus
/// what sharing removes (a class of n identical bodies keeps one), separates the measured designs with a 12.6 % gap:
///
/// | design (gen-only, `CARC_NATIVE_LOG`)  | source MB | `_s` bytes MB | in classes MB | kept by classes MB | `s_unique` MB | pass |
/// |---------------------------------------|----------:|--------------:|--------------:|-------------------:|--------------:|------|
/// | E902 (+1.9 % cycles)                  | 33.83 | 10.68 |  7.95 | 0.26 | 2.99 | off |
/// | EH1 asic (+5.1 %)                     | 37.46 |  9.91 |  6.22 | 0.69 | 4.37 | off |
/// | EL2 (+6.9 %)                          | 47.40 | 13.34 |  9.37 | 0.59 | **4.56** | off |
/// | **Vortex mini (-10.4 %)**             | 50.37 | 15.37 | 11.31 | 1.11 | **5.17** | on |
/// | BlackParrot 1x1 (-3.5 %)              | 62.85 | 14.65 |  9.19 | 1.06 | 6.52 | on |
/// | EH2 asic (-3 to -31 %)                | 104.1 | 29.75 | 23.04 | 2.07 | 8.78 | on |
/// | C906 (-3 to -31 %)                    | 117.2 | 33.34 | 22.18 | 1.10 | 12.26 | on |
///
/// The threshold is the middle of the gap (4.56 .. 5.17 MB). EL2 would have to grow 6.6 % and Vortex shrink 6.0 % to flip (the size rule: 1.9 % and
/// 2.8 %). The other candidates (`docs/spikes/v9-shsz.md`): all `_s` bytes has a 9.8 % gap, bytes in classes, bytes saved and the replicated
/// ratio overlap, the bytes kept by classes has a 53 % gap on the seven but puts EH1 hiperf (0.80 MB) and E906 (0.69 MB) among the designs
/// that must stay on, with the same value as EH1 asic (0.69 MB, off).
pub(crate) const MIN_UNIQUE_BYTES: usize = 4_860_000;

/// Distinct bytes of four-state body source ([`Footprint::s_unique`]) from which the clocked arms `cra<w>_<b>` are shared too
/// (`CARC_SSHARE_ARMS_MIN=<bytes>`, `0` = whenever the pass is on; lane v9-armeh).
///
/// A shared arm pays the table loads, an indirect call per slow-path unit and bounds-checked table indices on every run, and its branches
/// (reset tests, change tests) are one set for every instance, so their outcomes alias in the predictor. It pays back when the executed code
/// outgrows the L2: XuanTie-C906 memcpy (`s_unique` 12.3 MB) 8.50 -> 8.86 G cycles without it (+4 %, instructions -8 %); VeeR-EH2 default dhry
/// (8.06 MB, X-light, hot arms of a few units) goes the other way: 32.67 G cycles shared -> 29.78 G unshared (-8.8 %, instructions -2.0 %,
/// branch misses -23 %). `s_unique` of EH2 asic is 8.78 MB, so the threshold sits in the gap to C906 (`docs/spikes/v9-armeh.md`).
pub(crate) const ARMS_MIN_UNIQUE_BYTES: usize = 10_500_000;

/// Are the clocked arms shared for this decision? Only when the pass is on by the distinct-bytes rule and that quantity reaches
/// [`ARMS_MIN_UNIQUE_BYTES`]; the old size rule (`CARC_SSHARE_MIN`) keeps them.
pub(crate) fn arms_take_pass(d: &Decision) -> bool {
    if d.name != "distinct four-state body bytes" {
        return true;
    }
    let min: usize = std::env::var("CARC_SSHARE_ARMS_MIN")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(ARMS_MIN_UNIQUE_BYTES);
    d.quantity >= min
}

/// Generated source size from which the pass applies when the old size rule is asked for (`CARC_SSHARE_MIN=<bytes>`, e.g. `0` forces the pass).
#[cfg(test)]
pub(crate) const MIN_BYTES: usize = 49_000_000;

/// Bodies of fewer bytes of source than this stay as they are: the call, the table loads and the pointer arithmetic cost more than a short body
/// (C906 memcpy: all bodies -0.0 % cycles, bodies of 400 bytes or more -6.1 %; E902 +1.8 % either way, which the size rule leaves alone).
pub(crate) const S_MIN_BYTES: usize = 400;

/// Bytes of source a class of four-state unit bodies may save by being shared, per table entry its shared body loads, before it is left
/// unshared (lane v9-shs1). Every call of a shared body pays its table loads and pointer setup (about one instruction per entry, taken
/// at the head of the function); the text that sharing saves is `(members - 1) * body bytes`. A class of two members with a 29 KB body and
/// 563 table entries saves one copy for 563 loads per call. Measured on BlackParrot 1x1 cmark (`docs/spikes/v9-shs1.md`): K = 100 leaves 217 of
/// 906 classes unshared (instructions -1.3 %), 400 leaves 566 (-4.4 %), 1600 leaves 794 (-7.0 %); the cycles stop improving between 400 and 1600.
pub(crate) const UNSHARE_K: usize = 400;

/// The same for the bodies replicated per instance of [`Cfg::insts`].
pub(crate) const I_MIN_BYTES: usize = 200;

/// Generated source size from which the units and clusters of replicated instances are shared too (`CARC_SSHARE_INST_MIN=<bytes>`), when
/// they are asked for ([`inst_opt_in`]).
///
/// Sharing them costs 14 % instructions and, below the point where the executed code outgrows the L2 *per instance*, cycles: **BlackParrot 1x1
/// (62.6 MB) 37.9 -> 46.2 G cycles (+22 %)**; BlackParrot 2x2 has 557 MB of source and 4x4 2.0 GB, 16 tiles of one module that execute the same
/// code at the same time (`docs/spikes/v9-bp16.md`). 256 MiB is between the 1x1 and the 2x2.
pub(crate) const INST_MIN_BYTES: usize = 268_435_456;

/// The sharing of the bodies of replicated instances is **off unless `CARC_SSHARE_INST=1`**: measured on BlackParrot 2x2 it saves 13-16 % of the
/// instruction fetches that miss the L2 and costs 3-5 % instructions, which is no gain in cycles (`docs/spikes/v9-bp16.md`, section 4).
pub(crate) fn inst_opt_in() -> bool {
    std::env::var("CARC_SSHARE_INST").is_ok_and(|v| v != "0" && !v.is_empty())
}

/// What decided whether the pass applies.
#[derive(Debug, Clone)]
pub(crate) struct Decision {
    pub on: bool,
    /// The quantity that was compared, its name and the threshold.
    pub quantity: usize,
    pub name: &'static str,
    pub threshold: usize,
}

/// Is the pass on for `src` (the generated source before the shared bodies)? Reads the four-state bodies of the text: [`MIN_UNIQUE_BYTES`].
///
/// `CARC_NO_SSHARE=1` turns it off; `CARC_SSHARE_MIN=<bytes>` applies the old rule (generated source of at least this many bytes) instead;
/// `CARC_SSHARE_FP_MIN=<bytes>` is the threshold of `s_unique`.
pub(crate) fn decide(src: &str, cfg: &Cfg) -> Decision {
    let src_len = src.len();
    // lane v10-tiers2: the tier-S twins need each unit's own four-state body (no table-indirected `shs`)
    if std::env::var_os("CARC_NO_SSHARE").is_some() || crate::tiers::active() {
        return Decision {
            on: false,
            quantity: 0,
            name: "CARC_NO_SSHARE",
            threshold: 0,
        };
    }
    if let Some(min) = std::env::var("CARC_SSHARE_MIN")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
    {
        return Decision {
            on: size_takes_pass(src_len, min),
            quantity: src_len,
            name: "source bytes (CARC_SSHARE_MIN)",
            threshold: min,
        };
    }
    let min: usize = std::env::var("CARC_SSHARE_FP_MIN")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(MIN_UNIQUE_BYTES);
    // `s_unique` is at most the size of the text: a smaller one never needs the measurement
    if src_len < min {
        return Decision {
            on: false,
            quantity: src_len,
            name: "source bytes (an upper bound of s_unique)",
            threshold: min,
        };
    }
    let fp = footprint(src, cfg);
    Decision {
        on: fp.s_unique() >= min,
        quantity: fp.s_unique(),
        name: "distinct four-state body bytes",
        threshold: min,
    }
}

/// The size rule as a pure function (the measured designs are the cases of the unit test).
pub(crate) fn size_takes_pass(src_len: usize, min: usize) -> bool {
    src_len >= min
}

/// The fast bodies `u<d>_<u>_f` of at least this many bytes of source are shared too (`CARC_SSHARE_F_MIN=<bytes>`; unset: they are not).
fn fast_min() -> Option<usize> {
    std::env::var("CARC_SSHARE_F_MIN")
        .ok()
        .and_then(|v| v.parse().ok())
}

/// The switches of one run (read from the environment once, so a test can pass its own).
#[derive(Clone, Debug)]
pub(crate) struct Cfg {
    /// The queues `s.q<N>` of the indexed writes are places too (`CARC_NO_SSHARE_Q=1`: they stay in the text, one class per queue).
    pub queues: bool,
    /// The clocked arms `cra<w>_<b>` are shared too (`CARC_NO_SSHARE_ARMS=1`: they are not).
    pub arms: bool,
    pub table: bool,
    pub s_min: usize,
    pub f_min: Option<usize>,
    /// The bodies replicated per instance are shared too: the fast, dual and plane-closed units `u<d>_<u>[_f|_qn|_qx|_q|_qc]` and the
    /// clusters `dc<N>` / `dc<N>_x` (lane v9-bp16; opt in with `CARC_SSHARE_INST=1`, [`inst_opt_in`]).
    pub insts: bool,
    /// ... and the units among them (`CARC_NO_SSHARE_INST_UNITS=1`: the clusters only).
    pub inst_units: bool,
    /// Bodies of fewer bytes than this stay in the text among those (`CARC_SSHARE_I_MIN`).
    pub i_min: usize,
    /// A class of four-state unit bodies stays unshared when the text its sharing saves, `(members - 1) * body bytes`, is at most
    /// this many bytes per table entry the shared body loads (lane v9-shs1; `CARC_NO_SHS_UNSHARE=1` or `CARC_SHS_UNSHARE_K=0`: none).
    pub unshare_k: usize,
}

impl Cfg {
    /// The switches of a run over `src_len` bytes of generated source.
    pub(crate) fn from_env(src_len: usize) -> Cfg {
        let inst_min: usize = std::env::var("CARC_SSHARE_INST_MIN")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(INST_MIN_BYTES);
        Cfg {
            queues: std::env::var_os("CARC_NO_SSHARE_Q").is_none(),
            arms: std::env::var_os("CARC_NO_SSHARE_ARMS").is_none(),
            table: std::env::var_os("CARC_SSHARE_ARGS").is_none(),
            s_min: std::env::var("CARC_SSHARE_S_MIN")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(S_MIN_BYTES),
            f_min: fast_min(),
            insts: size_takes_pass(src_len, inst_min) && inst_opt_in(),
            inst_units: std::env::var_os("CARC_NO_SSHARE_INST_UNITS").is_none(),
            i_min: std::env::var("CARC_SSHARE_I_MIN")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(I_MIN_BYTES),
            unshare_k: if std::env::var_os("CARC_NO_SHS_UNSHARE").is_some() {
                0
            } else {
                std::env::var("CARC_SHS_UNSHARE_K")
                    .ok()
                    .and_then(|v| v.parse().ok())
                    // `CARC_SSHARE_MIN` forces the pass on a small design (tests, experiments): every class is shared then
                    .unwrap_or(if std::env::var_os("CARC_SSHARE_MIN").is_some() {
                        0
                    } else {
                        UNSHARE_K
                    })
            },
        }
    }
}

/// What the pass did (for `CARC_NATIVE_LOG`).
#[derive(Default, Debug, Clone)]
pub(crate) struct Stats {
    pub units: usize,
    pub shared_units: usize,
    pub classes: usize,
    pub bytes_before: usize,
    pub bytes_after: usize,
    /// Classes left unshared by [`UNSHARE_K`].
    pub unshared_classes: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Ws,
    Comment,
    Ident,
    Num,
    Label,
    Punct,
}

#[derive(Clone, Debug)]
struct Tok<'a> {
    kind: Kind,
    text: &'a str,
}

/// Cut `src` into tokens; `None` when it holds a string or a char literal (not handled: the function is left alone).
fn lex(src: &str) -> Option<Vec<Tok<'_>>> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        let st = i;
        let kind;
        if c.is_ascii_whitespace() {
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            kind = Kind::Ws;
        } else if c == b'/' && b.get(i + 1) == Some(&b'*') {
            let end = src[i + 2..].find("*/")?;
            i += 2 + end + 2;
            kind = Kind::Comment;
        } else if (c == b'/' && b.get(i + 1) == Some(&b'/')) || c == b'"' {
            // a line comment or a string: not handled
            return None;
        } else if c == b'\'' {
            // `'l3` is a label (or a lifetime); `'x'` is a char literal
            let mut j = i + 1;
            while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_') {
                j += 1;
            }
            if j == i + 1 || b.get(j) == Some(&b'\'') {
                return None;
            }
            i = j;
            kind = Kind::Label;
        } else if c.is_ascii_alphabetic() || c == b'_' {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            kind = Kind::Ident;
        } else if c.is_ascii_digit() {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            // a fraction (`1.5`), never a range (`0..4`) or a method call (`1.max(2)`)
            if b.get(i) == Some(&b'.')
                && b.get(i + 1).is_some_and(u8::is_ascii_digit)
                && !src[st..i].starts_with("0x")
            {
                i += 1;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                    i += 1;
                }
            }
            kind = Kind::Num;
        } else {
            i += src[i..].chars().next()?.len_utf8();
            kind = Kind::Punct;
        }
        out.push(Tok {
            kind,
            text: &src[st..i],
        });
    }
    Some(out)
}

/// The state fields of the struct `D<k>` with their types, by path (`g5.qv18` through a group, `qv18` directly).
fn field_types(src: &str) -> HashMap<String, HashMap<String, String>> {
    // struct name -> field name -> type
    let mut structs: HashMap<String, Vec<(String, String)>> = HashMap::new();
    let mut cur: Option<String> = None;
    for l in src.lines() {
        if let Some(rest) = l.strip_prefix("pub struct ")
            && let Some(name) = rest.strip_suffix(" {")
            && name.starts_with('D')
            && name.len() > 1
        {
            cur = Some(name.to_string());
            structs.entry(name.to_string()).or_default();
            continue;
        }
        if l == "}" {
            cur = None;
            continue;
        }
        if let Some(c) = &cur
            && let Some(f) = l.strip_prefix("    pub ")
            && let Some((n, t)) = f.split_once(": ")
            && let Some(t) = t.strip_suffix(',')
        {
            structs
                .get_mut(c)
                .expect("opened")
                .push((n.to_string(), t.to_string()));
        }
    }
    let mut out: HashMap<String, HashMap<String, String>> = HashMap::new();
    for (name, fs) in &structs {
        // only the top structs `D<k>` (digits only)
        if !name[1..].bytes().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let mut m: HashMap<String, String> = HashMap::new();
        for (f, t) in fs {
            if let Some(g) = structs.get(t.as_str())
                && f.starts_with('g')
                && t.starts_with(name.as_str())
            {
                for (gf, gt) in g {
                    m.insert(format!("{f}.{gf}"), gt.clone());
                }
            } else {
                m.insert(f.clone(), t.clone());
            }
        }
        out.insert(name.clone(), m);
    }
    out
}

/// `CARC_NO_ARMEH_SSHARE=1` (generation time): the shared clocked arms keep the checked table indices and the branching mask test.
fn no_armeh() -> bool {
    std::env::var_os("CARC_NO_ARMEH_SSHARE").is_some()
}

/// The index `sh_t[i]` into the array `s.<a>` of a shared clocked arm, with the bound the generator knows (the table is built from the
/// same arrays, so an entry is always inside) handed to LLVM: no bounds check and no panic path per dirty/clock/bitmap word
/// (lane v9-armeh; `CARC_NO_ARMEH_SSHARE=1` restores `sh_t[i] as usize`).
fn arm_ix(a: &str, i: usize) -> String {
    if no_armeh() {
        format!("(sh_t[{i}] as usize)")
    } else {
        format!("carcilator_rt::native::quad::ix(s.{a}.len(), sh_t[{i}])")
    }
}

/// `ch & (sh_k[N] as u64)` -> `msel(ch, (sh_k[N] as u64))`: the dirty-mark mask of a changed target as a conditional move. LLVM turns
/// the `and` with a loaded mask into a branch around the load (a data-dependent branch per output in the shared arm; the unshared arm
/// with an immediate mask is branchless).
fn msel_text(text: &str) -> String {
    const PAT: &str = "ch & (sh_k[";
    let mut out = String::with_capacity(text.len() + 64);
    let mut rest = text;
    while let Some(p) = rest.find(PAT) {
        let after = &rest[p + PAT.len()..];
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        let tail = &after[digits..];
        if digits > 0 && tail.starts_with("] as u64)") {
            out.push_str(&rest[..p]);
            let _ = write!(
                out,
                "carcilator_rt::native::quad::msel(ch, (sh_k[{}] as u64))",
                &after[..digits]
            );
            rest = &tail["] as u64)".len()..];
        } else {
            out.push_str(&rest[..p + PAT.len()]);
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// A body after the renaming: the text of the shared function and what the unit supplies.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Norm {
    /// Shared function text (without its head), starting with the pointer prologue.
    text: String,
    /// The state fields, by path, in order of first use; their types.
    places: Vec<(String, String)>,
    /// The `u32` table entries before the offsets of the fields: bits of the bitmap, bitmap word indices and masks.
    idx: Vec<String>,
    /// The typed literals (the `u64` table).
    lits: Vec<String>,
    /// The callees `xaa<N>` / `xat<N>` and the units `u<d>_<u>..` of the instance.
    calls: Vec<String>,
    /// The guarded slow sequences `dc<N>_x(s, k)` a cluster calls.
    callx: Vec<String>,
    /// The units `u<d>_<u>_qc(s) -> bool` of the instance.
    callb: Vec<String>,
    /// The array ticks `xat<N>(s);` that began the body: made by the unit's own wrapper before the call (lane v9-bp1), so that the shared
    /// function holds no callee for them, and is one class for every array the instances tick. Not part of the class.
    pre: Vec<String>,
}

const NUM_TYPES: [&str; 10] = [
    "u8", "u16", "u32", "u64", "usize", "i8", "i16", "i32", "i64", "isize",
];

/// Split a number token into (digits, suffix) when it is an integer literal with one of [`NUM_TYPES`]; else `None`.
fn suffixed(t: &str) -> Option<(&str, &'static str)> {
    for sfx in NUM_TYPES {
        if let Some(d) = t.strip_suffix(sfx)
            && !d.is_empty()
        {
            let hex = d.starts_with("0x");
            // `0xabu8` is `ab` + `u8`; a hex digit run never ends in a suffix letter sequence here because the suffix starts with u/i
            let ok = if hex {
                d.len() > 2 && d[2..].bytes().all(|c| c.is_ascii_hexdigit() || c == b'_')
            } else if let Some(b) = d.strip_prefix("0b") {
                !b.is_empty() && b.bytes().all(|c| matches!(c, b'0' | b'1' | b'_'))
            } else if let Some(o) = d.strip_prefix("0o") {
                !o.is_empty() && o.bytes().all(|c| matches!(c, b'0'..=b'7' | b'_'))
            } else {
                d.bytes().all(|c| c.is_ascii_digit() || c == b'_')
            };
            if ok {
                return Some((d, sfx));
            }
        }
    }
    None
}

fn plain_int(t: &str) -> bool {
    !t.is_empty() && t.bytes().all(|c| c.is_ascii_digit() || c == b'_')
        || t.strip_prefix("0x")
            .is_some_and(|h| !h.is_empty() && h.bytes().all(|c| c.is_ascii_hexdigit() || c == b'_'))
}

fn last_name(path: &str) -> &str {
    path.rsplit('.').next().unwrap_or(path)
}

/// The per-variable fields the pass abstracts: `v<N>`, `n<N>`, `qv<N>`, `qx<N>`, `nv<N>`, `nx<N>`, and the queues `q<N>` of the
/// indexed writes (lane v9-c906hot: 272 of the 373 four-state bodies C906 executes per iteration were left unshared by `s.q<N>.push(..)`).
fn place_name(f: &str, queues: bool) -> bool {
    let d = f
        .strip_prefix("qv")
        .or_else(|| f.strip_prefix("qx"))
        .or_else(|| f.strip_prefix("nv"))
        .or_else(|| f.strip_prefix("nx"))
        .or_else(|| f.strip_prefix('v'))
        .or_else(|| f.strip_prefix('n'))
        .or_else(|| f.strip_prefix('q').filter(|_| queues));
    d.is_some_and(|d| !d.is_empty() && d.bytes().all(|c| c.is_ascii_digit()))
}

/// `u<d>_<u>` or `u<d>_<u>_s` / `_f` / `_qn` / `_qx` / `_q`: a unit function of one instance (`_qc` returns a `bool`: [`unit_callee_b`]).
fn unit_callee(t: &str) -> bool {
    unit_callee_sfx(t, false)
}

/// `u<d>_<u>_qc`: a unit function of one instance that returns a `bool`.
fn unit_callee_b(t: &str) -> bool {
    unit_callee_sfx(t, true)
}

fn unit_callee_sfx(t: &str, b: bool) -> bool {
    let Some(n) = t.strip_prefix('u') else {
        return false;
    };
    let mut it = n.splitn(3, '_');
    let (Some(d), Some(u)) = (it.next(), it.next()) else {
        return false;
    };
    let ok = |x: &str| !x.is_empty() && x.bytes().all(|c| c.is_ascii_digit());
    ok(d)
        && ok(u)
        && it.next().is_none_or(|x| {
            !x.is_empty() && x.bytes().all(|c| c.is_ascii_lowercase()) && (x == "qc") == b
        })
}

fn is_digit_end(s: &str) -> bool {
    s.as_bytes().last().is_some_and(u8::is_ascii_digit)
}

/// Normalise the body of a `_s` function over the state struct whose field types are `fields`.
fn normalise(
    body: &str,
    tyname: &str,
    fields: &HashMap<String, String>,
    table: bool,
    queues: bool,
    ext: bool,
) -> Option<Norm> {
    let toks = lex(body)?;
    let sig: Vec<usize> = toks
        .iter()
        .enumerate()
        .filter(|(_, t)| !matches!(t.kind, Kind::Ws | Kind::Comment))
        .map(|(i, _)| i)
        .collect();
    let txt = |k: usize| -> &str { sig.get(k).map_or("", |&i| toks[i].text) };
    let kind = |k: usize| -> Option<Kind> { sig.get(k).map(|&i| toks[i].kind) };
    // literals stay when a pattern or an item could hold them
    let mut no_lits = false;
    // (`x | 1u8 | y` is an expression: a literal followed by `|` is a pattern only where a `match` or `matches!` could hold one)
    let has_match = (0..sig.len()).any(|k| matches!(txt(k), "match" | "matches"));
    for k in 0..sig.len() {
        let t = txt(k);
        if t == "const" || t == "static" {
            no_lits = true;
            if std::env::var_os("CARC_SSHARE_DBG").is_some() {
                eprintln!("no_lits: {t}");
            }
        }
        if kind(k) == Some(Kind::Num)
            && (txt(k + 1) == "|" && txt(k + 2) != "|" && has_match
                || txt(k + 1) == "=" && txt(k + 2) == ">"
                || txt(k + 1) == "." && txt(k + 2) == "." && txt(k + 3) == "=")
        {
            no_lits = true;
            if std::env::var_os("CARC_SSHARE_DBG").is_some() {
                eprintln!(
                    "no_lits: num {} then {} {} {}",
                    t,
                    txt(k + 1),
                    txt(k + 2),
                    txt(k + 3)
                );
            }
        }
        if t == "=" && txt(k + 1) == ">" && k > 0 && kind(k - 1) == Some(Kind::Num) {
            no_lits = true;
        }
    }
    // locals declared by `let`: only the ones that end in a digit are renamed
    let mut locals: Vec<String> = Vec::new();
    for k in 0..sig.len() {
        if txt(k) == "let" && kind(k) == Some(Kind::Ident) {
            let mut j = k + 1;
            if txt(j) == "mut" {
                j += 1;
            }
            if kind(j) == Some(Kind::Ident)
                && is_digit_end(txt(j))
                && !locals.iter().any(|l| l == txt(j))
            {
                locals.push(txt(j).to_string());
            }
        }
    }
    let mut repl: Vec<Option<String>> = vec![None; toks.len()];
    let mut places: Vec<(String, String)> = Vec::new();
    let mut place_ix: HashMap<String, usize> = HashMap::new();
    let mut idx: Vec<String> = Vec::new();
    let mut lits: Vec<String> = Vec::new();
    let mut calls: Vec<String> = Vec::new();
    let mut callx: Vec<String> = Vec::new();
    let mut callb: Vec<String> = Vec::new();
    let mut labels: Vec<String> = Vec::new();
    let mut generics = 0usize;
    let mut k = 0;
    let blank = |repl: &mut Vec<Option<String>>, from: usize, to: usize| {
        for r in repl.iter_mut().take(to + 1).skip(from) {
            *r = Some(String::new());
        }
    };
    while k < sig.len() {
        let t = txt(k);
        let ti = sig[k];
        let prev = if k == 0 { "" } else { txt(k - 1) };
        // (`0..s.q5.len()` is a range, not a field access: the second dot of `..`)
        let prev_dot = (prev == "." && !(k >= 2 && txt(k - 2) == "."))
            || (prev == ":" && k >= 2 && txt(k - 2) == ":");
        match kind(k) {
            Some(Kind::Ident) => {
                // a state field `s.g5.qv7` / `s.qv7`
                if t == "s" && !prev_dot && txt(k + 1) == "." && kind(k + 2) == Some(Kind::Ident) {
                    let a = txt(k + 2);
                    let (path, last) = if a.len() > 1
                        && a.starts_with('g')
                        && a[1..].bytes().all(|c| c.is_ascii_digit())
                        && txt(k + 3) == "."
                        && kind(k + 4) == Some(Kind::Ident)
                    {
                        (format!("{a}.{}", txt(k + 4)), k + 4)
                    } else {
                        (a.to_string(), k + 2)
                    };
                    // the bitmap word test `s.xb[N] & 0xM`
                    if a == "xb"
                        && txt(k + 3) == "["
                        && kind(k + 4) == Some(Kind::Num)
                        && plain_int(txt(k + 4))
                        && txt(k + 5) == "]"
                        && txt(k + 6) == "&"
                        && kind(k + 7) == Some(Kind::Num)
                        && txt(k + 7).starts_with("0x")
                        && plain_int(txt(k + 7))
                        && fields.get("xb").is_some_and(|t| t.starts_with("[u8;"))
                    {
                        let i1 = idx.len();
                        idx.push(txt(k + 4).to_string());
                        let i2 = idx.len();
                        idx.push(txt(k + 7).to_string());
                        repl[sig[k + 4]] = Some(if table {
                            format!("(sh_t[{i1}] as usize)")
                        } else {
                            format!("sh_i{i1}")
                        });
                        repl[sig[k + 7]] = Some(if table {
                            format!("(sh_t[{i2}] as u8)")
                        } else {
                            format!("(sh_i{i2} as u8)")
                        });
                        k += 8;
                        continue;
                    }
                    // the word of a bitmap / dirty / clock array `s.dm[N]` (clocked arms)
                    if ext
                        && matches!(a, "xb" | "dm" | "cm" | "om" | "qp" | "cx")
                        && txt(k + 3) == "["
                        && kind(k + 4) == Some(Kind::Num)
                        && plain_int(txt(k + 4))
                        && txt(k + 5) == "]"
                    {
                        let i1 = idx.len();
                        idx.push(txt(k + 4).to_string());
                        repl[sig[k + 4]] = Some(arm_ix(a, i1));
                        k += 6;
                        continue;
                    }
                    if txt(last + 1) != "("
                        && let Some(ty) = fields.get(&path)
                        && place_name(last_name(&path), queues)
                    {
                        let n = *place_ix.entry(path.clone()).or_insert_with(|| {
                            places.push((path.clone(), ty.clone()));
                            places.len() - 1
                        });
                        blank(&mut repl, ti, sig[last]);
                        repl[ti] = Some(format!("(*sh_p{n})"));
                        k = last + 1;
                        continue;
                    }
                }
                // the word of `xbw(&s.xb, N)`
                if ext
                    && t == "xbw"
                    && prev != "."
                    && txt(k + 1) == "("
                    && txt(k + 2) == "&"
                    && txt(k + 3) == "s"
                    && txt(k + 4) == "."
                    && txt(k + 5) == "xb"
                    && txt(k + 6) == ","
                    && kind(k + 7) == Some(Kind::Num)
                    && plain_int(txt(k + 7))
                {
                    let i1 = idx.len();
                    idx.push(txt(k + 7).to_string());
                    repl[sig[k + 7]] = Some(arm_ix("xb", i1));
                    k += 8;
                    continue;
                }
                // a call of the unit of an instance `u<d>_<u>[_s](s)`
                if ext
                    && !prev_dot
                    && prev != "::"
                    && unit_callee(t)
                    && txt(k + 1) == "("
                    && txt(k + 2) == "s"
                    && txt(k + 3) == ")"
                {
                    let i1 = calls.len();
                    calls.push(t.to_string());
                    repl[ti] = Some(format!("(sh_c[{i1}])"));
                    k += 1;
                    continue;
                }
                // a call of a unit that returns a `bool`
                if ext
                    && !prev_dot
                    && prev != "::"
                    && unit_callee_b(t)
                    && txt(k + 1) == "("
                    && txt(k + 2) == "s"
                    && txt(k + 3) == ")"
                {
                    let i1 = callb.len();
                    callb.push(t.to_string());
                    repl[ti] = Some(format!("(sh_q[{i1}])"));
                    k += 1;
                    continue;
                }
                // a call of the slow sequence of the cluster `dc<N>_x(s, k)`
                if ext
                    && !prev_dot
                    && prev != "::"
                    && let Some(d) = t.strip_prefix("dc").and_then(|n| n.strip_suffix("_x"))
                    && all_digits(d)
                    && txt(k + 1) == "("
                    && txt(k + 2) == "s"
                    && txt(k + 3) == ","
                    && txt(k + 4) == "k"
                    && txt(k + 5) == ")"
                {
                    let i1 = callx.len();
                    callx.push(t.to_string());
                    repl[ti] = Some(format!("(sh_x[{i1}])"));
                    k += 1;
                    continue;
                }
                // the bit of a bitmap helper `xbp(s, N, ..)` / `xbc(s, N)`
                if (t == "xbp" || t == "xbc")
                    && prev != "."
                    && txt(k + 1) == "("
                    && txt(k + 2) == "s"
                    && txt(k + 3) == ","
                    && kind(k + 4) == Some(Kind::Num)
                    && plain_int(txt(k + 4))
                {
                    let i1 = idx.len();
                    idx.push(txt(k + 4).to_string());
                    repl[sig[k + 4]] = Some(if table {
                        format!("(sh_t[{i1}] as usize)")
                    } else {
                        format!("sh_i{i1}")
                    });
                    k += 5;
                    continue;
                }
                // a call of a bit-setter / tick function of one instance
                if (t.starts_with("xaa") || t.starts_with("xat"))
                    && t.len() > 3
                    && t[3..].bytes().all(|c| c.is_ascii_digit())
                    && !prev_dot
                    && txt(k + 1) == "("
                    && txt(k + 2) == "s"
                    && txt(k + 3) == ")"
                {
                    let i1 = calls.len();
                    calls.push(t.to_string());
                    repl[ti] = Some(if table {
                        format!("(sh_c[{i1}])")
                    } else {
                        format!("sh_c{i1}")
                    });
                    k += 1;
                    continue;
                }
                if !prev_dot
                    && prev != "'"
                    && locals.iter().any(|l| l == t)
                    && txt(k + 1) != "("
                    && !(txt(k + 1) == "!" && matches!(txt(k + 2), "(" | "[" | "{"))
                    && !(txt(k + 1) == ":" && txt(k + 2) == ":")
                {
                    let n = locals.iter().position(|l| l == t).expect("found");
                    repl[ti] = Some(format!("zz{n}"));
                }
            }
            Some(Kind::Punct) => {
                if t == ":" && txt(k + 1) == ":" && txt(k + 2) == "<" {
                    generics = 1;
                    k += 3;
                    continue;
                }
                if generics > 0 {
                    if t == "<" {
                        generics += 1;
                    } else if t == ">" {
                        generics -= 1;
                    }
                }
            }
            Some(Kind::Label) if ext && is_digit_end(t) => {
                let n = labels.iter().position(|l| l == t).unwrap_or_else(|| {
                    labels.push(t.to_string());
                    labels.len() - 1
                });
                repl[ti] = Some(format!("'zl{n}"));
            }
            Some(Kind::Num) => {
                // the bit of a dirty mark `s.dm[w] |= (flag as u64) << N`: the number of a cluster, different in every instance
                if ext
                    && k >= 5
                    && txt(k - 1) == "<"
                    && txt(k - 2) == "<"
                    && txt(k - 3) == ")"
                    && txt(k - 4) == "u64"
                    && txt(k - 5) == "as"
                    && plain_int(t)
                {
                    let i1 = idx.len();
                    idx.push(t.to_string());
                    repl[ti] = Some(format!("(sh_t[{i1}] as u32)"));
                    k += 1;
                    continue;
                }
                if generics == 0
                    && !no_lits
                    && prev != "-"
                    && prev != ";"
                    && !(prev == "[" && txt(k + 1) == ";")
                    && txt(k + 1) != "]"
                    && let Some((d, sfx)) = suffixed(t)
                {
                    let i1 = lits.len();
                    lits.push(d.to_string());
                    repl[ti] = Some(if table {
                        format!("(sh_k[{i1}] as {sfx})")
                    } else {
                        format!("(sh_k{i1} as {sfx})")
                    });
                }
            }
            _ => {}
        }
        k += 1;
    }
    let mut text = String::with_capacity(body.len() + 64);
    for (i, t) in toks.iter().enumerate() {
        match (&repl[i], t.kind) {
            (Some(r), _) => text.push_str(r),
            (None, Kind::Comment) => text.push(' '),
            (None, _) => text.push_str(t.text),
        }
    }
    let text = if ext && table && !no_armeh() {
        msel_text(&text)
    } else {
        text
    };
    // the prologue: the pointers of the fields (`tyname` is the state struct the body works on)
    let mut pro = String::new();
    if table && !places.is_empty() {
        pro.push_str("let sh_b = s as *mut ");
        pro.push_str(tyname);
        pro.push_str(" as *mut u8;\n");
    }
    for (i, (_, ty)) in places.iter().enumerate().filter(|_| table) {
        let _ = writeln!(
            pro,
            "let sh_p{i} = unsafe {{ sh_b.add(sh_t[{}] as usize) }} as *mut {ty};",
            i + idx.len()
        );
    }
    Some(Norm {
        text: format!("{pro}unsafe {{\n{text}\n}}"),
        places,
        idx,
        lits,
        calls,
        callx,
        callb,
        pre: Vec::new(),
    })
}

/// What a shareable function is (the kind decides its signature, its thresholds and the name of the shared function).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum UKind {
    /// a four-state body `u<d>_<u>_s`
    S,
    /// a fast body `u<d>_<u>_f` (hot code)
    F,
    /// a clocked arm `cra<w>_<b>(s, k)` (lane v9-c906hot)
    Arm,
    /// another unit function of one instance: `u<d>_<u>`, `_qn`, `_qx`, `_q` (lane v9-bp16)
    U,
    /// a plane-closed unit that tells whether it changed a value: `u<d>_<u>_qc(s) -> bool` (lane v9-bp16)
    Ub,
    /// a cluster `dc<N>(s, k)` (lane v9-bp16)
    Cl,
    /// the guarded slow sequence of a cluster `dc<N>_x(s, k) -> u64` (lane v9-bp16)
    ClX,
}

impl UKind {
    fn has_k(self) -> bool {
        matches!(self, UKind::Arm | UKind::Cl | UKind::ClX)
    }
    /// The type a function of this kind returns (`" -> T"`, empty for none).
    fn ret(self) -> &'static str {
        match self {
            UKind::ClX => " -> u64",
            UKind::Ub => " -> bool",
            _ => "",
        }
    }
    fn tag(self) -> &'static str {
        match self {
            UKind::S => "shs",
            UKind::F => "shf",
            UKind::Arm => "shc",
            UKind::U => "shu",
            UKind::Ub => "shb",
            UKind::Cl => "shd",
            UKind::ClX => "shx",
        }
    }
}

/// A function found in the text: lines `[first, last]` (attributes through the closing brace), the head line `head`.
struct Unit {
    first: usize,
    head: usize,
    last: usize,
    vis: String,
    name: String,
    ty: String,
    kind: UKind,
    /// a cluster's body starts on the head's line: the text after the `{`
    after: String,
}

/// A class of two or more units: the index of the first unit, the key and the members.
/// The classes of units by the text of their shared function.
type Classes = BTreeMap<String, Vec<(usize, Norm)>>;

type SharedClass<'a> = (usize, &'a str, &'a Vec<(usize, Norm)>);

fn all_digits(x: &str) -> bool {
    !x.is_empty() && x.bytes().all(|c| c.is_ascii_digit())
}

/// The head of a function: visibility, name, state type, kind and, for a cluster (whose body starts on the head's line), the text after the `{`.
type Head = (String, String, String, UKind, String);

fn parse_head(l: &str, cfg: &Cfg) -> Option<Head> {
    let (vis, rest) = [
        ("pub(crate) fn ", "pub(crate) "),
        ("pub fn ", "pub "),
        ("fn ", ""),
    ]
    .iter()
    .find_map(|(p, v)| l.strip_prefix(p).map(|r| (*v, r)))?;
    let (name, rest) = rest.split_once('(')?;
    let state_ty = |t: &str| (t.starts_with('D') && all_digits(&t[1..])).then(|| t.to_string());
    if cfg.arms
        && cfg.table
        && let Some(n) = name.strip_prefix("cra")
    {
        let (w, b) = n.split_once('_')?;
        if !all_digits(w) || !all_digits(b) {
            return None;
        }
        let ty = state_ty(
            rest.strip_prefix("s: &mut ")?
                .strip_suffix(", k: &mut Kernel<World>) {")?,
        )?;
        return Some((
            vis.to_string(),
            name.to_string(),
            ty,
            UKind::Arm,
            String::new(),
        ));
    }
    if cfg.insts
        && cfg.table
        && let Some(n) = name.strip_prefix("dc")
    {
        let (d, x) = match n.strip_suffix("_x") {
            Some(d) => (d, true),
            None => (n, false),
        };
        if !all_digits(d) {
            return None;
        }
        let r = rest.strip_prefix("s: &mut ")?;
        let (sig, after) = if x {
            r.split_once(", k: &mut Kernel<World>) -> u64 {")?
        } else {
            r.split_once(", k: &mut Kernel<World>) {")?
        };
        let kind = if x { UKind::ClX } else { UKind::Cl };
        return Some((
            vis.to_string(),
            name.to_string(),
            state_ty(sig)?,
            kind,
            after.to_string(),
        ));
    }
    let n = name.strip_prefix('u')?;
    let mut it = n.splitn(3, '_');
    let (d, u) = (it.next()?, it.next()?);
    if !all_digits(d) || !all_digits(u) {
        return None;
    }
    let kind = match it.next() {
        Some("s") => UKind::S,
        Some("f") if cfg.f_min.is_some() || cfg.insts && cfg.inst_units && cfg.table => UKind::F,
        Some("qn" | "qx" | "q") | None if cfg.insts && cfg.inst_units && cfg.table => UKind::U,
        Some("qc") if cfg.insts && cfg.inst_units && cfg.table => UKind::Ub,
        _ => return None,
    };
    let sig_end = if kind == UKind::Ub {
        ") -> bool {"
    } else {
        ") {"
    };
    let ty = state_ty(rest.strip_prefix("s: &mut ")?.strip_suffix(sig_end)?)?;
    Some((vis.to_string(), name.to_string(), ty, kind, String::new()))
}

/// The array ticks `xat<N>(s);` that begin `body` (one per line) and the rest of it: the entry of a four-state body counts its entries
/// before it reads anything, so the unit's wrapper can count them instead (`Norm::pre`).
fn split_ticks(body: &str) -> (String, Vec<String>) {
    let mut pre = Vec::new();
    let mut rest = body;
    while let Some((line, tail)) = rest.split_once('\n') {
        let t = line.trim();
        let tick = t
            .strip_prefix("xat")
            .and_then(|r| r.strip_suffix("(s);"))
            .is_some_and(|d| !d.is_empty() && d.bytes().all(|c| c.is_ascii_digit()));
        if !tick {
            break;
        }
        pre.push(t.trim_end_matches(';').to_string());
        rest = tail;
    }
    (rest.to_string(), pre)
}

/// The text of a function between its braces.
fn unit_body(u: &Unit, lines: &[&str]) -> Option<String> {
    if !matches!(u.kind, UKind::Cl | UKind::ClX) {
        return Some(lines[u.head + 1..u.last].join("\n"));
    }
    // a cluster: the body starts on the head's line and the closing brace ends the last line
    let mut b = u.after.clone();
    if u.last > u.head {
        for l in &lines[u.head + 1..=u.last] {
            b.push('\n');
            b.push_str(l);
        }
    }
    let t = b.trim_end();
    Some(t.strip_suffix('}')?.to_string())
}

/// Net `{` minus `}` of a line, outside comments (a body with a string or char literal is not normalised, and its braces do not matter here).
fn brace_delta(l: &str) -> i64 {
    let mut d = 0;
    let mut rest = l;
    while !rest.is_empty() {
        if let Some(p) = rest.find("/*") {
            d += brace_delta_plain(&rest[..p]);
            rest = match rest[p + 2..].find("*/") {
                Some(e) => &rest[p + 2 + e + 2..],
                None => "",
            };
        } else {
            d += brace_delta_plain(rest);
            break;
        }
    }
    d
}

fn brace_delta_plain(s: &str) -> i64 {
    s.bytes()
        .map(|c| i64::from(c == b'{') - i64::from(c == b'}'))
        .sum()
}

/// The units found in `lines` and their classes (by the text of the shared function).
fn collect(
    lines: &[&str],
    types: &HashMap<String, HashMap<String, String>>,
    cfg: &Cfg,
) -> (Vec<Unit>, Classes) {
    let (table, s_min) = (cfg.table, cfg.s_min);
    let mut units: Vec<Unit> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        if let Some((vis, name, ty, kind, after)) = parse_head(lines[i], cfg) {
            // the closing brace by depth: bodies hold labelled blocks whose `}` starts a line (a cluster may be one line)
            let mut depth = brace_delta(lines[i]);
            let mut j = i;
            if depth > 0 {
                j += 1;
                while j < lines.len() {
                    depth += brace_delta(lines[j]);
                    if depth <= 0 {
                        break;
                    }
                    j += 1;
                }
            }
            if j >= lines.len() {
                break;
            }
            let mut first = i;
            while first > 0 && lines[first - 1].starts_with("#[") {
                first -= 1;
            }
            units.push(Unit {
                first,
                head: i,
                last: j,
                vis,
                name,
                ty,
                kind,
                after,
            });
            i = j;
        }
        i += 1;
    }
    // classes by the text of the shared function
    let mut classes: BTreeMap<String, Vec<(usize, Norm)>> = BTreeMap::new();
    let cheap_ticks = crate::fast::xat_cheap();
    for (ui, u) in units.iter().enumerate() {
        let Some(f) = types.get(&u.ty) else { continue };
        let body = match unit_body(u, lines) {
            Some(b) => b,
            None => continue,
        };
        let min = match u.kind {
            UKind::S | UKind::Arm => s_min,
            UKind::F => cfg.f_min.unwrap_or(if cfg.insts && cfg.inst_units {
                cfg.i_min
            } else {
                usize::MAX
            }),
            UKind::U | UKind::Ub | UKind::Cl | UKind::ClX => cfg.i_min,
        };
        if body.len() < min {
            continue;
        }
        let ext = match u.kind {
            UKind::S => false,
            UKind::F => cfg.insts && cfg.inst_units,
            _ => true,
        };
        // the ticks that begin a four-state body are the wrapper's (lane v9-bp1)
        let (body, pre) = if u.kind == UKind::S && table && cheap_ticks {
            split_ticks(&body)
        } else {
            (body, Vec::new())
        };
        if let Some(mut n) = normalise(&body, &u.ty, f, table, cfg.queues, ext) {
            n.pre = pre;
            // the types of the fields are part of the class: the shared function takes typed pointers
            let tys = n
                .places
                .iter()
                .map(|p| p.1.as_str())
                .collect::<Vec<_>>()
                .join(",");
            let key = format!(
                "{}|{}|{}|{}|{}|{}|{}|{tys}|{}",
                u.kind.tag(),
                u.ty,
                n.idx.len(),
                n.lits.len(),
                n.calls.len(),
                n.callx.len(),
                n.callb.len(),
                n.text
            );
            classes.entry(key).or_default().push((ui, n));
        }
    }
    (units, classes)
}

/// What the text says about the four-state bodies `u<d>_<u>_s` (the candidate decision quantities of lane v9-shsz).
#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub(crate) struct Footprint {
    /// Bytes of all four-state bodies (attributes through the closing brace).
    pub s_total: usize,
    /// Bytes of the bodies that are members of a class of two or more (what sharing replaces).
    pub s_shared_in: usize,
    /// Bytes of one representative per such class (what sharing keeps).
    pub s_class_reps: usize,
    /// Classes of two or more members, and the units in them.
    pub classes: usize,
    pub members: usize,
    /// Bytes of the whole generated source.
    pub src_len: usize,
}

impl Footprint {
    /// Bytes of source the sharing removes.
    pub fn saved(&self) -> usize {
        self.s_shared_in - self.s_class_reps
    }
    /// The bytes the four-state bodies would hold once shared: what is left of `s_total`.
    pub fn s_unique(&self) -> usize {
        self.s_total - self.saved()
    }
}

/// Measure the four-state bodies of `src` (units and classes only: nothing is rewritten).
pub(crate) fn footprint(src: &str, cfg: &Cfg) -> Footprint {
    let lines: Vec<&str> = src.lines().collect();
    let types = field_types(src);
    let (units, classes) = collect(&lines, &types, cfg);
    let bytes = |u: &Unit| {
        lines[u.first..=u.last]
            .iter()
            .map(|l| l.len() + 1)
            .sum::<usize>()
    };
    let mut fp = Footprint {
        src_len: src.len(),
        ..Footprint::default()
    };
    for u in units.iter().filter(|u| u.kind == UKind::S) {
        fp.s_total += bytes(u);
    }
    for v in classes.values() {
        if v.len() < 2 || units[v[0].0].kind != UKind::S {
            continue;
        }
        fp.classes += 1;
        fp.members += v.len();
        fp.s_shared_in += v.iter().map(|(ui, _)| bytes(&units[*ui])).sum::<usize>();
        fp.s_class_reps += bytes(&units[v[0].0]);
    }
    fp
}

/// Share the four-state unit bodies of `src`; returns the new text and what was done.
/// Lane v9-xplane (`CARC_NO_XPLANE=1` leaves the text alone): the parts selects and stores of a split wide variable in a
/// shared body have a run-time offset (`(sh_k[i] as i64)`), so they call the window forms of the runtime (`qsel_pr`,
/// `qput_pr`, `qput_prc`: a two-limb window per plane, no straddle branch) instead of the limb forms.
/// Same values; the unshared bodies keep the limb forms, whose constant offsets the compiler folds.
pub(crate) fn xplane_text(text: &str) -> String {
    if std::env::var_os("CARC_NO_XPLANE").is_some() {
        return text.to_string();
    }
    let text = if std::env::var_os("CARC_NO_XEPI").is_some() {
        text.to_string()
    } else {
        xepi_text(text)
    };
    text.replace("qp::qsel_pl::<", "qp::qsel_pr::<")
        .replace("qp::qput_pl(", "qp::qput_pr(")
        .replace("qp::qput_plc(", "qp::qput_prc(")
}

/// Lane v9-shs1 (`CARC_NO_XEPI=1` leaves the text alone): the X-present epilogue of a part store of a split wide variable,
/// `let unk = qput_pl(..); if unk { xbp(.., true) } else if <bit set> { let nz = plane_nz(&X); xbp(.., nz) }`, rescans the whole
/// unknown plane (7 limbs for a 448-bit variable) every time the stored bits are known and the variable has X somewhere. The
/// scan can only change the answer when the store changed the unknown plane (known bits over known bits leave the bit as it is:
/// the bit is exact, set iff the plane is non-zero), and `qput_plc` / `qput_prc` report that as their second result.
fn xepi_text(text: &str) -> String {
    const HEAD: &str = "let unk = carcilator_rt::native::qp::qput_pl(";
    const ELSE: &str = " else if ";
    const NZ: &str = " { let nz = carcilator_rt::native::quad::plane_nz(";
    let mut out = String::with_capacity(text.len() + 64);
    let mut rest = text;
    while let Some(i) = rest.find(HEAD) {
        let line_end = rest[i..].find('\n').map_or(rest.len(), |n| i + n);
        let line = &rest[i..line_end];
        // the `else if` of this statement, followed by the scan
        let hit = line
            .find(ELSE)
            .filter(|e| line[*e..].contains(NZ) && !line[..*e].contains("plane_nz("));
        match hit {
            Some(e) => {
                out.push_str(&rest[..i]);
                out.push_str("let (unk, chg) = carcilator_rt::native::qp::qput_plc(");
                out.push_str(&line[HEAD.len()..e]);
                out.push_str(" else if chg && ");
                out.push_str(&line[e + ELSE.len()..]);
                rest = &rest[line_end..];
            }
            None => {
                out.push_str(&rest[..i + HEAD.len()]);
                rest = &rest[i + HEAD.len()..];
            }
        }
    }
    out.push_str(rest);
    out
}

pub(crate) fn share(src: &str, cfg: &Cfg) -> (String, Stats) {
    let (table, _) = (cfg.table, cfg.s_min);
    let mut st = Stats::default();
    let lines: Vec<&str> = src.lines().collect();
    let types = field_types(src);
    let (units, classes) = collect(&lines, &types, cfg);
    st.units = units.len();
    if std::env::var_os("CARC_SSHARE_STATS").is_some() {
        let mut by: BTreeMap<&str, [usize; 6]> = BTreeMap::new();
        for u in &units {
            by.entry(u.kind.tag()).or_default()[0] += 1;
        }
        for v in classes.values() {
            let k = units[v[0].0].kind.tag();
            let e = by.entry(k).or_default();
            e[1] += v.len();
            e[2] += 1;
            if v.len() >= 2 {
                e[3] += v.len();
                e[4] += 1;
            } else {
                e[5] += 1;
            }
        }
        if std::env::var_os("CARC_SSHARE_HIST").is_some() {
            let mut h: BTreeMap<(&str, usize), usize> = BTreeMap::new();
            for v in classes.values() {
                *h.entry((units[v[0].0].kind.tag(), v.len().min(20)))
                    .or_default() += 1;
            }
            for ((k, n), c) in &h {
                eprintln!("sshare hist {k} members {n}: {c} classes");
            }
        }
        for (k, e) in &by {
            eprintln!(
                "sshare {k}: units {} normalised {} classes {} | shared units {} in {} classes | singleton classes {}",
                e[0], e[1], e[2], e[3], e[4], e[5]
            );
        }
    }
    let unsafe_mode = std::env::var_os("CARC_SSHARE_UNSAFE").is_some();
    // the shared functions, in order of the first unit of each class
    let mut shared: Vec<SharedClass> = Vec::new();
    for (k, v) in &classes {
        if v.len() >= 2 {
            let n0 = &v[0].1;
            let entries = n0.idx.len()
                + n0.places.len()
                + n0.lits.len()
                + n0.calls.len()
                + n0.callx.len()
                + n0.callb.len();
            let saved = (v.len() - 1) * n0.text.len();
            if cfg.unshare_k > 0
                && cfg.table
                && units[v[0].0].kind == UKind::S
                && saved <= cfg.unshare_k * entries
            {
                st.unshared_classes += 1;
                continue;
            }
            shared.push((v[0].0, k.as_str(), v));
        }
    }
    shared.sort_by_key(|x| x.0);
    let mut replace_with: HashMap<usize, String> = HashMap::new();
    let mut drop_unit: HashMap<usize, ()> = HashMap::new();
    for (ci, (_, _key, members)) in shared.iter().enumerate() {
        let ty = &units[members[0].0].ty;
        let n0 = &members[0].1;
        let nt = n0.idx.len() + n0.places.len();
        let nk = n0.lits.len();
        let nc = n0.calls.len();
        let kind = units[members[0].0].kind;
        let (arm, ret) = (kind.has_k(), kind.ret());
        let nx = n0.callx.len();
        let nb = n0.callb.len();
        let sh = format!("{}{ci}", kind.tag());
        // the shared function, with the attributes of the first unit's body
        let mut f = String::new();
        let first = &units[members[0].0];
        for l in &lines[first.first..first.head] {
            if l.contains("inline") {
                continue;
            }
            f.push_str(l);
            f.push('\n');
        }
        f.push_str("#[inline(never)]\n");
        let mut params = format!("s: &mut {ty}");
        if arm {
            params.push_str(", k: &mut Kernel<World>");
        }
        let mut vparams = String::new();
        if table {
            if nt > 0 {
                let _ = write!(params, ", sh_t: &[u32; {nt}]");
            }
            if nk > 0 {
                let _ = write!(params, ", sh_k: &[u64; {nk}]");
            }
            if nc > 0 {
                let _ = write!(params, ", sh_c: &[fn(&mut {ty}); {nc}]");
            }
            if nx > 0 {
                let _ = write!(
                    params,
                    ", sh_x: &[fn(&mut {ty}, &mut Kernel<World>) -> u64; {nx}]"
                );
            }
            if nb > 0 {
                let _ = write!(params, ", sh_q: &[fn(&mut {ty}) -> bool; {nb}]");
            }
        } else {
            // the values first and the state last: the call evaluates `addr_of_mut!(s.f)` before `s` is reborrowed
            for (i, (_, pty)) in n0.places.iter().enumerate() {
                let _ = write!(vparams, "sh_p{i}: *mut {pty}, ");
            }
            for i in 0..n0.idx.len() {
                let _ = write!(vparams, "sh_i{i}: usize, ");
            }
            for i in 0..nk {
                let _ = write!(vparams, "sh_k{i}: u64, ");
            }
            for i in 0..nc {
                let _ = write!(vparams, "sh_c{i}: fn(&mut {ty}), ");
            }
            params = format!("{vparams}s: &mut {ty}");
        }
        let xplane_text = xplane_text(&n0.text);
        let text = &xplane_text;
        let rty = ret;
        let _ = write!(f, "pub fn {sh}({params}){rty} {{\n{text}\n}}\n");
        // unsafe-wrapped body when there is no place: `unsafe` is unused then; the lint is allowed on the function
        f = f.replacen(
            "pub fn ",
            "#[allow(unused_unsafe, unused_variables, dangerous_implicit_autorefs)]\npub fn ",
            1,
        );
        st.bytes_before += members
            .iter()
            .map(|(ui, _)| {
                lines[units[*ui].first..=units[*ui].last]
                    .iter()
                    .map(|l| l.len() + 1)
                    .sum::<usize>()
            })
            .sum::<usize>();
        for (mi, (ui, n)) in members.iter().enumerate() {
            let u = &units[*ui];
            let src_n = if unsafe_mode { &members[0].1 } else { n };
            let mut w = String::new();
            if table {
                w.push_str("#[allow(unused_variables)]\n#[inline(always)]\n");
            } else {
                // the unit keeps its own attributes (cold section, `inline(never)`): a tail call with the instance's values as arguments
                for l in &lines[u.first..u.head] {
                    w.push_str(l);
                    w.push('\n');
                }
            }
            if arm {
                let _ = writeln!(
                    w,
                    "{}fn {}(s: &mut {}, k: &mut Kernel<World>){rty} {{",
                    u.vis, u.name, u.ty
                );
            } else {
                let _ = writeln!(w, "{}fn {}(s: &mut {}){rty} {{", u.vis, u.name, u.ty);
            }
            let mut args = String::from(if arm { "s, k" } else { "s" });
            let mut vargs = String::new();
            if table {
                if nt > 0 {
                    let mut vals: Vec<String> =
                        src_n.idx.iter().map(|c| c.replace('_', "")).collect();
                    for (p, _) in &src_n.places {
                        vals.push(format!("core::mem::offset_of!({}, {p}) as u32", u.ty));
                    }
                    let _ = writeln!(w, "static T: [u32; {nt}] = [{}];", vals.join(", "));
                    args.push_str(", &T");
                }
                if nk > 0 {
                    let vals: Vec<String> = src_n.lits.iter().map(|c| c.replace('_', "")).collect();
                    let _ = writeln!(w, "static K: [u64; {nk}] = [{}];", vals.join(", "));
                    args.push_str(", &K");
                }
                if nc > 0 {
                    let _ = writeln!(
                        w,
                        "static C: [fn(&mut {}); {nc}] = [{}];",
                        u.ty,
                        src_n.calls.join(", ")
                    );
                    args.push_str(", &C");
                }
                if nx > 0 {
                    let _ = writeln!(
                        w,
                        "static X: [fn(&mut {}, &mut Kernel<World>) -> u64; {nx}] = [{}];",
                        u.ty,
                        src_n.callx.join(", ")
                    );
                    args.push_str(", &X");
                }
                if nb > 0 {
                    let _ = writeln!(
                        w,
                        "static B: [fn(&mut {}) -> bool; {nb}] = [{}];",
                        u.ty,
                        src_n.callb.join(", ")
                    );
                    args.push_str(", &B");
                }
            } else {
                for (p, _) in &src_n.places {
                    let _ = write!(vargs, "core::ptr::addr_of_mut!(s.{p}), ");
                }
                for c in &src_n.idx {
                    let _ = write!(vargs, "{}usize, ", c.replace('_', ""));
                }
                for c in &src_n.lits {
                    let _ = write!(vargs, "{}u64, ", c.replace('_', ""));
                }
                for c in &src_n.calls {
                    let _ = write!(vargs, "{c}, ");
                }
                args = format!("{vargs}s");
            }
            // the entry ticks of the unit's arrays, counted here (a direct call or inline code) and not through a table of the shared body
            for c in &n.pre {
                let _ = writeln!(w, "{c};");
            }
            if !ret.is_empty() {
                let _ = writeln!(w, "{sh}({args})\n}}");
            } else {
                let _ = writeln!(w, "{sh}({args});\n}}");
            }
            if mi == 0 {
                w = format!("{f}\n{w}");
            }
            replace_with.insert(*ui, w);
            drop_unit.insert(*ui, ());
            st.shared_units += 1;
        }
        st.classes += 1;
    }
    // assemble
    let mut out = String::with_capacity(src.len());
    let mut pos = 0usize; // next line to copy
    let mut order: Vec<usize> = drop_unit.keys().copied().collect();
    order.sort_unstable();
    for ui in order {
        let u = &units[ui];
        for l in &lines[pos..u.first] {
            out.push_str(l);
            out.push('\n');
        }
        out.push_str(&replace_with[&ui]);
        pos = u.last + 1;
    }
    for l in &lines[pos..] {
        out.push_str(l);
        out.push('\n');
    }
    if !src.ends_with('\n') && out.ends_with('\n') {
        out.pop();
    }
    st.bytes_after = replace_with.values().map(String::len).sum();
    (out, st)
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: Cfg = Cfg {
        queues: true,
        arms: true,
        table: true,
        s_min: 0,
        f_min: None,
        insts: false,
        inst_units: true,
        i_min: 0,
        unshare_k: 0,
    };

    fn fields() -> HashMap<String, String> {
        [
            ("g1.qv5", "u8"),
            ("g1.qx5", "u8"),
            ("g2.qv6", "u16"),
            ("qv9", "u8"),
            ("xb", "[u8; 16]"),
        ]
        .iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect()
    }

    #[test]
    fn two_instances_with_other_fields_locals_and_constants_have_one_text() {
        let a = "let v0: u8 = s.g1.qv5 as u8;\ns.g2.qv6 = (v0 as u16) << 3u32; /*XS6z*/ xbp(s, 41, true);\nxaa7(s);\nreturn;";
        let b = "let v3: u8 = s.qv9 as u8;\ns.g2.qv6 = (v3 as u16) << 5u32; /*XS7z*/ xbp(s, 52, true);\nxaa9(s);\nreturn;";
        let f = fields();
        // `v3 != 0` is a comparison, not a macro call
        let c = "let mut v3: u8 = 0;\nv3 = s.qv9 as u8;\nif v3 != 0 { return; }";
        assert!(
            normalise(c, "D0", &f, true, true, false)
                .unwrap()
                .text
                .contains("if zz0 != 0")
        );
        let na = normalise(a, "D0", &f, true, true, false).expect("a");
        let nb = normalise(b, "D0", &f, true, true, false).expect("b");
        assert_eq!(na.text, nb.text);
        assert_eq!(na.lits, ["3"]);
        assert_eq!(na.idx, ["41"]);
        assert_eq!(nb.lits, ["5"]);
        assert_eq!(nb.idx, ["52"]);
        assert_eq!(na.places[0].0, "g1.qv5");
        assert_eq!(nb.places[0].0, "qv9");
        assert_eq!(na.calls, ["xaa7"]);
    }

    #[test]
    fn a_different_type_a_different_shape_or_a_literal_pattern_is_not_shared() {
        let f = fields();
        let a = "s.g2.qv6 = s.g1.qv5 as u16;";
        let b = "s.g2.qv6 = s.g2.qv6 as u16;";
        assert_ne!(
            normalise(a, "D0", &f, true, true, false).unwrap().text,
            normalise(b, "D0", &f, true, true, false).unwrap().text
        );
        // the field type is part of the class (the key), whichever way the values are passed
        let c = "let v0 = s.g1.qv5;";
        let d = "let v0 = s.g2.qv6;";
        assert_ne!(
            normalise(c, "D0", &f, false, true, false).unwrap().places,
            normalise(d, "D0", &f, false, true, false).unwrap().places
        );
        // two units of the same text over fields of other types are two classes
        let src = "pub struct D0 {\n    pub qv1: u8,\n    pub qv2: u16,\n    pub qv3: u8,\n    pub qv4: u16,\n}\n\
pub(crate) fn u0_1_s(s: &mut D0) {\nlet v0 = s.qv1;\nreturn;\n}\n\
pub(crate) fn u0_2_s(s: &mut D0) {\nlet v0 = s.qv2;\nreturn;\n}\n";
        let (_, st) = share(src, &T0);
        assert_eq!(st.classes, 0);
        // a literal pattern keeps its literals
        let m = "match x { 1u8 => {}, _ => {} }";
        assert!(
            normalise(m, "D0", &f, true, true, false)
                .unwrap()
                .lits
                .is_empty()
        );
        // a negative literal and a generic argument keep theirs
        let g = "let a = -5i64; let b = Qn::<u8, 6>::raw(1u8, 2u8);";
        assert_eq!(
            normalise(g, "D0", &f, true, true, false).unwrap().lits,
            ["1", "2"]
        );
        // a string is not handled
        assert!(normalise("let a = \"x\";", "D0", &f, true, true, false).is_none());
    }

    /// Lane v9-armeh: the clocked arms are shared from the footprint of C906 (12.3 MB), not of EH2 (8.1 MB default, 8.8 MB asic); the old size
    /// rule keeps them.
    #[test]
    fn the_arms_rule_follows_the_measured_designs() {
        let d = |q| Decision {
            on: true,
            quantity: q,
            name: "distinct four-state body bytes",
            threshold: MIN_UNIQUE_BYTES,
        };
        assert!(!arms_take_pass(&d(8_057_277)), "EH2 default");
        assert!(!arms_take_pass(&d(8_780_000)), "EH2 asic");
        assert!(arms_take_pass(&d(12_285_287)), "C906");
        let size = Decision {
            name: "source bytes (CARC_SSHARE_MIN)",
            ..d(1)
        };
        assert!(arms_take_pass(&size));
    }

    /// The tables of a shared arm: a bound-known index and a conditional-move mask.
    #[test]
    fn a_shared_arm_has_unchecked_indices_and_cmov_masks() {
        let t = msel_text(
            "s.dm[1] |= ch & (sh_k[5] as u64); x = ch & (sh_k[x] as u64); y = ch & (sh_k[12] as u64);",
        );
        assert_eq!(
            t,
            "s.dm[1] |= carcilator_rt::native::quad::msel(ch, (sh_k[5] as u64)); x = ch & (sh_k[x] as u64); y = carcilator_rt::native::quad::msel(ch, (sh_k[12] as u64));"
        );
        assert_eq!(
            arm_ix("dm", 3),
            "carcilator_rt::native::quad::ix(s.dm.len(), sh_t[3])"
        );
    }

    /// The `s_unique` of the measured designs (`CARC_NATIVE_LOG=1` of a gen-only run, table in [`MIN_UNIQUE_BYTES`]): the pass pays from Vortex mini up
    /// and loses below it (EL2), whatever the size of the whole text.
    #[test]
    fn the_footprint_rule_follows_the_measured_designs() {
        let fp = |total, shared_in, reps| Footprint {
            s_total: total,
            s_shared_in: shared_in,
            s_class_reps: reps,
            ..Footprint::default()
        };
        for (name, f, on) in [
            ("E902", fp(10_681_011, 7_950_084, 263_998), false),
            ("EH1 asic", fp(9_906_378, 6_222_005, 688_928), false),
            ("EL2", fp(13_342_377, 9_370_696, 585_915), false),
            ("Vortex mini", fp(15_368_500, 11_309_763, 1_113_212), true),
            (
                "BlackParrot 1x1",
                fp(14_648_984, 9_191_376, 1_057_270),
                true,
            ),
            ("EH2 asic", fp(29_751_705, 23_038_394, 2_069_782), true),
            ("C906", fp(33_340_988, 22_180_895, 1_102_491), true),
            ("E906", fp(27_520_647, 19_799_716, 689_217), true),
            ("EH1 hiperf", fp(28_158_235, 21_921_630, 798_053), true),
            ("HammerBlade 2x1", fp(9_797_749, 6_322_633, 885_927), false),
        ] {
            assert_eq!(f.s_unique() >= MIN_UNIQUE_BYTES, on, "{name}");
        }
        // the old size rule, still the meaning of `CARC_SSHARE_MIN`
        assert!(size_takes_pass(50_149_569, MIN_BYTES) && !size_takes_pass(48_089_375, MIN_BYTES));
    }

    /// `s_unique` is read from the text: three identical bodies of one class keep one, a body alone keeps itself.
    #[test]
    fn the_footprint_counts_the_bodies_a_class_keeps() {
        let body = |n: usize, k: usize| {
            format!(
                "pub(crate) fn u0_{n}_s(s: &mut D0) {{\n{}s.qv1 = 1u8;\nreturn;\n}}\n",
                "    let v1 = 1u8;\n".repeat(k)
            )
        };
        let src = format!(
            "pub struct D0 {{\n    pub qv1: u8,\n    pub qv2: u8,\n}}\n{}{}{}",
            body(1, 30),
            body(2, 30),
            body(3, 31)
        );
        let fp = footprint(&src, &T0);
        assert_eq!((fp.classes, fp.members), (1, 2), "{fp:?}");
        assert_eq!(fp.s_total, body(1, 30).len() * 2 + body(3, 31).len());
        assert_eq!(fp.s_unique(), body(1, 30).len() + body(3, 31).len());
    }

    /// The units and clusters of replicated instances are shared from 256 MiB of source: BlackParrot 1x1 loses 22 % cycles with them,
    /// 2x2 (557 MB) and 4x4 (2.0 GB) are the designs of sixteen tiles that run the same code.
    #[test]
    fn the_instance_rule_leaves_the_single_tile_designs_alone() {
        for (name, bytes, on) in [
            ("EL2", 48_089_375, false),
            ("BlackParrot 1x1", 62_857_990, false),
            ("C906", 114_108_297, false),
            ("BlackParrot 2x2", 556_959_827, true),
            ("BlackParrot 4x4", 2_045_847_889, true),
        ] {
            assert_eq!(size_takes_pass(bytes, INST_MIN_BYTES), on, "{name}");
        }
    }

    #[test]
    fn a_body_with_labelled_blocks_is_cut_at_its_own_closing_brace() {
        let src = "pub struct D0 {\n    pub qv1: u8,\n    pub qv2: u8,\n}\n\
pub(crate) fn u0_1_s(s: &mut D0) {\n'l1: {\ns.qv1 = 1u8;\n}\ns.qv2 = 2u8;\nreturn;\n}\n\
pub(crate) fn u0_2_s(s: &mut D0) {\n'l1: {\ns.qv1 = 3u8;\n}\ns.qv2 = 4u8;\nreturn;\n}\npub fn after() {}\n";
        let (out, st) = share(src, &T0);
        assert_eq!(st.shared_units, 2, "{out}");
        assert!(out.contains("pub fn after() {}"));
        assert_eq!(out.matches("s.qv2 =").count(), 0, "{out}");
        assert_eq!(out.matches("(*sh_p1) =").count(), 1, "{out}");
    }

    #[test]
    fn sharing_replaces_the_units_by_wrappers_of_one_function() {
        let src = "pub struct D0 {\n    pub g0: D0g0,\n    pub xb: [u8; 4],\n}\npub struct D0g0 {\n    pub qv1: u8,\n    pub qv2: u8,\n    pub qv3: u8,\n}\n\
#[inline(never)]\npub(crate) fn u0_1_s(s: &mut D0) {\nlet v0: u8 = s.g0.qv1 as u8;\ns.g0.qv2 = (v0) as u8;\nreturn;\n}\n\
#[inline(never)]\npub(crate) fn u0_2_s(s: &mut D0) {\nlet v5: u8 = s.g0.qv3 as u8;\ns.g0.qv2 = (v5) as u8;\nreturn;\n}\n";
        let (out, st) = share(src, &T0);
        assert_eq!(st.classes, 1, "{out}");
        assert_eq!(st.shared_units, 2);
        assert_eq!(out.matches("pub fn shs0(").count(), 1, "{out}");
        assert_eq!(out.matches("shs0(s, &T);").count(), 2, "{out}");
        assert!(out.contains("offset_of!(D0, g0.qv1)") && out.contains("offset_of!(D0, g0.qv3)"));
        // the same text with the values passed as arguments
        let (args, _) = share(src, &Cfg { table: false, ..T0 });
        assert_eq!(
            args.matches("shs0(core::ptr::addr_of_mut!(s.g0.q").count(),
            2,
            "{args}"
        );
        assert!(args.contains("addr_of_mut!(s.g0.qv1)") && args.contains("addr_of_mut!(s.g0.qv3)"));
    }

    /// Debug aid (not run by default): `SSHARE_REAL=<concatenated generated crates>` and `SSHARE_NAME=u0_523_s,u0_522_s`: the first difference of the normalised texts.
    #[test]
    #[ignore]
    fn debug_real_unit() {
        let (Ok(p), Ok(names)) = (std::env::var("SSHARE_REAL"), std::env::var("SSHARE_NAME"))
        else {
            return;
        };
        let src = std::fs::read_to_string(p).unwrap();
        let types = field_types(&src);
        let lines: Vec<&str> = src.lines().collect();
        let mut texts = Vec::new();
        let cfg = Cfg::from_env(usize::MAX);
        for name in names.split(',') {
            let i = lines
                .iter()
                .position(|l| {
                    l.contains(&format!("fn {name}(s: &mut D")) && parse_head(l, &cfg).is_some()
                })
                .unwrap();
            let (vis, nm, ty, kind, after) = parse_head(lines[i], &cfg).unwrap();
            let mut depth = brace_delta(lines[i]);
            let mut j = i;
            if depth > 0 {
                j += 1;
                while j < lines.len() {
                    depth += brace_delta(lines[j]);
                    if depth <= 0 {
                        break;
                    }
                    j += 1;
                }
            }
            let u = Unit {
                first: i,
                head: i,
                last: j,
                vis,
                name: nm,
                ty,
                kind,
                after,
            };
            let body = unit_body(&u, &lines).unwrap();
            let Some(n) = normalise(&body, "D0", &types["D0"], true, true, u.kind != UKind::S)
            else {
                eprintln!("{name}: does not normalise");
                continue;
            };
            let tys: Vec<&str> = n.places.iter().map(|p| p.1.as_str()).collect();
            eprintln!(
                "{name}: places {} idx {} lits {} calls {} len {}",
                n.places.len(),
                n.idx.len(),
                n.lits.len(),
                n.calls.len(),
                n.text.len()
            );
            texts.push((n.text.clone(), tys.join(","), name.to_string()));
        }
        let pairs = std::env::var_os("SSHARE_PAIRS").is_some();
        for w in texts.windows(2).step_by(if pairs { 2 } else { 1 }) {
            let (a, b) = (&w[0].0, &w[1].0);
            let k = a.bytes().zip(b.bytes()).position(|(x, y)| x != y);
            eprintln!("pair {} {}", w[0].2, w[1].2);
            eprintln!(
                "types equal {} text equal {} first diff at {:?}",
                w[0].1 == w[1].1,
                a == b,
                k
            );
            if let Some(k) = k {
                eprintln!(
                    "A: {}\nB: {}",
                    &a[k.saturating_sub(20)..(k + 70).min(a.len())],
                    &b[k.saturating_sub(20)..(k + 70).min(b.len())]
                );
            }
        }
    }
    #[test]
    #[ignore]
    fn debug_real_all() {
        let Ok(p) = std::env::var("SSHARE_REAL") else {
            return;
        };
        let src = std::fs::read_to_string(p).unwrap();
        let (_, st) = share(&src, &Cfg::from_env(usize::MAX));
        eprintln!(
            "units {} shared {} classes {} bytes {} -> {}",
            st.units, st.shared_units, st.classes, st.bytes_before, st.bytes_after
        );
    }
}
