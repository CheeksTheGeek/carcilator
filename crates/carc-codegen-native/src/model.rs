// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The generated `V<top>` class (design-v2 section 3.3, `docs/model-api.md`): typed top-level
//! port fields over the static partition, `VerilatedModel` and `PortAccess` implementations, and
//! an optional Rust testbench entry.
//!
//! Verilator read: `V3EmitCModel.cpp` `emitHeader` (the port members are public typed fields,
//! lines 66-330: `VerilatedModel` base, public port members, constructors) and `emitImplementation`
//! (723+: `eval_step` at 470, `final`). Departure:
//! Verilator's ports are the model's storage; here the state struct holds native fields of the
//! width class (u8..u128), so `V<top>` keeps pub typed fields per port plus a `u64`-limb mirror
//! for `PortAccess`. `eval_step` copies inputs in (typed fields win unless the limbs were
//! changed since the last sync), runs the static `eval`, and copies every port back out.

use crate::fast::{nat_width, ty};
use crate::stat::Plan;
use carc_ir::{Design, Idx, PortDir, VarKind};
use std::fmt::Write as _;

/// One top-level port of the model.
struct Port {
    name: String,
    var: usize,
    width: u32,
    signed: bool,
    dir: &'static str,
}

fn ident(n: &str) -> String {
    let mut s: String = n
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if s.starts_with(|c: char| c.is_ascii_digit()) {
        s.insert(0, '_');
    }
    // A Verilog port may be named like a Rust keyword (`in`, `type`, `ref`, `match`, ...).
    const KW: &[&str] = &[
        "as", "break", "const", "continue", "crate", "else", "enum", "extern", "false", "fn",
        "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref",
        "return", "self", "static", "struct", "super", "trait", "true", "type", "unsafe", "use",
        "where", "while", "async", "await", "dyn", "abstract", "become", "box", "do", "final",
        "macro", "override", "priv", "typeof", "unsized", "virtual", "yield", "try", "gen",
    ];
    if KW.contains(&s.as_str()) {
        s.push('_');
    }
    s
}

/// The kernel entry points of the model class. `Kernel<World>` is generic, so rustc instantiates each method the model
/// class names in the crate of the class, and a split design builds that crate (start-up code) at opt-level 0: every
/// `eval()` of a Rust testbench ran the scheduler unoptimised. These are not start-up names, so the packer puts them in a
/// hot crate and the generic code is instantiated there (lane v9-o0hot; the cut `run_kernel` makes for `real_main`).
const KERNEL_ENTRIES: &str = r#"#[inline(never)]
fn eval_kernel(k: &mut Kernel<World>, w: &mut World) {
    k.eval_timed(w);
    // `eval_end_step`: a `$dumpvars` opened a model-internal dumper.
    k.end_step(w);
}

#[inline(never)]
fn preponed_kernel(k: &mut Kernel<World>, w: &mut World) {
    k.run_preponed(w);
}

#[inline(never)]
fn notify_input(k: &mut Kernel<World>, cell: u32, width: u32, now: u128) {
    if k.watched(cell) {
        k.notify_u(cell, width, now);
    }
}

#[inline(never)]
fn finals_kernel(k: &mut Kernel<World>, w: &mut World) {
    k.run_finals(w);
    k.dump_close();
}

#[inline(never)]
fn next_time_kernel(k: &Kernel<World>) -> Option<u64> {
    k.next_time()
}
"#;

/// [`KERNEL_ENTRIES`]; `CARC_NO_MODEL_KERNEL_FNS=1` makes them `inline(always)`, which instantiates the generic kernel code in
/// the crate of the model class again (measurement switch).
fn kernel_entries() -> String {
    if std::env::var_os("CARC_NO_MODEL_KERNEL_FNS").is_some() {
        KERNEL_ENTRIES.replace("#[inline(never)]", "#[inline(always)]")
    } else {
        KERNEL_ENTRIES.to_string()
    }
}

/// The `V<top>` class for a design whose top has only natively typed ports, else `None`.
pub(crate) fn model_code(design: &Design, plan: &Plan, model: &str) -> Option<String> {
    let def = &design.defs[design.insts[design.tops[0]].def];
    let kernel_entries = kernel_entries();
    let mut ports = Vec::new();
    for (vid, var) in def.vars.iter_enumerated() {
        let VarKind::Port { dir } = &var.kind else {
            continue;
        };
        let dir = match dir {
            PortDir::Input => "Input",
            PortDir::Output => "Output",
            _ => return None,
        };
        let w = nat_width(design, design.insts[design.tops[0]].def, vid)?;
        let signed = design.types.bits_info(var.ty)?.signed;
        ports.push(Port {
            name: var.name.as_str().to_string(),
            var: vid.index(),
            width: w,
            signed,
            dir,
        });
    }
    let _ = plan;
    let mut s = String::new();
    let (mut fields, mut inits, mut pinfo, mut pget, mut pget_mut, mut pw) = (
        String::new(),
        String::new(),
        String::new(),
        String::new(),
        String::new(),
        String::new(),
    );
    let (mut from_limbs, mut push_in, mut pull_out) = (String::new(), String::new(), String::new());
    for p in &ports {
        let (n, t, i) = (ident(&p.name), ty(p.width), p.var);
        let nl = p.width.div_ceil(64);
        let _ = writeln!(
            fields,
            "    pub {n}: {t},\n    l_{n}: [u64; {nl}],\n    s_{n}: [u64; {nl}],"
        );
        let _ = writeln!(
            inits,
            "            {n}: 0,\n            l_{n}: [0; {nl}],\n            s_{n}: [0; {nl}],"
        );
        let _ = writeln!(
            pinfo,
            "    PortInfo {{ name: {:?}, width: {}, dir: PortDir::{}, signed: {} }},",
            p.name, p.width, p.dir, p.signed
        );
        let _ = writeln!(pget, "            {:?} => &self.l_{n},", p.name);
        let _ = writeln!(pget_mut, "            {:?} => &mut self.l_{n},", p.name);
        let _ = writeln!(pw, "            {:?} => {},", p.name, p.width);
        let lim = if nl == 1 {
            format!("self.l_{n}[0] as {t}")
        } else {
            format!("(self.l_{n}[0] as u128 | (self.l_{n}[1] as u128) << 64) as {t}")
        };
        let to_lim = if nl == 1 {
            format!("self.l_{n}[0] = self.{n} as u64;")
        } else {
            format!("self.l_{n}[0] = self.{n} as u64; self.l_{n}[1] = (self.{n} >> 64) as u64;")
        };
        let mask = if p.width == crate::fast::tbits(p.width) {
            String::new()
        } else {
            format!(" & {}", crate::fast::lit((1u128 << p.width) - 1, p.width))
        };
        if p.dir == "Input" {
            let _ = writeln!(
                from_limbs,
                "        if self.l_{n} != self.s_{n} {{ self.{n} = ({lim}){mask}; }}"
            );
            // Dynamic code waiting on the input (an edge or change term) is told of the change.
            let _ = writeln!(
                push_in,
                "        if self.w.sd.v{i} != self.{n} {{\n            self.w.sd.v{i} = self.{n};\n            notify_input(&mut self.k, {i}, {}, self.{n} as u128);\n        }}",
                p.width
            );
        }
        let _ = writeln!(
            pull_out,
            "        self.{n} = self.w.sd.v{i};\n        {to_lim}\n        self.s_{n} = self.l_{n};"
        );
    }
    let _ = write!(
        s,
        r#"
// ---- the model class -------------------------------------------------------------------
use carcilator_rt::model::{{ContextRef, PortAccess, PortDir, PortInfo, VerilatedModel}};

{kernel_entries}
static PORTS: [PortInfo; {np}] = [
{pinfo}];

pub struct {model} {{
    ctx: ContextRef,
    name: String,
    w: World,
    k: Kernel<World>,
{fields}}}

impl VerilatedModel for {model} {{
    fn with_name(ctx: &ContextRef, name: &str) -> Self {{
        ctx.check_new_model(name);
        // The shared context's command line is the model's: construction already runs the
        // initialisers (`$value$plusargs` in a variable initialiser).
        let mut c0 = Context::new();
        let (loaded, args) = ctx.with(|c| (c.args_loaded(), c.command_args.clone()));
        if loaded {{
            c0.command_args(&args);
        }}
        let (mut k, w) = make(c0);
        // Covergroups constructed by initialisers live in the kernel's own context; the shared
        // one is swapped in for every step, so hand the coverage database over.
        ctx.with(|c| c.cov = std::mem::take(&mut k.ctx.cov));
        ctx.with(|c| c.adopt_rng(&k.ctx));
        // The design's time unit and precision belong to the shared context the step lends out.
        ctx.with(|c| {{
            c.time_unit = k.ctx.time_unit;
            c.time_precision = k.ctx.time_precision;
        }});
        let mut m = Self {{
            ctx: ctx.clone(),
            name: name.to_owned(),
            w,
            k,
{inits}        }};
        m.pull_ports();
        m
    }}
    fn name(&self) -> &str {{ &self.name }}
    fn model_name(&self) -> &str {{ {model:?} }}
    fn context(&self) -> &ContextRef {{ &self.ctx }}
    fn vpi_access(&mut self) -> Option<carcilator_rt::native::vpi::Access> {{
        Some(carcilator_rt::native::vpi::Access {{
            w: (&mut self.w as *mut World).cast(),
            k: (&mut self.k as *mut Kernel<World>).cast(),
            ctx: self.ctx.as_ptr(),
        }})
    }}
    fn eval_step(&mut self) {{
{from_limbs}{push_in}        // The kernel owns a `Context`; lend it the shared one for the step.
        self.ctx.with(|c| std::mem::swap(c, &mut self.k.ctx));
        eval_kernel(&mut self.k, &mut self.w);
        self.ctx.with(|c| std::mem::swap(c, &mut self.k.ctx));
        self.pull_ports();
    }}
    fn final_(&mut self) {{
        self.ctx.with(|c| std::mem::swap(c, &mut self.k.ctx));
        finals_kernel(&mut self.k, &mut self.w);
        self.ctx.with(|c| std::mem::swap(c, &mut self.k.ctx));
    }}
    fn events_pending(&self) -> bool {{ next_time_kernel(&self.k).is_some() }}
    fn next_time_slot(&self) -> u64 {{ next_time_kernel(&self.k).unwrap_or(0) }}
}}

impl {model} {{
    fn pull_ports(&mut self) {{
{pull_out}    }}
}}

impl PortAccess for {model} {{
    fn ports() -> &'static [PortInfo] {{ &PORTS }}
    fn port(&self, name: &str) -> Option<&[u64]> {{
        Some(match name {{
{pget}            _ => return None,
        }})
    }}
    fn port_mut(&mut self, name: &str) -> Option<&mut [u64]> {{
        Some(match name {{
{pget_mut}            _ => return None,
        }})
    }}
    fn port_width(&self, name: &str) -> Option<u32> {{
        Some(match name {{
{pw}            _ => return None,
        }})
    }}
}}
"#,
        np = ports.len()
    );
    Some(s)
}

/// Name of the model class for the top module `name`.
pub(crate) fn model_name(design: &Design) -> String {
    let def = &design.defs[design.insts[design.tops[0]].def];
    format!("V{}", ident(def.name.as_str()))
}

/// The `V<top>` class of a hierarchical design on the event kernel: `carc-interp`'s
/// `InterpModel` over generated state. Ports are limb shadows of the top instance's bit-typed
/// ports (the unknown plane is dropped, as `InterpModel` does); inputs changed through
/// `port_mut` are driven into the net at the next `eval` by an external driver, like
/// `Interp::set_input`; the design starts (`start`) on the first `eval`, like `Interp::start`.
pub(crate) fn hier_model_code(cx: &crate::body::Cx, top: usize) -> String {
    let d = cx.d;
    let kernel_entries = kernel_entries();
    let model = model_name(d);
    // Every top module's ports. With several tops a port name that more than one of them has is
    // prefixed `<top>.` (Verilator: `<top>__02E<port>`), as `Interp::top_port_list`.
    let multi = d.tops.len() > 1;
    let mut count: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    if multi {
        for &t in &d.tops {
            for v in d.defs[d.insts[t].def].vars.iter() {
                if matches!(v.kind, VarKind::Port { .. }) {
                    *count.entry(v.name.as_str()).or_default() += 1;
                }
            }
        }
    }
    let (mut infos, mut fields, mut inits, mut pget, mut pget_mut, mut pw) = (
        String::new(),
        String::new(),
        String::new(),
        String::new(),
        String::new(),
        String::new(),
    );
    let (mut drives, mut push_in, mut pull_out) = (String::new(), String::new(), String::new());
    let mut np = 0usize;
    let _ = top;
    let ports: Vec<_> = d
        .tops
        .iter()
        .flat_map(|&t| {
            d.defs[d.insts[t].def]
                .vars
                .iter_enumerated()
                .map(move |(vid, var)| (t.index(), vid, var))
        })
        .collect();
    for (top, vid, var) in ports {
        let VarKind::Port { dir } = &var.kind else {
            continue;
        };
        let Some(bi) = d.types.bits_info(var.ty) else {
            continue;
        };
        let loc = cx.var_loc(top, vid.index());
        let full_name = if multi && count.get(var.name.as_str()).copied().unwrap_or(0) > 1 {
            format!(
                "{}.{}",
                d.insts[carc_ir::InstId::new(top)].name.as_str(),
                var.name.as_str()
            )
        } else {
            var.name.as_str().to_string()
        };
        let (k, w, name) = (np, bi.width, full_name.as_str());
        np += 1;
        let input = crate::hier::is_input(dir);
        let pd = match dir {
            PortDir::Input => "Input",
            PortDir::Output => "Output",
            _ => "Inout",
        };
        let nl = (w as usize).div_ceil(64).max(1);
        let _ = writeln!(
            infos,
            "    PortInfo {{ name: {name:?}, width: {w}, dir: PortDir::{pd}, signed: {} }},",
            bi.signed
        );
        let _ = writeln!(fields, "    l{k}: Vec<u64>,\n    p{k}: Vec<u64>,");
        let _ = writeln!(
            inits,
            "            l{k}: vec![0; {nl}],\n            p{k}: vec![0; {nl}],"
        );
        let _ = writeln!(pget, "            {name:?} => &self.l{k},");
        let _ = writeln!(pget_mut, "            {name:?} => &mut self.l{k},");
        let _ = writeln!(pw, "            {name:?} => {w},");
        let f = &loc.field;
        let c = loc.cell;
        let four = bi.four_state;
        if input {
            let store = match loc.net {
                Some(res) => {
                    let df = loc.net_field();
                    format!(
                        "let dr = {}usize; let pos = match w.{df}.iter().position(|d| d.0 == dr) {{ Some(p) => p, None => {{ w.{df}.push((dr, BitVec::all_z({w}))); w.{df}.len() - 1 }} }}; w.{df}[pos].1 = nv; let r = net::resolve_net({res}, &w.{df}, &w.strn, &w.{f}); w.{f} = ops::fit(r, {w}, {four});",
                        crate::hier::EXT_DRIVER
                    )
                }
                None => format!("w.{f} = nv;"),
            };
            let _ = writeln!(
                drives,
                "fn drive{k}(w: &mut World, k: &mut Kernel<World>, nv: BitVec) {{\n    let nv = ops::fit(nv, {w}, {four});\n    {store}\n    if k.watched({c}) {{ k.notify({c}, &w.{f}); }}\n}}\n"
            );
            let _ = writeln!(
                push_in,
                "        if self.l{k} != self.p{k} {{\n            let mut l = self.l{k}.clone();\n            mask_to_width(&mut l, {w});\n            let bv = BitVec::from_planes({w}, &l, &vec![0u64; {nl}]);\n            drive{k}(&mut self.w, &mut self.k, bv);\n            self.p{k} = self.l{k}.clone();\n        }}"
            );
        }
        let _ = writeln!(
            pull_out,
            "        {{\n            let l = m_limbs(&self.w.{f}, {w});\n            {}self.l{k} = l;\n        }}",
            if input {
                format!("self.p{k} = l.clone();\n            ")
            } else {
                String::new()
            }
        );
    }
    format!(
        r#"
// ---- the model class -------------------------------------------------------------------
use carcilator_rt::model::{{ContextRef, PortAccess, PortDir, PortInfo, VerilatedModel, mask_to_width}};

{kernel_entries}
static PORTS: [PortInfo; {np}] = [
{infos}];

fn m_limbs(b: &BitVec, width: u32) -> Vec<u64> {{
    let n = (width as usize).div_ceil(64).max(1);
    let (val, unk) = (b.val_plane(), b.unk_plane());
    let mut v: Vec<u64> = (0..n)
        .map(|i| val.get(i).copied().unwrap_or(0) & !unk.get(i).copied().unwrap_or(0))
        .collect();
    mask_to_width(&mut v, width);
    v
}}

{drives}
pub struct {model} {{
    ctx: ContextRef,
    name: String,
    started: bool,
    w: World,
    k: Kernel<World>,
{fields}}}

impl VerilatedModel for {model} {{
    fn with_name(ctx: &ContextRef, name: &str) -> Self {{
        ctx.check_new_model(name);
        // The shared context's command line is the model's: construction already runs the
        // initialisers (`$value$plusargs` in a variable initialiser).
        let mut c0 = Context::new();
        let (loaded, args) = ctx.with(|c| (c.args_loaded(), c.command_args.clone()));
        if loaded {{
            c0.command_args(&args);
        }}
        let (mut k, w) = make(c0);
        // Covergroups constructed by initialisers live in the kernel's own context; the shared
        // one is swapped in for every step, so hand the coverage database over.
        ctx.with(|c| c.cov = std::mem::take(&mut k.ctx.cov));
        ctx.with(|c| c.adopt_rng(&k.ctx));
        ctx.with(|c| {{
            c.time_unit = k.ctx.time_unit;
            c.time_precision = k.ctx.time_precision;
        }});
        let mut m = Self {{
            ctx: ctx.clone(),
            name: name.to_owned(),
            started: false,
            w,
            k,
{inits}        }};
        m.pull_ports();
        m
    }}
    fn name(&self) -> &str {{ &self.name }}
    fn model_name(&self) -> &str {{ {model:?} }}
    fn context(&self) -> &ContextRef {{ &self.ctx }}
    fn vpi_access(&mut self) -> Option<carcilator_rt::native::vpi::Access> {{
        Some(carcilator_rt::native::vpi::Access {{
            w: (&mut self.w as *mut World).cast(),
            k: (&mut self.k as *mut Kernel<World>).cast(),
            ctx: self.ctx.as_ptr(),
        }})
    }}
    fn eval_step(&mut self) {{
        // The kernel owns a `Context`; lend it the shared one for the step.
        self.ctx.with(|c| std::mem::swap(c, &mut self.k.ctx));
        if !self.started {{
            self.started = true;
            // Inputs the user set before the first `eval` are the values the triggers start
            // from (Verilator's `__Vtrigprevexpr` are taken in `_eval_initial`): driving them
            // after `start` would count an edge, e.g. a clock raised before the first eval.
{push_in}            start(&mut self.w, &mut self.k);
        }}
        // The Preponed region of this time step runs before the inputs change
        // (`Interp::set_input` -> `ensure_preponed`).
        preponed_kernel(&mut self.k, &mut self.w);
{push_in}        eval_kernel(&mut self.k, &mut self.w);
        self.ctx.with(|c| std::mem::swap(c, &mut self.k.ctx));
        self.pull_ports();
    }}
    fn final_(&mut self) {{
        self.ctx.with(|c| std::mem::swap(c, &mut self.k.ctx));
        finals_kernel(&mut self.k, &mut self.w);
        self.ctx.with(|c| std::mem::swap(c, &mut self.k.ctx));
    }}
    fn events_pending(&self) -> bool {{ next_time_kernel(&self.k).is_some() }}
    fn next_time_slot(&self) -> u64 {{ next_time_kernel(&self.k).unwrap_or(0) }}
}}

impl {model} {{
    fn pull_ports(&mut self) {{
{pull_out}    }}
}}

impl PortAccess for {model} {{
    fn ports() -> &'static [PortInfo] {{ &PORTS }}
    fn port(&self, name: &str) -> Option<&[u64]> {{
        Some(match name {{
{pget}            _ => return None,
        }})
    }}
    fn port_mut(&mut self, name: &str) -> Option<&mut [u64]> {{
        Some(match name {{
{pget_mut}            _ => return None,
        }})
    }}
    fn port_width(&self, name: &str) -> Option<u32> {{
        Some(match name {{
{pw}            _ => return None,
        }})
    }}
}}
"#
    )
}
