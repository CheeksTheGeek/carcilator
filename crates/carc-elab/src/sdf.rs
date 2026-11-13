// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `$sdf_annotate` (IEEE 1800-2023 clause 32).
//!
//! The SDF file is read while the call is elaborated (it has to exist then; relative names are
//! tried against the working directory and then the directory of the source file that makes the
//! call). The matching specify paths and timing checks of the annotated instances are given
//! their new delays by writes, at the point of the call, to the per-instance delay variables
//! (`specify.rs`), so the annotation takes effect in every engine at the time the task runs.

use crate::expr::Lower;
use crate::specify::{ALL_TR, SpecDest, TcCheck, TcEv, Tr, tr_pick};
use carc_ir::{BinOp, Const, Place, RealBinOp, TypeId, ValueId, VarId};
use sv_lang::{EdgeKind, Expression};

// ---------------------------------------------------------------------------------------------
// S-expression reader

#[derive(Debug, Clone)]
pub(crate) enum N {
    L(Vec<N>),
    A(String),
}

impl N {
    fn head(&self) -> Option<String> {
        match self {
            N::L(v) => match v.first() {
                Some(N::A(a)) => Some(a.to_ascii_uppercase()),
                _ => None,
            },
            N::A(_) => None,
        }
    }
    fn items(&self) -> &[N] {
        match self {
            N::L(v) => v,
            N::A(_) => &[],
        }
    }
    fn atom(&self) -> Option<&str> {
        match self {
            N::A(a) => Some(a),
            N::L(_) => None,
        }
    }
}

/// Parse an SDF text into its top-level list (comments `//` and `/* */` are skipped).
pub(crate) fn read_sexp(text: &str) -> Result<N, String> {
    let b: Vec<char> = text.chars().collect();
    let mut i = 0;
    let mut stack: Vec<Vec<N>> = vec![Vec::new()];
    while i < b.len() {
        let c = b[i];
        if c.is_whitespace() {
            i += 1;
        } else if c == '/' && b.get(i + 1) == Some(&'/') {
            while i < b.len() && b[i] != '\n' {
                i += 1;
            }
        } else if c == '/' && b.get(i + 1) == Some(&'*') {
            i += 2;
            while i + 1 < b.len() && !(b[i] == '*' && b[i + 1] == '/') {
                i += 1;
            }
            i += 2;
        } else if c == '(' {
            stack.push(Vec::new());
            i += 1;
        } else if c == ')' {
            let l = stack.pop().ok_or("unbalanced ')'")?;
            stack.last_mut().ok_or("unbalanced ')'")?.push(N::L(l));
            i += 1;
        } else if c == '"' {
            let mut s = String::new();
            i += 1;
            while i < b.len() && b[i] != '"' {
                if b[i] == '\\' && i + 1 < b.len() {
                    i += 1;
                }
                s.push(b[i]);
                i += 1;
            }
            i += 1;
            stack.last_mut().ok_or("bad string")?.push(N::A(s));
        } else {
            let mut s = String::new();
            while i < b.len() && !b[i].is_whitespace() && b[i] != '(' && b[i] != ')' && b[i] != '"'
            {
                if b[i] == '\\' && i + 1 < b.len() {
                    i += 1;
                }
                s.push(b[i]);
                i += 1;
            }
            stack.last_mut().ok_or("bad atom")?.push(N::A(s));
        }
    }
    if stack.len() != 1 {
        return Err("unbalanced '('".to_string());
    }
    let top = stack.pop().unwrap_or_default();
    Ok(top.into_iter().next().unwrap_or(N::L(vec![])))
}

// ---------------------------------------------------------------------------------------------
// SDF model

type Triple = [Option<f64>; 3];

/// `()` is `None`; `(1.3)` is a value for min, typ and max.
fn rvalue(n: &N) -> Option<Triple> {
    let items = n.items();
    let a = items.first()?.atom()?;
    if !a.contains(':') {
        let v: f64 = a.parse().ok()?;
        return Some([Some(v), Some(v), Some(v)]);
    }
    let mut t = [None; 3];
    for (k, p) in a.split(':').take(3).enumerate() {
        t[k] = p.trim().parse().ok();
    }
    Some(t)
}

/// A delay value: `(rvalue)` or `((rvalue) (reject) (error))`; the delay part.
fn deval(n: &N) -> Option<Triple> {
    match n.items().first() {
        Some(N::L(_)) => rvalue(&n.items()[0]),
        _ => rvalue(n),
    }
}

/// The pulse limits of a delay value of the form `((rvalue) (reject) (error))`; `None` for the
/// plain form, which resets the limits to the percentages of the delay (32.7).
type PulseLimits = Option<(Option<Triple>, Option<Triple>)>;

fn deval_pulses(n: &N) -> PulseLimits {
    match n.items().first() {
        Some(N::L(_)) => Some((
            n.items().get(1).and_then(rvalue),
            n.items().get(2).and_then(rvalue),
        )),
        _ => None,
    }
}

#[derive(Debug, Clone, Default)]
struct SPort {
    name: String,
    edge: Option<String>,
    cond: Option<String>,
}

/// A port of a timing check or path: `a`, `(posedge a)`, `(COND expr (posedge a))`.
fn sport(n: &N) -> SPort {
    match n {
        N::A(a) => SPort {
            name: base_name(a),
            ..Default::default()
        },
        N::L(items) => match n.head().as_deref() {
            Some("POSEDGE") | Some("NEGEDGE") | Some("01") | Some("10") | Some("0Z")
            | Some("Z1") | Some("1Z") | Some("Z0") | Some("0X") | Some("X1") | Some("1X")
            | Some("X0") => {
                let e = n.head().unwrap_or_default().to_ascii_lowercase();
                let mut p = items.get(1).map(sport).unwrap_or_default();
                p.edge = Some(e);
                p
            }
            Some("COND") | Some("SCOND") | Some("CCOND") => {
                let cond = items
                    .get(1)
                    .and_then(|c| c.atom())
                    .map(canon_cond)
                    .or_else(|| {
                        // an expression with spaces arrives as several atoms
                        let parts: Vec<&str> = items
                            .iter()
                            .skip(1)
                            .take_while(|x| x.atom().is_some())
                            .filter_map(|x| x.atom())
                            .collect();
                        (!parts.is_empty()).then(|| canon_cond(&parts.join("")))
                    });
                let mut p = items.last().map(sport).unwrap_or_default();
                p.cond = cond;
                p
            }
            _ => SPort::default(),
        },
    }
}

/// The name of a port reference: the last component of `a.b.c`, a bit select kept as written.
fn base_name(a: &str) -> String {
    a.rsplit(['.', '/']).next().unwrap_or(a).to_string()
}

/// Reduce an SDF condition to the form `specify::cond_key` gives the design's.
pub(crate) fn canon_cond(t: &str) -> String {
    let mut s: String = t.chars().filter(|c| !c.is_whitespace()).collect();
    s = s
        .replace("===", "==")
        .replace("!==", "!=")
        .replace('~', "!");
    for (from, to) in [
        ("1'b1", "1"),
        ("1'B1", "1"),
        ("1'b0", "0"),
        ("1'B0", "0"),
        ("'b1", "1"),
        ("'b0", "0"),
    ] {
        s = s.replace(from, to);
    }
    while s.starts_with('(') && s.ends_with(')') && s.len() > 2 {
        s = s[1..s.len() - 1].to_string();
    }
    s
}

#[derive(Debug, Clone)]
enum Entry {
    IoPath {
        src: SPort,
        dst: String,
        cond: Option<String>,
        condelse: bool,
        vals: Vec<Option<Triple>>,
        pulses: Vec<PulseLimits>,
    },
    /// `PATHPULSE`: only the pulse limits of the paths.
    PathPulse {
        src: SPort,
        dst: String,
        rej: Option<Triple>,
        err: Option<Triple>,
        /// `PATHPULSEPERCENT`: the values are percentages of the delay.
        percent: bool,
    },
    Device {
        port: Option<String>,
        vals: Vec<Option<Triple>>,
    },
    /// `PORT`, `NETDELAY`, `INTERCONNECT`: the delay to a load port.
    Interconnect {
        /// The source of an `INTERCONNECT` (empty for `PORT` and `NETDELAY`).
        src: Vec<String>,
        dst: Vec<String>,
        vals: Vec<Option<Triple>>,
    },
    Check {
        kind: String,
        ports: Vec<SPort>,
        vals: Vec<Option<Triple>>,
    },
    /// `LABEL`: the new value of specparam `name` (32.4.3).
    Label { name: String, val: Triple },
}

struct Cell {
    celltype: String,
    /// Instance path components; empty with `wild` for `*`.
    instance: Vec<String>,
    wild: bool,
    blocks: Vec<(bool, Vec<Entry>)>,
}

struct Sdf {
    /// Power of ten of seconds.
    exp: i32,
    cells: Vec<Cell>,
}

fn split_path(p: &str, div: char) -> Vec<String> {
    p.split(div)
        .filter(|x| !x.is_empty())
        .map(str::to_string)
        .collect()
}

fn parse_timescale(n: &N) -> i32 {
    let txt: String = n.items().iter().skip(1).filter_map(|x| x.atom()).collect();
    let digits: String = txt.chars().take_while(|c| c.is_ascii_digit()).collect();
    let unit: String = txt.chars().skip(digits.len()).collect();
    let mag = match digits.as_str() {
        "10" => 1,
        "100" => 2,
        _ => 0,
    };
    mag + match unit.trim() {
        "s" => 0,
        "ms" => -3,
        "us" => -6,
        "ps" => -12,
        "fs" => -15,
        _ => -9,
    }
}

fn entries_of(block: &N, div: char, out: &mut Vec<Entry>) {
    for e in block.items().iter().skip(1) {
        entry_of(e, div, None, false, out);
    }
}

fn entry_of(e: &N, div: char, cond: Option<String>, condelse: bool, out: &mut Vec<Entry>) {
    let items = e.items();
    match e.head().as_deref() {
        Some("COND") if items.len() >= 3 => {
            let parts: Vec<&str> = items[1..items.len() - 1]
                .iter()
                .filter_map(|x| x.atom())
                .collect();
            entry_of(
                &items[items.len() - 1],
                div,
                Some(canon_cond(&parts.join(""))),
                false,
                out,
            );
        }
        Some("CONDELSE") if items.len() >= 2 => {
            entry_of(&items[items.len() - 1], div, None, true, out)
        }
        Some("IOPATH") if items.len() >= 4 => {
            let src = sport(&items[1]);
            let dst = items[2].atom().map(base_name).unwrap_or_default();
            // a `(RETAIN ...)` between the ports and the values is skipped
            let ds: Vec<&N> = items[3..]
                .iter()
                .filter(|x| x.head().as_deref() != Some("RETAIN"))
                .collect();
            out.push(Entry::IoPath {
                src,
                dst,
                cond,
                condelse,
                vals: ds.iter().map(|x| deval(x)).collect(),
                pulses: ds.iter().map(|x| deval_pulses(x)).collect(),
            });
        }
        Some(k @ ("PATHPULSE" | "PATHPULSEPERCENT")) if items.len() >= 4 => {
            out.push(Entry::PathPulse {
                src: sport(&items[1]),
                dst: items[2].atom().map(base_name).unwrap_or_default(),
                rej: rvalue(&items[3]),
                err: items.get(4).and_then(rvalue),
                percent: k == "PATHPULSEPERCENT",
            })
        }
        Some("DEVICE") => {
            let (port, rest) = match items.get(1) {
                Some(N::A(a)) => (Some(base_name(a)), &items[2..]),
                _ => (None, &items[1..]),
            };
            out.push(Entry::Device {
                port,
                vals: rest.iter().map(deval).collect(),
            });
        }
        Some("PORT") | Some("NETDELAY") if items.len() >= 3 => out.push(Entry::Interconnect {
            src: Vec::new(),
            dst: split_path(items[1].atom().unwrap_or(""), div),
            vals: items[2..].iter().map(deval).collect(),
        }),
        Some("INTERCONNECT") if items.len() >= 4 => out.push(Entry::Interconnect {
            src: split_path(items[1].atom().unwrap_or(""), div),
            dst: split_path(items[2].atom().unwrap_or(""), div),
            vals: items[3..].iter().map(deval).collect(),
        }),
        Some(k)
            if matches!(
                k,
                "SETUP"
                    | "HOLD"
                    | "SETUPHOLD"
                    | "RECOVERY"
                    | "REMOVAL"
                    | "RECREM"
                    | "SKEW"
                    | "BIDIRECTSKEW"
                    | "WIDTH"
                    | "PERIOD"
                    | "NOCHANGE"
            ) =>
        {
            let np = if matches!(k, "WIDTH" | "PERIOD") {
                1
            } else {
                2
            };
            let ports: Vec<SPort> = items.iter().skip(1).take(np).map(sport).collect();
            let vals = items
                .iter()
                .skip(1 + np)
                .filter(|x| {
                    !matches!(
                        x.head().as_deref(),
                        Some("SCOND") | Some("CCOND") | Some("COND")
                    )
                })
                .map(rvalue)
                .collect();
            out.push(Entry::Check {
                kind: k.to_string(),
                ports,
                vals,
            });
        }
        _ => {}
    }
}

fn parse_sdf(text: &str) -> Result<Sdf, String> {
    let root = read_sexp(text)?;
    if root.head().as_deref() != Some("DELAYFILE") {
        return Err("not an SDF file (no DELAYFILE)".to_string());
    }
    let mut exp = -9;
    let mut div = '.';
    let mut cells = Vec::new();
    for n in root.items().iter().skip(1) {
        match n.head().as_deref() {
            Some("TIMESCALE") => exp = parse_timescale(n),
            Some("DIVIDER") => {
                if let Some(c) = n
                    .items()
                    .get(1)
                    .and_then(|x| x.atom())
                    .and_then(|a| a.chars().next())
                {
                    div = c;
                }
            }
            Some("CELL") => {
                let mut cell = Cell {
                    celltype: String::new(),
                    instance: Vec::new(),
                    wild: false,
                    blocks: Vec::new(),
                };
                for c in n.items().iter().skip(1) {
                    match c.head().as_deref() {
                        Some("CELLTYPE") => {
                            cell.celltype = c
                                .items()
                                .get(1)
                                .and_then(|x| x.atom())
                                .unwrap_or("")
                                .to_string();
                        }
                        Some("INSTANCE") => {
                            let p = c.items().get(1).and_then(|x| x.atom()).unwrap_or("");
                            if p == "*" {
                                cell.wild = true;
                            } else {
                                let mut comps: Vec<String> = Vec::new();
                                for part in p.split(div) {
                                    if part == "*" {
                                        cell.wild = true;
                                    } else if !part.is_empty() {
                                        comps.push(part.to_string());
                                    }
                                }
                                cell.instance = comps;
                            }
                        }
                        Some("LABEL") => {
                            for b in c.items().iter().skip(1) {
                                let inc = b.head().as_deref() == Some("INCREMENT");
                                let mut es = Vec::new();
                                for l in b.items().iter().skip(1) {
                                    let (Some(name), Some(v)) = (
                                        l.items().first().and_then(|x| x.atom()),
                                        l.items().get(1),
                                    ) else {
                                        continue;
                                    };
                                    let val = match v.atom() {
                                        Some(a) => rvalue(&N::L(vec![N::A(a.to_string())])),
                                        None => rvalue(v),
                                    };
                                    if let Some(val) = val {
                                        es.push(Entry::Label {
                                            name: name.to_string(),
                                            val,
                                        });
                                    }
                                }
                                cell.blocks.push((inc, es));
                            }
                        }
                        Some("DELAY") | Some("TIMINGCHECK") => {
                            for b in c.items().iter().skip(1) {
                                let inc = b.head().as_deref() == Some("INCREMENT");
                                let mut es = Vec::new();
                                if matches!(
                                    b.head().as_deref(),
                                    Some("ABSOLUTE") | Some("INCREMENT")
                                ) {
                                    entries_of(b, div, &mut es);
                                } else {
                                    entry_of(b, div, None, false, &mut es);
                                }
                                cell.blocks.push((inc, es));
                            }
                        }
                        _ => {}
                    }
                }
                cells.push(cell);
            }
            _ => {}
        }
    }
    Ok(Sdf { exp, cells })
}

// ---------------------------------------------------------------------------------------------
// Annotation

struct Mtm {
    sel: usize,
    scale: [f64; 3],
    from: u8, // 0 mtm, 1 min, 2 typ, 3 max
}

impl Mtm {
    fn pick(&self, t: &Triple) -> Option<f64> {
        let base = |i: usize| t[i].or(t[1]).or(t[0]).or(t[2]);
        let v = match self.from {
            1 => t[0].or(t[1]).or(t[2])?,
            2 => t[1].or(t[0]).or(t[2])?,
            3 => t[2].or(t[1]).or(t[0])?,
            _ => base(self.sel)?,
        };
        Some(v * self.scale[self.sel])
    }
}

/// The twelve transition values an SDF delay value list gives (Table 32-4); `None` keeps the
/// current delay of that transition.
fn sdf_transitions(vals: &[Option<f64>]) -> [Option<f64>; 12] {
    let m = vals.len();
    let mut out = [None; 12];
    if ![1usize, 2, 3, 6, 12].contains(&m) {
        return out;
    }
    for (i, t) in ALL_TR.iter().enumerate() {
        out[i] = tr_pick(m, *t, |k| vals[k]);
    }
    out
}

fn num_args(lw: &mut Lower<'_, '_, '_, '_>, e: Expression<'_>, i: usize) -> Option<String> {
    let a = *e.operands().get(i)?;
    let a = if a.kind() == sv_lang_kinds::ExpressionKind::Conversion {
        *a.operands().first()?
    } else {
        a
    };
    let _ = lw;
    a.string_literal_value()
}

pub(crate) fn sdf_annotate<'d>(
    lw: &mut Lower<'_, '_, 'd, '_>,
    e: Expression<'d>,
    ty: TypeId,
) -> ValueId {
    let sp = e.source_range();
    let args = e.operands();
    if lw.cx.mode.no_timing {
        let void = lw.b.types().void();
        return lw.b.konst(void, Const::Aggregate(vec![]));
    }
    let Some(file) = num_args(lw, e, 0) else {
        lw.unsup(
            sp,
            "$sdf_annotate with a file name that is not a string literal",
        );
        return lw.poison(ty);
    };
    // where to read the file from
    let mut text = std::fs::read_to_string(&file).ok();
    if text.is_none()
        && let Some(l) = lw.cx.design.session().resolve_location(sp.start)
        && let Some(dir) = std::path::Path::new(&l.file).parent()
    {
        text = std::fs::read_to_string(dir.join(&file)).ok();
    }
    let Some(text) = text else {
        lw.unsup(sp, &format!("$sdf_annotate: cannot read '{file}'"));
        return lw.poison(ty);
    };
    let sdf = match parse_sdf(&text) {
        Ok(s) => s,
        Err(m) => {
            lw.unsup(sp, &format!("$sdf_annotate: '{file}': {m}"));
            return lw.poison(ty);
        }
    };
    // arguments 3.. : config file, log file, mtm_spec, scale_factors, scale_type
    let mut mtm = Mtm {
        sel: 1,
        scale: [1.0; 3],
        from: 0,
    };
    if let Some(s) = num_args(lw, e, 4) {
        match s.to_ascii_uppercase().as_str() {
            "MINIMUM" => mtm.sel = 0,
            "MAXIMUM" => mtm.sel = 2,
            _ => {}
        }
    }
    if let Some(s) = num_args(lw, e, 5) {
        let v: Vec<f64> = s.split(':').filter_map(|x| x.trim().parse().ok()).collect();
        if v.len() == 3 {
            mtm.scale = [v[0], v[1], v[2]];
        }
    }
    if let Some(s) = num_args(lw, e, 6) {
        mtm.from = match s.to_ascii_uppercase().as_str() {
            "FROM_MINIMUM" => 1,
            "FROM_TYPICAL" => 2,
            "FROM_MAXIMUM" => 3,
            _ => 0,
        };
    }
    // the scope: the module instance argument, or the module that makes the call
    let from = lw.cx.info().rep_inst;
    let scope = match args
        .get(1)
        .filter(|a| a.kind() != sv_lang_kinds::ExpressionKind::EmptyArgument)
    {
        Some(a) => match a
            .referenced_symbol()
            .and_then(|s| lw.cx.tree.by_sym.get(&s.id()).copied())
        {
            Some(t) => t,
            None => {
                lw.unsup(sp, "$sdf_annotate: the scope is not a module instance");
                return lw.poison(ty);
            }
        },
        None => from,
    };
    let mut ctx = Ctx {
        from,
        mtm,
        exp: sdf.exp,
        warned: Vec::new(),
        labels: std::collections::HashMap::new(),
        ic_src: std::collections::HashMap::new(),
    };
    for cell in &sdf.cells {
        for t in resolve_instances(lw, scope, cell) {
            apply_cell(lw, &mut ctx, t, cell);
        }
    }
    for w in &ctx.warned {
        eprintln!("%Warning-SDFANNOT: {file}: {w}");
    }
    let void = lw.b.types().void();
    lw.b.konst(void, Const::Aggregate(vec![]))
}

struct Ctx {
    from: usize,
    mtm: Mtm,
    exp: i32,
    warned: Vec<String>,
    /// Current value of an annotated specparam, by instance and name.
    labels: std::collections::HashMap<(usize, String), f64>,
    /// The source of the last `INTERCONNECT` to a load port, by instance and load.
    ic_src: std::collections::HashMap<(usize, String), String>,
}

/// The instances an SDF cell applies to.
fn resolve_instances(lw: &Lower<'_, '_, '_, '_>, scope: usize, cell: &Cell) -> Vec<usize> {
    let tree = &lw.cx.tree;
    let defname = |t: usize| lw.cx.all[tree.def[t]].body.name().to_string();
    let child = |t: usize, name: &str| -> Option<usize> {
        tree.children[t]
            .iter()
            .copied()
            .find(|&c| tree.name[c] == name || tree.name[c].replace(['\\', ' '], "") == name)
    };
    // `(INSTANCE u)` names `u` below the scope; the scope's own name is accepted too, since the
    // scope argument is often the cell instance itself
    let mut cur = scope;
    let mut ok = true;
    let mut comps: &[String] = &cell.instance;
    if let Some(first) = comps.first()
        && child(cur, first).is_none()
        && tree.name[cur] == *first
    {
        comps = &comps[1..];
    }
    for c in comps {
        match child(cur, c) {
            Some(n) => cur = n,
            None => {
                ok = false;
                break;
            }
        }
    }
    if !ok {
        return Vec::new();
    }
    if !cell.wild {
        return vec![cur];
    }
    // a wildcard: every instance of the cell type at or below the instance
    let mut out = Vec::new();
    let mut stack = vec![cur];
    while let Some(t) = stack.pop() {
        if defname(t) == cell.celltype {
            out.push(t);
        }
        for &c in tree.children[t].iter().rev() {
            stack.push(c);
        }
    }
    out
}

fn place_of(lw: &Lower<'_, '_, '_, '_>, ctx: &Ctx, t: usize, v: VarId) -> Option<Place> {
    if t == ctx.from {
        return Some(Place::Var(v));
    }
    Some(Place::Hier(lw.cx.tree.rel_path(ctx.from, t)?, v))
}

fn time_factor(lw: &Lower<'_, '_, '_, '_>, ctx: &Ctx, t: usize) -> f64 {
    let d = ctx.exp - i32::from(lw.cx.all[lw.cx.tree.def[t]].time_exp);
    10f64.powi(d)
}

/// `place = value` (absolute) or `place += value` (increment), the result not below `floor`.
fn set_real(lw: &mut Lower<'_, '_, '_, '_>, place: Place, value: f64, inc: bool, clamp: bool) {
    let real = lw.b.types().real();
    let v = lw.b.konst(real, Const::Real(value));
    let v = if inc {
        let cur = lw.b.read(place.clone(), real);
        lw.b.emit(real, carc_ir::Op::RealBin(RealBinOp::Add, cur, v))
    } else {
        v
    };
    let v = if clamp {
        let z = lw.b.konst(real, Const::Real(0.0));
        let bit = lw.b.types().bits(1, false, false);
        let neg = lw.b.emit(bit, carc_ir::Op::RealBin(RealBinOp::Lt, v, z));
        let l = lw.b.local("$sdfv", real);
        lw.b.assign(Place::Local(l), v);
        let (then, join) = (lw.b.new_block(), lw.b.new_block());
        lw.b.branch(neg, then, join);
        lw.b.switch_to(then);
        lw.b.assign(Place::Local(l), z);
        lw.b.jump(join);
        lw.b.switch_to(join);
        lw.b.read(Place::Local(l), real)
    } else {
        v
    };
    lw.b.assign(place, v);
    let _ = BinOp::Add;
}

fn apply_cell(lw: &mut Lower<'_, '_, '_, '_>, ctx: &mut Ctx, t: usize, cell: &Cell) {
    let tdef = lw.cx.tree.def[t];
    let all = lw.cx.all;
    let info = &all[tdef];
    let tf = time_factor(lw, ctx, t);
    for (inc, entries) in &cell.blocks {
        for en in entries {
            match en {
                Entry::PathPulse {
                    src,
                    dst,
                    rej,
                    err,
                    percent,
                } => {
                    let r = rej.as_ref().and_then(|t| ctx.mtm.pick(t)).map(|x| x * tf);
                    let e = err
                        .as_ref()
                        .and_then(|t| ctx.mtm.pick(t))
                        .map(|x| x * tf)
                        .or(r);
                    let pl = Pulses {
                        rej: vec![r],
                        err: vec![e],
                        plain: false,
                        only: true,
                        percent: *percent,
                    };
                    let mut hit = false;
                    for d in info.pdests.iter().filter(|d| !d.mipd && d.name == *dst) {
                        apply_paths(
                            lw,
                            ctx,
                            t,
                            d,
                            Some(src),
                            None,
                            false,
                            &[],
                            &pl,
                            *inc,
                            &mut hit,
                        );
                    }
                    if !hit {
                        ctx.warned.push(format!(
                            "no specify path matches PATHPULSE {} {} in instance {}",
                            src.name, dst, lw.cx.tree.name[t]
                        ));
                    }
                }
                Entry::IoPath {
                    src,
                    dst,
                    cond,
                    condelse,
                    vals,
                    pulses,
                } => {
                    let vs: Vec<Option<f64>> = vals
                        .iter()
                        .map(|v| v.as_ref().and_then(|t| ctx.mtm.pick(t)).map(|x| x * tf))
                        .collect();
                    let pick = |t: &Option<Triple>| {
                        t.as_ref().and_then(|t| ctx.mtm.pick(t)).map(|x| x * tf)
                    };
                    let pl = Pulses {
                        rej: pulses
                            .iter()
                            .map(|p| p.as_ref().and_then(|(r, _)| pick(r)))
                            .collect(),
                        err: pulses
                            .iter()
                            .map(|p| p.as_ref().and_then(|(_, e)| pick(e)))
                            .collect(),
                        plain: pulses.iter().all(|p| p.is_none()),
                        only: false,
                        percent: false,
                    };
                    let mut hit = false;
                    for d in info.pdests.iter().filter(|d| !d.mipd && d.name == *dst) {
                        apply_paths(
                            lw,
                            ctx,
                            t,
                            d,
                            Some(src),
                            cond.as_deref(),
                            *condelse,
                            &vs,
                            &pl,
                            *inc,
                            &mut hit,
                        );
                    }
                    if !hit {
                        ctx.warned.push(format!(
                            "no specify path matches IOPATH {} {} in instance {}",
                            src.name, dst, lw.cx.tree.name[t]
                        ));
                    }
                }
                Entry::Device { port, vals } => {
                    let vs: Vec<Option<f64>> = vals
                        .iter()
                        .map(|v| v.as_ref().and_then(|t| ctx.mtm.pick(t)).map(|x| x * tf))
                        .collect();
                    let mut hit = false;
                    for d in info
                        .pdests
                        .iter()
                        .filter(|d| !d.mipd && port.as_ref().is_none_or(|p| d.name == *p))
                    {
                        let pl = Pulses {
                            rej: Vec::new(),
                            err: Vec::new(),
                            plain: true,
                            only: false,
                            percent: false,
                        };
                        apply_paths(lw, ctx, t, d, None, None, false, &vs, &pl, *inc, &mut hit);
                    }
                    if !hit {
                        ctx.warned.push(format!(
                            "no specify path for DEVICE in instance {}",
                            lw.cx.tree.name[t]
                        ));
                    }
                }
                Entry::Interconnect { src, dst, vals } => {
                    // One delay slot per load port: two sources of one load cannot have unique delays
                    // (32.4.4), the later annotation replaces the earlier one for every source.
                    if !src.is_empty() {
                        let key = (t, dst.join("."));
                        let from = src.join(".");
                        match ctx.ic_src.get(&key) {
                            Some(prev) if *prev != from => ctx.warned.push(format!(
                                "INTERCONNECT {from} {} follows one from {prev}: a load port has one interconnect delay for all its sources (unique per-source delays are not supported)",
                                dst.join(".")
                            )),
                            _ => {}
                        }
                        ctx.ic_src.insert(key, from);
                    }
                    let vs: Vec<Option<f64>> = vals
                        .iter()
                        .map(|v| v.as_ref().and_then(|t| ctx.mtm.pick(t)).map(|x| x * tf))
                        .collect();
                    apply_interconnect(lw, ctx, t, dst, &vs, *inc);
                }
                Entry::Label { name, val } => {
                    let Some(sp) = info.sparam_list.iter().find(|p| p.name == *name) else {
                        ctx.warned.push(format!(
                            "LABEL {name}: no specparam of that name in instance {}",
                            lw.cx.tree.name[t]
                        ));
                        continue;
                    };
                    let Some(v) = ctx.mtm.pick(val).map(|x| x * tf) else {
                        continue;
                    };
                    let cur = ctx
                        .labels
                        .get(&(t, name.clone()))
                        .copied()
                        .unwrap_or(sp.init);
                    let nv = if *inc { cur + v } else { v };
                    ctx.labels.insert((t, name.clone()), nv);
                    if let Some(pl) = place_of(lw, ctx, t, sp.var) {
                        set_real(lw, pl, nv, false, false);
                    }
                    // every delay or limit expression that names it is evaluated again (32.4.3)
                    let ov = |n: &str| -> Option<f64> {
                        ctx.labels.get(&(t, n.to_string())).copied().or_else(|| {
                            info.sparam_list
                                .iter()
                                .find(|p| p.name == n)
                                .map(|p| p.init)
                        })
                    };
                    let mut upd: Vec<(VarId, Vec<f64>)> = Vec::new();
                    for d in info.pdests.iter().filter(|d| !d.mipd) {
                        for p in &d.paths {
                            let mut names = Vec::new();
                            for e in &p.dexprs {
                                crate::specify::specparams_of(*e, &mut names);
                            }
                            if !names.contains(name) || upd.iter().any(|(v, _)| *v == p.arr) {
                                continue;
                            }
                            let vals: Option<Vec<f64>> = p
                                .dexprs
                                .iter()
                                .map(|e| crate::specify::eval_with(*e, &ov).map(|x| x.max(0.0)))
                                .collect();
                            if let Some(vals) = vals {
                                upd.push((p.arr, crate::specify::expand_delays(&vals).to_vec()));
                            }
                        }
                    }
                    let mut lupd: Vec<(VarId, f64)> = Vec::new();
                    for c in &info.tchecks {
                        for (i, e) in c.lim_exprs.iter().enumerate() {
                            let Some(e) = e else { continue };
                            let mut names = Vec::new();
                            crate::specify::specparams_of(*e, &mut names);
                            if names.contains(name)
                                && let Some(x) = crate::specify::eval_with(*e, &ov)
                            {
                                lupd.push((c.lims[i], x));
                            }
                        }
                    }
                    for (arr, vals) in upd {
                        let Some(base) = place_of(lw, ctx, t, arr) else {
                            continue;
                        };
                        for (k, x) in vals.iter().enumerate() {
                            let i = lw.b.sint(32, k as i64);
                            let pp = Place::Index(Box::new(base.clone()), i);
                            set_real(lw, pp, *x, false, false);
                        }
                    }
                    for (var, x) in lupd {
                        if let Some(pl) = place_of(lw, ctx, t, var) {
                            set_real(lw, pl, x, false, false);
                        }
                    }
                }
                Entry::Check { kind, ports, vals } => {
                    let vs: Vec<Option<f64>> = vals
                        .iter()
                        .map(|v| v.as_ref().and_then(|t| ctx.mtm.pick(t)).map(|x| x * tf))
                        .collect();
                    let mut hit = false;
                    for c in &info.tchecks {
                        apply_check(lw, ctx, t, c, kind, ports, &vs, *inc, &mut hit);
                    }
                    if !hit {
                        ctx.warned.push(format!(
                            "no timing check matches {kind} in instance {}",
                            lw.cx.tree.name[t]
                        ));
                    }
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_paths(
    lw: &mut Lower<'_, '_, '_, '_>,
    ctx: &mut Ctx,
    t: usize,
    d: &SpecDest<'_>,
    src: Option<&SPort>,
    cond: Option<&str>,
    condelse: bool,
    vs: &[Option<f64>],
    pl: &Pulses,
    inc: bool,
    hit: &mut bool,
) {
    let tr = sdf_transitions(vs);
    let rtr = sdf_transitions(&pl.rej);
    let etr = sdf_transitions(&pl.err);
    let mut done: Vec<VarId> = Vec::new();
    for leg in &d.legs {
        let p = &d.paths[leg.path];
        let s = &d.srcs[leg.src];
        if let Some(sp) = src {
            if s.name != sp.name {
                continue;
            }
            if let Some(e) = &sp.edge {
                let ok = match s.edge {
                    EdgeKind::PosEdge => e == "posedge",
                    EdgeKind::NegEdge => e == "negedge",
                    _ => false,
                };
                if !ok {
                    continue;
                }
            }
        }
        if condelse && !p.ifnone {
            continue;
        }
        if let Some(c) = cond
            && p.cond_key.as_deref() != Some(c)
        {
            continue;
        }
        if done.contains(&p.arr) {
            continue;
        }
        done.push(p.arr);
        *hit = true;
        let Some(base) = place_of(lw, ctx, t, p.arr) else {
            continue;
        };
        for (k, v) in tr.iter().enumerate() {
            if let Some(v) = v
                && !pl.only
            {
                let i = lw.b.sint(32, k as i64);
                let pp = Place::Index(Box::new(base.clone()), i);
                set_real(lw, pp, *v, inc, true);
            }
        }
        // pulse limits (32.7): an annotated delay without limits puts them back to the default
        // (the whole delay); `()` keeps them; PATHPULSE sets them alone
        let Some(lbase) = place_of(lw, ctx, t, p.lim) else {
            continue;
        };
        let lim_set = |lw: &mut Lower<'_, '_, '_, '_>, idx: usize, v: f64| {
            let i = lw.b.sint(32, idx as i64);
            let pp = Place::Index(Box::new(lbase.clone()), i);
            set_real(lw, pp, v, false, false);
        };
        let (dr, de) = (
            crate::specify::pct_marker(lw.cx.mode.pulse_r),
            crate::specify::pct_marker(lw.cx.mode.pulse_e),
        );
        let apply = |lw: &mut Lower<'_, '_, '_, '_>, idx: usize, v: f64| {
            let i = lw.b.sint(32, idx as i64);
            let pp = Place::Index(Box::new(lbase.clone()), i);
            if pl.percent {
                set_real(
                    lw,
                    pp,
                    crate::specify::pct_marker(v.clamp(0.0, 100.0) as i64),
                    false,
                    false,
                );
            } else if inc {
                // INCREMENT mode: the limit moves by the value, never below 0 (32.7); a limit still at its
                // default is its percentage of the delay
                let real = lw.b.types().real();
                let bit = lw.b.types().bits(1, false, false);
                let cur = lw.b.read(pp.clone(), real);
                let di = lw.b.sint(32, (idx % 12) as i64);
                let delay = lw.b.read(Place::Index(Box::new(base.clone()), di), real);
                let z = lw.b.konst(real, Const::Real(0.0));
                let m15 = lw.b.konst(real, Const::Real(-1.5));
                let l = lw.b.local("$sdfl", real);
                lw.b.assign(Place::Local(l), cur);
                let neg = lw.b.emit(bit, carc_ir::Op::RealBin(RealBinOp::Lt, cur, z));
                let (t1, j1) = (lw.b.new_block(), lw.b.new_block());
                lw.b.branch(neg, t1, j1);
                lw.b.switch_to(t1);
                lw.b.assign(Place::Local(l), delay);
                let pct =
                    lw.b.emit(bit, carc_ir::Op::RealBin(RealBinOp::Le, cur, m15));
                let (t2, j2) = (lw.b.new_block(), lw.b.new_block());
                lw.b.branch(pct, t2, j2);
                lw.b.switch_to(t2);
                let two = lw.b.konst(real, Const::Real(2.0));
                let hundred = lw.b.konst(real, Const::Real(100.0));
                let nc =
                    lw.b.emit(real, carc_ir::Op::RealBin(RealBinOp::Sub, z, cur));
                let p =
                    lw.b.emit(real, carc_ir::Op::RealBin(RealBinOp::Sub, nc, two));
                let f =
                    lw.b.emit(real, carc_ir::Op::RealBin(RealBinOp::Mul, p, delay));
                let dv =
                    lw.b.emit(real, carc_ir::Op::RealBin(RealBinOp::Div, f, hundred));
                lw.b.assign(Place::Local(l), dv);
                lw.b.jump(j2);
                lw.b.switch_to(j2);
                lw.b.jump(j1);
                lw.b.switch_to(j1);
                let base_v = lw.b.read(Place::Local(l), real);
                let add = lw.b.konst(real, Const::Real(v));
                let sum =
                    lw.b.emit(real, carc_ir::Op::RealBin(RealBinOp::Add, base_v, add));
                let neg2 = lw.b.emit(bit, carc_ir::Op::RealBin(RealBinOp::Lt, sum, z));
                let l2 = lw.b.local("$sdfl2", real);
                lw.b.assign(Place::Local(l2), sum);
                let (t3, j3) = (lw.b.new_block(), lw.b.new_block());
                lw.b.branch(neg2, t3, j3);
                lw.b.switch_to(t3);
                lw.b.assign(Place::Local(l2), z);
                lw.b.jump(j3);
                lw.b.switch_to(j3);
                let out = lw.b.read(Place::Local(l2), real);
                lw.b.assign(pp, out);
            } else {
                set_real(lw, pp, v.max(0.0), false, false);
            }
        };
        for k in 0..12 {
            if pl.plain && tr[k].is_some() && !pl.only {
                lim_set(lw, k, dr);
                lim_set(lw, 12 + k, de);
            }
            if let Some(r) = rtr[k] {
                apply(lw, k, r);
            }
            if let Some(e) = etr[k] {
                apply(lw, 12 + k, e);
            }
        }
    }
}

/// The pulse limits of an SDF delay value list.
struct Pulses {
    rej: Vec<Option<f64>>,
    err: Vec<Option<f64>>,
    /// Every value is the plain form: the limits return to the percentages of the delay.
    plain: bool,
    /// `PATHPULSE`: no delay is annotated.
    only: bool,
    /// `PATHPULSEPERCENT`: the limits are percentages of the delay (32.7).
    percent: bool,
}

fn port_matches(sp: &SPort, ev: &TcEv<'_>) -> bool {
    if sp.name != ev.name {
        return false;
    }
    if let Some(e) = &sp.edge {
        let ok = match e.as_str() {
            "posedge" => ev.edge_txt == "posedge",
            "negedge" => ev.edge_txt == "negedge",
            other => ev.edge_txt.eq_ignore_ascii_case(other),
        };
        if !ok {
            return false;
        }
    }
    if let Some(c) = &sp.cond
        && ev.cond_key.as_deref() != Some(c.as_str())
    {
        return false;
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn apply_check(
    lw: &mut Lower<'_, '_, '_, '_>,
    ctx: &mut Ctx,
    t: usize,
    c: &TcCheck<'_>,
    kind: &str,
    ports: &[SPort],
    vs: &[Option<f64>],
    inc: bool,
    hit: &mut bool,
) {
    // which design check names (and limit positions) a SDF check annotates (Table 32-2)
    let v = |i: usize| vs.get(i).copied().flatten();
    let targets: &[(&str, &[(usize, usize)])] = match kind {
        "SETUP" => &[("$setup", &[(0, 0)]), ("$setuphold", &[(0, 0)])],
        "HOLD" => &[("$hold", &[(0, 0)]), ("$setuphold", &[(1, 0)])],
        "SETUPHOLD" => &[
            ("$setup", &[(0, 0)]),
            ("$hold", &[(0, 1)]),
            ("$setuphold", &[(0, 0), (1, 1)]),
        ],
        "RECOVERY" => &[("$recovery", &[(0, 0)]), ("$recrem", &[(0, 0)])],
        "REMOVAL" => &[("$removal", &[(0, 0)]), ("$recrem", &[(1, 0)])],
        "RECREM" => &[
            ("$recovery", &[(0, 0)]),
            ("$removal", &[(0, 1)]),
            ("$recrem", &[(0, 0), (1, 1)]),
        ],
        "SKEW" => &[("$skew", &[(0, 0)]), ("$timeskew", &[(0, 0)])],
        "BIDIRECTSKEW" => &[("$fullskew", &[(0, 0), (1, 1)])],
        "WIDTH" => &[("$width", &[(0, 0)])],
        "PERIOD" => &[("$period", &[(0, 0)])],
        "NOCHANGE" => &[("$nochange", &[(0, 0), (1, 1)])],
        _ => &[],
    };
    let Some((_, lims)) = targets.iter().find(|(n, _)| *n == c.cname) else {
        return;
    };
    // SDF lists the data signal first for SETUP/HOLD/SETUPHOLD and the reference first for the
    // recovery family; names decide, so try both orders
    let (r, d) = (c.evs.first(), c.evs.get(1));
    let ok = match (ports.len(), r, d) {
        (1, Some(r), None) => port_matches(&ports[0], r),
        (2, Some(r), Some(d)) => {
            (port_matches(&ports[0], r) && port_matches(&ports[1], d))
                || (port_matches(&ports[0], d) && port_matches(&ports[1], r))
        }
        _ => false,
    };
    if !ok {
        return;
    }
    *hit = true;
    for &(li, vi) in *lims {
        let (Some(val), Some(&var)) = (v(vi), c.lims.get(li)) else {
            continue;
        };
        if let Some(pl) = place_of(lw, ctx, t, var) {
            set_real(lw, pl, val, inc, false);
        }
    }
}

#[allow(dead_code)]
fn _t(_: Tr) {}

/// An interconnect delay (`PORT`, `NETDELAY`, `INTERCONNECT`): the delay of the load port, the
/// input port delay of the instance that owns it (32.4.4).
fn apply_interconnect(
    lw: &mut Lower<'_, '_, '_, '_>,
    ctx: &mut Ctx,
    t: usize,
    dst: &[String],
    vs: &[Option<f64>],
    inc: bool,
) {
    let Some((port, inst)) = dst.split_last() else {
        return;
    };
    let tree = &lw.cx.tree;
    let mut cur = t;
    for c in inst {
        let found = tree.children[cur]
            .iter()
            .copied()
            .find(|&x| tree.name[x] == *c || tree.name[x].replace(['\\', ' '], "") == *c);
        match found {
            Some(n) => cur = n,
            None => {
                ctx.warned
                    .push(format!("interconnect load {} not found", dst.join(".")));
                return;
            }
        }
    }
    let all = lw.cx.all;
    let info = &all[lw.cx.tree.def[cur]];
    let Some(d) = info.pdests.iter().find(|d| d.mipd && d.name == *port) else {
        ctx.warned.push(format!(
            "interconnect delay to {} is not annotated (the port of a module without a specify block, or not a plain input)",
            dst.join(".")
        ));
        return;
    };
    let tr = sdf_transitions(vs);
    let Some(base) = place_of(lw, ctx, cur, d.paths[0].arr) else {
        return;
    };
    for (k, v) in tr.iter().enumerate() {
        if let Some(v) = v {
            let i = lw.b.sint(32, k as i64);
            let pl = Place::Index(Box::new(base.clone()), i);
            set_real(lw, pl, *v, inc, true);
        }
    }
}
