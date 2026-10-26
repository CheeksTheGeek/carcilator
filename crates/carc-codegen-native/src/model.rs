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
    s
}

/// The `V<top>` class for a design whose top has only natively typed ports, else `None`.
pub(crate) fn model_code(design: &Design, plan: &Plan, model: &str) -> Option<String> {
    let def = &design.defs[design.insts[design.tops[0]].def];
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
                "        if self.w.sd.v{i} != self.{n} {{\n            self.w.sd.v{i} = self.{n};\n            if self.k.watched({i}) {{ self.k.notify_u({i}, {}, self.{n} as u128); }}\n        }}",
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
        let (k, w) = make(Context::new());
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
    fn eval_step(&mut self) {{
{from_limbs}{push_in}        // The kernel owns a `Context`; lend it the shared one for the step.
        self.ctx.with(|c| std::mem::swap(c, &mut self.k.ctx));
        self.k.eval_timed(&mut self.w);
        self.ctx.with(|c| std::mem::swap(c, &mut self.k.ctx));
        self.pull_ports();
    }}
    fn final_(&mut self) {{
        self.ctx.with(|c| std::mem::swap(c, &mut self.k.ctx));
        self.k.run_finals(&mut self.w);
        self.ctx.with(|c| std::mem::swap(c, &mut self.k.ctx));
    }}
    fn events_pending(&self) -> bool {{ self.k.next_time().is_some() }}
    fn next_time_slot(&self) -> u64 {{ self.k.next_time().unwrap_or(0) }}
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
