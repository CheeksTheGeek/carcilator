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

/// The waveform format `$dumpvars` opens (`--trace`/`--trace-vcd`, `--trace-fst`, `--trace-saif`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TraceFormat {
    /// `--trace` and `--trace-vcd`.
    #[default]
    Vcd,
    /// `--trace-fst`.
    Fst,
    /// `--trace-saif`.
    Saif,
}

impl TraceFormat {
    /// The `carcilator_rt::native::trace::Format` variant name.
    pub(crate) fn rt_name(self) -> &'static str {
        match self {
            TraceFormat::Vcd => "Vcd",
            TraceFormat::Fst => "Fst",
            TraceFormat::Saif => "Saif",
        }
    }
}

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
    /// `--no-trace-top`: the top module's ports are not traced in the wrapper scope
    /// (V3LinkLevel clears `trace` on the primary IO); the module's own scope still holds them.
    pub no_top: bool,
    /// The format `$dumpvars` opens.
    pub format: TraceFormat,
    /// IEEE 1800-2023 21.7 `$dumpvars` (no `--trace*`): the model carries an `lrm_table` for the
    /// four-state VCD of `carcilator_rt::lrm_dump` instead of the Verilator-style `trace_table`.
    pub lrm: bool,
    /// The model name the wrapper scope carries when it is not in the top instance's name
    /// (`vlSymsp->name()`): `--main-top-name` of a `--binary` build, empty by default (no
    /// wrapper; the top ports then sit in `$rootio`). `None`: `TOP`.
    pub model_name: Option<String>,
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
            no_top: false,
            format: TraceFormat::default(),
            lrm: false,
            model_name: None,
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
        let field = (self.field)(i, v);
        self.var_decl(var, field, wrapper);
    }

    /// Declare `var`, stored in `World` field `field` (`None`: not laid out, not traced).
    fn var_decl(&mut self, var: &carc_ir::Var, field: Option<String>, wrapper: bool) {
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
        if self.o.max_width != 0 && sh.width > self.o.max_width && !sh.real {
            return;
        }
        let Some(field) = field else {
            return;
        };
        let lens: Vec<usize> = sh
            .unpacked
            .iter()
            .map(|(l, r)| ((l - r).unsigned_abs() + 1) as usize)
            .collect();
        let count: usize = lens.iter().product();
        if self.o.max_array != 0 && count > self.o.max_array as usize {
            return;
        }
        if self.o.structs
            && sh.unpacked.is_empty()
            && let Some(lines) = self.struct_lines(var.ty, name, &field, 0, kind, dir)
        {
            for l in lines {
                self.out.push_str(&l);
                self.out.push('\n');
                if wrapper {
                    let alias = match l.split_once(", Some(|w") {
                        Some((a, _)) => format!("{a}, None);"),
                        None => l.clone(),
                    };
                    self.top_ports.push(alias);
                }
            }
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
        let nd = sh.unpacked.len();
        if nd > 0 {
            let l = format!(
                "    t.push({name:?}, PrefixType::ArrayUnpacked, {}, {});",
                sh.unpacked[0].0, sh.unpacked[0].1
            );
            self.both(l, wrapper);
        }
        let mut prev: Vec<usize> = Vec::new();
        for e in 0..count {
            // Flat element `e` -> per-dimension indices.
            let mut idx = String::new();
            let mut ns = Vec::new();
            let mut rem = e;
            for k in 0..nd {
                let stride: usize = lens[k + 1..].iter().product();
                let n = rem / stride;
                rem %= stride;
                let _ = write!(idx, "[{n}]");
                ns.push(n);
            }
            // Scopes of the dimensions above the last one: `name` then `[i]` per level.
            let mut first_diff = 0;
            while first_diff + 1 < nd
                && first_diff < prev.len()
                && prev[first_diff] == ns[first_diff]
            {
                first_diff += 1;
            }
            for k in (first_diff + 1..prev.len().min(nd)).rev() {
                let _ = k;
                self.both("    t.pop();".to_string(), wrapper);
            }
            #[allow(clippy::needless_range_loop)]
            for k in first_diff..nd.saturating_sub(1) {
                let (l, r) = sh.unpacked[k + 1];
                let lo = sh.unpacked[k].0.min(sh.unpacked[k].1);
                let l = format!(
                    "    t.push(\"[{}]\", PrefixType::ArrayUnpacked, {l}, {r});",
                    lo + ns[k] as i32
                );
                self.both(l, wrapper);
            }
            prev = ns.clone();
            let code = self.code;
            self.code += span;
            let (nm, arr) = if nd == 0 {
                (name.to_string(), "None".to_string())
            } else {
                let lo = sh.unpacked[nd - 1].0.min(sh.unpacked[nd - 1].1);
                (String::new(), format!("Some({})", lo + ns[nd - 1] as i32))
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
        for _ in 0..nd {
            self.both("    t.pop();".to_string(), wrapper);
        }
    }

    fn both(&mut self, l: String, wrapper: bool) {
        self.out.push_str(&l);
        self.out.push('\n');
        if wrapper {
            self.top_ports.push(l);
        }
    }

    /// Declaration lines of a packed struct/union variable expanded into its members
    /// (`--trace-structs`), or `None` when `ty` is not one.
    fn struct_lines(
        &mut self,
        ty: carc_ir::TypeId,
        name: &str,
        field: &str,
        base: u32,
        kind: &str,
        dir: &str,
    ) -> Option<Vec<String>> {
        use carc_ir::{PackedView, Type};
        let Type::Bits {
            view: Some(view), ..
        } = self.d.types.get(ty)
        else {
            return None;
        };
        let (fields, pt) = match view {
            PackedView::Struct(f) => (f.clone(), "StructPacked"),
            PackedView::Union(f) => (f.clone(), "UnionPacked"),
            PackedView::Array { .. } => return None,
        };
        let mut out = vec![format!(
            "    t.push({name:?}, PrefixType::{pt}, {}, 0);",
            fields.len()
        )];
        for f in &fields {
            let mname = f.name.as_str().to_string();
            let lsb = base + f.lsb;
            if let Some(sub) = self.struct_lines(f.ty, &mname, field, lsb, kind, dir) {
                out.extend(sub);
                continue;
            }
            let Some(sh) = shape(self.d, f.ty) else {
                continue;
            };
            let w = sh.width;
            let form = if w == 1 && sh.packed.is_empty() {
                "Bit"
            } else if w <= 32 {
                "Bus"
            } else if w <= 64 {
                "Quad"
            } else {
                "Wide"
            };
            let (msb, lo) = match sh.packed.as_slice() {
                [(l, r)] => (*l, *r),
                _ => (w as i32 - 1, 0),
            };
            let span = match form {
                "Quad" => 2,
                "Wide" => w.div_ceil(32),
                _ => 1,
            };
            let code = self.code;
            self.code += span;
            out.push(format!(
                "    t.sig({code}, {mname:?}, TF::{form}, {msb}, {lo}, SigKind::{kind}, SigDirection::{dir}, SigType::{}, None, Some(|w: &World, o: &mut [u32]| put_slice(&w.{field}, {lsb}, {w}, o)));",
                sig_type(&sh)
            ));
        }
        out.push("    t.pop();".to_string());
        Some(out)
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
    packages: bool,
) -> String {
    if o.lrm {
        return lrm_table_code(d, field);
    }
    let top = d.tops[0];
    let full = d.insts[top].name.as_str();
    let (wrap, topn) = match full.split_once('.') {
        Some((a, b)) => (a.to_string(), b.to_string()),
        None => (
            o.model_name.clone().unwrap_or_else(|| "TOP".to_string()),
            full.to_string(),
        ),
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
    if packages {
        // Package scopes (`$unit` holds the compilation unit's variables).
        let mut pk_out = String::new();
        for (pid, pk) in d.packages.iter_enumerated() {
            let before = std::mem::take(&mut g.out);
            for (vid, var) in pk.vars.iter_enumerated() {
                g.var_decl(
                    var,
                    Some(format!("pk{}v{}", pid.index(), vid.index())),
                    false,
                );
            }
            let body = std::mem::replace(&mut g.out, before);
            if !body.is_empty() {
                let _ = writeln!(
                    pk_out,
                    "    t.push({:?}, PrefixType::ScopeModule, 0, 0);",
                    pk.name.as_str()
                );
                pk_out.push_str(&body);
                pk_out.push_str("    t.pop();\n");
            }
        }
        g.out.insert_str(0, &pk_out);
    }
    // The wrapper holds the top module's ports again (same codes) before the module scope.
    let mut s = String::from(
        "fn trace_table() -> &'static carcilator_rt::native::trace::Table<World> {\n    use carcilator_rt::native::trace::{Form as TF, PrefixType, SigDirection, SigKind, SigType, Table, put_bits, put_real, put_slice};\n    static TABLE: std::sync::OnceLock<Table<World>> = std::sync::OnceLock::new();\n    TABLE.get_or_init(|| {\n    let mut t: Table<World> = Table::default();\n",
    );
    let _ = writeln!(s, "    t.push({wrap:?}, PrefixType::ScopeModule, 0, 0);");
    if !o.no_top && !g.top_ports.is_empty() {
        // A model with no name has no wrapper scope to hold the top ports: they go in `$rootio`
        // (`V3TraceDecl` primary IO path).
        let rootio = wrap.is_empty();
        if rootio {
            s.push_str("    t.push(\"$rootio\", PrefixType::ScopeModule, 0, 0);\n");
        }
        for p in &g.top_ports {
            s.push_str(p);
            s.push('\n');
        }
        if rootio {
            s.push_str("    t.pop();\n");
        }
    }
    s.push_str(&g.out);
    s.push_str("    t.pop();\n    t\n    })\n}\n");
    s
}

/// The `fn lrm_table` source for a clause 21.7 `$dumpvars`: the walk of `carc_ir::lrm_walk` with a
/// getter over the `World` field of each variable (`None`: not laid out, read as all X).
pub(crate) fn lrm_table_code(d: &Design, field: &dyn Fn(usize, usize) -> Option<String>) -> String {
    use carc_ir::LrmWalk;
    let mut s = String::from(
        "fn lrm_table() -> &'static carcilator_rt::native::trace::LrmTable<World> {\n    use carcilator_rt::native::trace::{LrmTable, Sampled, put4, put4_event, put4_real};\n    static TABLE: std::sync::OnceLock<LrmTable<World>> = std::sync::OnceLock::new();\n    TABLE.get_or_init(|| {\n    let mut t: LrmTable<World> = LrmTable::default();\n",
    );
    for w in carc_ir::lrm_walk(d) {
        match w {
            LrmWalk::Push { name, kind } => {
                let _ = writeln!(s, "    t.push({name:?}, {kind:?});");
            }
            LrmWalk::Pop => s.push_str("    t.pop();\n"),
            LrmWalk::Var(v) => {
                let get = match field(v.inst.index(), v.var.index()) {
                    Some(f) if v.ty == "event" => {
                        format!("|w: &World, s: &mut Sampled| put4_event(&w.{f}, s)")
                    }
                    Some(f) if v.real => {
                        format!("|w: &World, s: &mut Sampled| put4_real(&w.{f}, s)")
                    }
                    Some(f) => format!("|w: &World, s: &mut Sampled| put4(&w.{f}, s)"),
                    None => {
                        let n = v.width.div_ceil(64);
                        format!(
                            "|_w: &World, s: &mut Sampled| {{ s.val.clear(); s.unk.clear(); s.unk.resize({n}, !0); }}"
                        )
                    }
                };
                let _ = writeln!(
                    s,
                    "    t.var({:?}, {:?}, {}, {}, {:?}, {get});",
                    v.name, v.ty, v.real, v.width, v.range
                );
                if let Some(dir) = v.port {
                    let _ = writeln!(s, "    t.port({dir});");
                }
            }
        }
    }
    s.push_str("    t\n    })\n}\n");
    s
}

/// Model methods that expose the table (`VerilatedModel::trace` / `trace_dump`).
pub(crate) const MODEL_METHODS: &str = "    fn trace<B: carcilator_rt::native::trace::Backend>(&mut self, tracer: &mut carcilator_rt::native::trace::Tracer<B>, _levels: u32) { trace_table().declare(tracer); }\n    fn trace_dump<B: carcilator_rt::native::trace::Backend>(&mut self, tracer: &mut carcilator_rt::native::trace::Tracer<B>) { trace_table().dump(tracer, &self.w); }\n";

/// Insert [`MODEL_METHODS`] into the generated `impl VerilatedModel`.
pub(crate) fn patch_model(main_rs: &str, o: &crate::TraceOpts) -> String {
    if o.lrm {
        return main_rs.to_string();
    }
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
