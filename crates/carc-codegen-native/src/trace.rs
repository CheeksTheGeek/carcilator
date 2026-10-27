// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Waveform tracing of generated models (`--trace`, `--trace-vcd`, `--trace-fst`,
//! `--trace-saif`, `$dumpvars`).
//!
//! The generator turns the elaborated [`Design`] into a `fn trace_table()` that builds a
//! `carcilator_rt::native::trace::Table<World>`: the scopes of every instance, one declaration
//! per traced variable (or per element of an unpacked array) and a typed getter over the
//! `World` field that stores it. `carcilator_rt` declares the table with the
//! [`carcilator_trace::Tracer`] once and dumps it once per time step. All option filtering
//! (`--trace-depth`, `--trace-max-width`, `--trace-max-array`, `--trace-params`,
//! `--trace-underscore`) happens here, at generation time, so the run-time cost of a model
//! built without `--trace` is exactly zero: there is no table and `trace_dump` is the trait's
//! empty default.
//!
//! Verilator code read: `V3TraceDecl.cpp` (a scope per instance, the top-level ports repeated
//! in a wrapper scope named after the model, aliases share a code), `V3Trace.cpp` (what is
//! traced), `V3Options.cpp` (`--trace-*`). Departure: Verilator emits per-signal `chg*` C++;
//! here the table is data and the change detection is the tracer's.

use crate::vpi::{Shape, shape};
use carc_ir::{DefKind, Design, Idx, InstId, PortDir, Resolution, VarKind};
use std::fmt::Write as _;

/// `--trace-*` settings that shape the table (`V3Options`).
#[derive(Clone, Debug)]
pub struct TraceOpts {
    /// `--trace-depth N` (0: every level).
    pub depth: u32,
    /// `--trace-params` (default on).
    pub params: bool,
    /// `--trace-max-width N`: wider signals are not traced.
    pub max_width: u32,
    /// `--trace-max-array N`: unpacked arrays with more elements are not traced.
    pub max_array: u32,
    /// `--trace-underscore`: trace names starting with `_`.
    pub underscore: bool,
    /// `--trace-structs`.
    pub structs: bool,
}

impl Default for TraceOpts {
    fn default() -> Self {
        TraceOpts {
            depth: 0,
            params: true,
            max_width: 4096,
            max_array: 32,
            underscore: false,
            structs: false,
        }
    }
}

struct Gen<'a> {
    d: &'a Design,
    o: &'a TraceOpts,
    field: &'a dyn Fn(usize, usize) -> Option<String>,
    code: u32,
    out: String,
    /// Ports of the top instance: `(name, code, ...)` for the wrapper scope.
    top_ports: Vec<String>,
}

fn sig_type(sh: &Shape) -> &'static str {
    if sh.real {
        return "Double";
    }
    match (sh.width, sh.signed, sh.four) {
        (32, true, true) => "Integer",
        (32, true, false) => "Int",
        (16, true, false) => "ShortInt",
        (64, true, false) => "LongInt",
        (8, true, false) => "Byte",
        (_, _, true) => "Logic",
        _ => "Bit",
    }
}

impl Gen<'_> {
    fn traced(&self, name: &str, var: &carc_ir::Var) -> bool {
        if var.attrs.no_trace || name.is_empty() {
            return false;
        }
        // Compiler temporaries (`__Vtemp`, `__V...`) never reach a waveform.
        if name.starts_with("__") {
            return false;
        }
        if name.starts_with('_') && !self.o.underscore {
            return false;
        }
        true
    }

    /// Declare variable `v` of instance `i`. With `io` set, `dir` is also recorded for the
    /// top-wrapper alias list.
    fn var(&mut self, i: usize, v: usize, wrapper: bool) {
        let def = &self.d.defs[self.d.insts[InstId::new(i)].def];
        let var = &def.vars[carc_ir::VarId::new(v)];
        let name = var.name.as_str();
        if !self.traced(name, var) {
            return;
        }
        let (kind, dir) = match &var.kind {
            VarKind::Param { .. } if !self.o.params => return,
            VarKind::Param { .. } => ("Parameter", "None"),
            VarKind::Variable { .. } => ("Var", "None"),
            VarKind::Port { dir } => (
                "Var",
                match dir {
                    PortDir::Input => "Input",
                    PortDir::Output => "Output",
                    _ => "Inout",
                },
            ),
            VarKind::Net { resolution, .. } => (
                match resolution {
                    Resolution::Wand => "Triand",
                    Resolution::Wor => "Trior",
                    Resolution::Tri0 => "Tri0",
                    Resolution::Tri1 => "Tri1",
                    Resolution::Trireg => "Trireg",
                    _ => "Wire",
                },
                "None",
            ),
        };
        let Some(sh) = shape(self.d, var.ty) else {
            return;
        };
        if sh.width > self.o.max_width && !sh.real {
            return;
        }
        let Some(field) = (self.field)(i, v) else {
            return;
        };
        let lens: Vec<usize> = sh
            .unpacked
            .iter()
            .map(|(l, r)| ((l - r).unsigned_abs() + 1) as usize)
            .collect();
        let count: usize = lens.iter().product();
        if count > self.o.max_array as usize {
            return;
        }
        let form = if sh.real {
            "Double"
        } else if sh.width == 1 && sh.packed.is_empty() {
            "Bit"
        } else if sh.width <= 32 {
            "Bus"
        } else if sh.width <= 64 {
            "Quad"
        } else {
            "Wide"
        };
        let (msb, lsb) = match sh.packed.as_slice() {
            [(l, r)] => (*l, *r),
            _ => (sh.width as i32 - 1, 0),
        };
        let span = match form {
            "Quad" | "Double" => 2,
            "Wide" => sh.width.div_ceil(32),
            _ => 1,
        };
        let get_fn = if sh.real { "put_real" } else { "put_bits" };
        for e in 0..count {
            // Flat element `e` -> per-dimension indices.
            let mut idx = String::new();
            let mut label = String::new();
            let mut rem = e;
            for (k, (l, r)) in sh.unpacked.iter().enumerate() {
                let stride: usize = lens[k + 1..].iter().product();
                let n = rem / stride;
                rem %= stride;
                let _ = write!(idx, "[{n}]");
                let lo = (*l).min(*r);
                let _ = write!(label, "[{}]", lo + n as i32);
            }
            let code = self.code;
            self.code += span;
            let (nm, arr) = if sh.unpacked.len() == 1 {
                let lo = sh.unpacked[0].0.min(sh.unpacked[0].1);
                (name.to_string(), format!("Some({})", lo + e as i32))
            } else {
                (format!("{name}{label}"), "None".to_string())
            };
            let _ = writeln!(
                self.out,
                "    t.sig({code}, {nm:?}, TF::{form}, {msb}, {lsb}, SigKind::{kind}, SigDirection::{dir}, SigType::{}, {arr}, Some(|w: &World, o: &mut [u32]| {get_fn}(&w.{field}{idx}, o)));",
                sig_type(&sh)
            );
            if wrapper {
                self.top_ports.push(format!(
                    "    t.sig({code}, {nm:?}, TF::{form}, {msb}, {lsb}, SigKind::{kind}, SigDirection::{dir}, SigType::{}, {arr}, None);",
                    sig_type(&sh)
                ));
            }
        }
    }

    fn scope(&mut self, i: usize, name: &str, depth: u32) {
        let inst = &self.d.insts[InstId::new(i)];
        let def = &self.d.defs[inst.def];
        let ty = match def.kind {
            DefKind::Interface => "ScopeInterface",
            _ => "ScopeModule",
        };
        let _ = writeln!(self.out, "    t.push({name:?}, PrefixType::{ty}, 0, 0);");
        let nvars = def.vars.len();
        for v in 0..nvars {
            let is_port = matches!(def.vars[carc_ir::VarId::new(v)].kind, VarKind::Port { .. });
            self.var(i, v, depth == 1 && is_port);
        }
        let kids = inst.children.clone();
        if self.o.depth == 0 || depth < self.o.depth {
            for c in kids {
                let cn = self.d.insts[c].name.as_str().to_string();
                self.scope(c.index(), &cn, depth + 1);
            }
        }
        self.out.push_str("    t.pop();\n");
    }
}

/// The `fn trace_table` source. `field(inst, var)` names the `World` field holding a variable
/// (`None`: the emitter did not lay it out, so it is not traced). The top instance is named
/// `<model>.<module>` under a driver main and plain `<module>` otherwise; Verilator's default
/// model name is `TOP`.
pub(crate) fn table_code(
    d: &Design,
    o: &TraceOpts,
    field: &dyn Fn(usize, usize) -> Option<String>,
) -> String {
    let top = d.tops[0];
    let full = d.insts[top].name.as_str();
    let (wrap, topn) = match full.split_once('.') {
        Some((a, b)) => (a.to_string(), b.to_string()),
        None => ("TOP".to_string(), full.to_string()),
    };
    let mut g = Gen {
        d,
        o,
        field,
        code: 1,
        out: String::new(),
        top_ports: Vec::new(),
    };
    g.scope(top.index(), &topn, 1);
    // The wrapper holds the top module's ports again (same codes) before the module scope.
    let mut s = String::from(
        "fn trace_table() -> &'static carcilator_rt::native::trace::Table<World> {\n    use carcilator_rt::native::trace::{Form as TF, PrefixType, SigDirection, SigKind, SigType, Table, put_bits, put_real};\n    static TABLE: std::sync::OnceLock<Table<World>> = std::sync::OnceLock::new();\n    TABLE.get_or_init(|| {\n    let mut t: Table<World> = Table::default();\n",
    );
    let _ = writeln!(s, "    t.push({wrap:?}, PrefixType::ScopeModule, 0, 0);");
    for p in &g.top_ports {
        s.push_str(p);
        s.push('\n');
    }
    s.push_str(&g.out);
    s.push_str("    t.pop();\n    t\n    })\n}\n");
    s
}

/// Model methods that expose the table (`VerilatedModel::trace` / `trace_dump`).
pub(crate) const MODEL_METHODS: &str = "    fn trace<B: carcilator_rt::native::trace::Backend>(&mut self, tracer: &mut carcilator_rt::native::trace::Tracer<B>, _levels: u32) { trace_table().declare(tracer); }\n    fn trace_dump<B: carcilator_rt::native::trace::Backend>(&mut self, tracer: &mut carcilator_rt::native::trace::Tracer<B>) { trace_table().dump(tracer, &self.w); }\n";

/// Insert [`MODEL_METHODS`] into the generated `impl VerilatedModel`.
pub(crate) fn patch_model(main_rs: &str) -> String {
    let pat = "    fn events_pending(&self) -> bool {";
    match main_rs.find(pat) {
        Some(p) => {
            let mut s = main_rs.to_string();
            s.insert_str(p, MODEL_METHODS);
            s
        }
        None => main_rs.to_string(),
    }
}
