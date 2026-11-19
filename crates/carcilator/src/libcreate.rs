// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `--lib-create <name>` and `--protect-lib <name>`: a design as a library.
//!
//! Verilator reads: `V3ProtectLib.cpp` (the wrapper module `<name>.sv`: the DPI imports
//! `<name>_protectlib_{check_hash,create,combo_update,seq_update,combo_ignore,final}`, the
//! `always_comb`/`always @(clk)` processes that call them, the sequence numbers that select the
//! combinational or the registered outputs; the C++ container class behind the handle),
//! `V3Options.cpp` (`--lib-create` conflicts), `verilated.mk.in` (the `lib<name>.a`/`.so` targets).
//!
//! The Rust equivalents:
//! * The library is a Rust crate built by cargo: `lib<name>.a` (static), `lib<name>.so` (shared)
//!   and `lib<name>.rlib`. The crate exports the model type (`V<top>`, a
//!   [`carcilator_rt::model::VerilatedModel`]) as a Rust API for another Rust design or main, and
//!   the same DPI C ABI as Verilator's protected library for any simulator.
//! * `<Mdir>/<name>.sv` is the wrapper module a user design instantiates in place of the source
//!   (same shape as Verilator's). `-LDFLAGS <dir>/lib<name>.a` or a `lib<name>.a` argument links
//!   the library into the model that uses it.
//! * `<Mdir>/<prefix>.mk` is a stub makefile whose `lib<name>.a`/`lib<name>.so`/default targets run
//!   `carcilator --carc-lib-build`, which is the cargo build; `--build` builds it at once.
//! * `--protect-lib` also hashes the names the library exposes (`--protect-ids`, done by the
//!   caller) and checks the wrapper/library hash at start-up, as Verilator does.
//!
//! Departures: ports must be packed (any width, any direction but `inout`; no unpacked arrays and no
//! `inout`, which the generated model's port API does not expose); the library model keeps its own
//! `VerilatedContext`, so its `$time` stays 0 and a `$finish` inside it does not end the user's
//! simulation. `%m` inside the library is the wrapper's scope (`top.t.u_sub`) followed by the
//! library's own path, as in Verilator.

use carc_ir::{Design, PortBinding, PortDir, Sensitivity, Terminator, Type};
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use crate::options::Options;
use carc_util::Diag;

/// The `%m` placeholder baked into the generated library source; replaced by the scope string the
/// wrapper passes to `_create` at run time.
const SCOPE_TOKEN: &str = "__CARC_LIB_SCOPE__";

/// One packed port of the library's top module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibPort {
    /// Port name.
    pub name: String,
    /// Input (`true`) or output.
    pub input: bool,
    /// Width in bits.
    pub width: u32,
    /// Input that triggers an edge somewhere in the design (`posedge`/`negedge`).
    pub clock: bool,
    /// The declared `[left:right]` of a one-dimensional packed port (`[2:8]` stays ascending).
    pub range: Option<(i32, i32)>,
}

/// Why a design cannot be a library.
fn unsupported(msg: &str) -> String {
    format!(
        "%Error-UNSUPPORTED: Unsupported: {msg}\n                    ... For error description see https://verilator.org/warn/UNSUPPORTED?v=latest\n%Error: Exiting due to 1 error(s)"
    )
}

fn base_var(p: &carc_ir::Place) -> Option<carc_ir::VarId> {
    use carc_ir::Place;
    match p {
        Place::Var(v) => Some(*v),
        Place::Index(b, _) | Place::Slice(b, ..) | Place::Field(b, _) => base_var(b),
        _ => None,
    }
}

/// Variables of definition `def` that trigger an edge: a `posedge`/`negedge` term of one of its
/// own events, or a variable that feeds a clock port of a child instance (one level of
/// connection body per instance, followed down the hierarchy).
fn edge_vars(d: &Design, inst: carc_ir::InstId, depth: u32) -> BTreeSet<carc_ir::VarId> {
    let def_id = d.insts[inst].def;
    let def = &d.defs[def_id];
    let mut out = BTreeSet::new();
    let mut take = |ev: &carc_ir::EventExpr| {
        for t in &ev.terms {
            if matches!(t.edge, carc_ir::Edge::Pos | carc_ir::Edge::Neg)
                && let Some(v) = base_var(&t.place)
            {
                out.insert(v);
            }
        }
    };
    for p in def.procs.iter() {
        if let Sensitivity::Explicit(ev) = &p.sens {
            take(ev);
        }
    }
    for b in def.bodies.iter() {
        for blk in b.blocks.iter() {
            if let Terminator::Wait { event, .. } = &blk.term {
                take(event);
            }
        }
    }
    if depth > 64 {
        return out;
    }
    for &child in &d.insts[inst].children {
        let child_clocks = edge_vars(d, child, depth + 1);
        for b in &d.insts[child].ports {
            let PortBinding::Connect { port, conn } = b else {
                continue;
            };
            if !child_clocks.contains(port) {
                continue;
            }
            // The connection body is the parent's: whatever parent variable it reads drives the
            // child's clock port.
            for vd in def.bodies[*conn].values.iter() {
                if let carc_ir::Op::Read(pl) = &vd.op
                    && let Some(v) = base_var(pl)
                {
                    out.insert(v);
                }
            }
        }
    }
    out
}

/// The library's ports, from the single top module.
///
/// # Errors
/// The `%Error` text when a port cannot be carried by the wrapper.
pub fn ports(d: &Design) -> Result<(String, Vec<LibPort>), String> {
    let Some(&top) = d.tops.first() else {
        return Err("%Error: --lib-create: no top module".to_owned());
    };
    let def = &d.defs[d.insts[top].def];
    let clocks = edge_vars(d, top, 0);
    let mut v = Vec::new();
    for (id, var) in def.vars.iter_enumerated() {
        let carc_ir::VarKind::Port { dir } = var.kind else {
            continue;
        };
        let input = match dir {
            PortDir::Input => true,
            PortDir::Output => false,
            PortDir::Inout | PortDir::Ref => {
                return Err(unsupported(&format!(
                    "--lib-create with the {} port '{}' (only input and output ports are carried)",
                    if dir == PortDir::Inout {
                        "inout"
                    } else {
                        "ref"
                    },
                    var.name.as_str()
                )));
            }
        };
        let width = match d.types.get(var.ty) {
            Type::Bits { width, .. } => *width,
            Type::Enum { base, .. } => match d.types.get(*base) {
                Type::Bits { width, .. } => *width,
                _ => 0,
            },
            _ => 0,
        };
        if width == 0 {
            return Err(unsupported(&format!(
                "--lib-create with port '{}' of a type other than a packed vector (unpacked arrays, real, string)",
                var.name.as_str()
            )));
        }
        v.push(LibPort {
            name: var.name.as_str().to_owned(),
            input,
            width,
            clock: input && clocks.contains(&id),
            range: None,
        });
    }
    Ok((def.name.as_str().to_owned(), v))
}

/// `--lib-create` with `--timing` cannot carry delays (`V3ProtectLib`: the library has no time).
pub fn has_delay(d: &Design) -> bool {
    d.defs.iter().flat_map(|def| def.bodies.iter()).any(|b| {
        b.blocks
            .iter()
            .any(|blk| matches!(blk.term, Terminator::Delay { .. }))
    })
}

/// 32-bit FNV-1a over the port list: the wrapper and the library must agree.
fn port_hash(lib: &str, ports: &[LibPort]) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    let mut eat = |s: &str| {
        for b in s.bytes() {
            h ^= u32::from(b);
            h = h.wrapping_mul(0x0100_0193);
        }
    };
    eat(lib);
    for p in ports {
        eat(&format!(
            ";{}:{}:{}:{}:{:?}",
            p.name, p.input, p.width, p.clock, p.range
        ));
    }
    h
}

fn sv_type(p: &LibPort) -> String {
    match p.range {
        Some((l, r)) if l.abs_diff(r) + 1 == p.width => format!("logic [{l}:{r}] "),
        _ if p.width == 1 => "logic".to_owned(),
        _ => format!("logic [{}:0] ", p.width - 1),
    }
}

/// The declared ranges of the top module's ports, by name (slang's view: CIR keeps only widths).
pub fn declared_ranges(
    design: &sv_lang::Design,
    names: &[String],
) -> std::collections::HashMap<String, (i32, i32)> {
    let mut out = std::collections::HashMap::new();
    let Some(body) = design
        .top_instances()
        .next()
        .and_then(|t| t.instance_body())
    else {
        return out;
    };
    for name in names {
        let Some(t) = body.find(name).and_then(|v| v.value_type()) else {
            continue;
        };
        if t.is_packed_array() {
            let r = t.packed_array_range();
            out.insert(name.clone(), (r.left, r.right));
        }
    }
    out
}

/// `<name>.sv`: the wrapper module users instantiate instead of the library's source.
pub fn wrapper_sv(lib: &str, module: &str, ports: &[LibPort]) -> String {
    let hash = port_hash(lib, ports);
    let has_clk = ports.iter().any(|p| p.clock);
    let decl = |p: &LibPort, dir: bool| {
        format!(
            "{} {} {}",
            if dir {
                if p.input { "input" } else { "output" }
            } else if p.input {
                "input"
            } else {
                "output"
            },
            sv_type(p),
            p.name
        )
    };
    let data_in: Vec<&LibPort> = ports.iter().filter(|p| p.input && !p.clock).collect();
    let clk_in: Vec<&LibPort> = ports.iter().filter(|p| p.clock).collect();
    let outs: Vec<&LibPort> = ports.iter().filter(|p| !p.input).collect();
    let combo_ports: Vec<&LibPort> = ports.iter().filter(|p| !p.clock).collect();
    let seq_ports: Vec<&LibPort> = ports.iter().filter(|p| p.clock || !p.input).collect();
    let mut s = String::new();
    let _ = writeln!(
        s,
        "// DESCRIPTION: Carcilator generated Verilog\n// Wrapper module for DPI protected library\n// This module requires lib{lib}.a or lib{lib}.so to work\n// See instructions in your simulator for how to use DPI libraries\n"
    );
    s.push_str("/*verilator lint_save*/\n/*verilator lint_off ASCRANGE*/\n");
    let _ = writeln!(s, "module {module} (");
    for (i, p) in ports.iter().enumerate() {
        let _ = writeln!(
            s,
            "        {}{}",
            if i == 0 { "" } else { ", " },
            decl(p, true)
        );
    }
    s.push_str("    );\n\n");
    let _ = writeln!(
        s,
        "    // Checks to make sure the .sv wrapper and library agree\n    import \"DPI-C\" function void {lib}_protectlib_check_hash(int protectlib_hash__V);\n"
    );
    let _ = writeln!(
        s,
        "    // Creates an instance of the library module at initial-time\n    // (one for each instance in the user's design)\n    import \"DPI-C\" function chandle {lib}_protectlib_create(string scope__V);\n"
    );
    let args = |s: &mut String, list: &[&LibPort], io: &dyn Fn(&LibPort) -> &'static str| {
        for p in list {
            let _ = writeln!(s, "        , {} {} {}", io(p), sv_type(p), p.name);
        }
    };
    let _ = writeln!(
        s,
        "    // Updates all non-clock inputs and retrieves the results\n    import \"DPI-C\" function longint {lib}_protectlib_combo_update(\n        chandle handle__V"
    );
    args(&mut s, &combo_ports, &|p| {
        if p.input { "input" } else { "output" }
    });
    s.push_str("    );\n\n");
    if has_clk {
        let _ = writeln!(
            s,
            "    // Updates all clocks and retrieves the results\n    import \"DPI-C\" function longint {lib}_protectlib_seq_update(\n        chandle handle__V"
        );
        args(&mut s, &seq_ports, &|p| {
            if p.input { "input" } else { "output" }
        });
        s.push_str("    );\n\n");
    }
    let _ = writeln!(
        s,
        "    // Need to convince some simulators that the input to the module\n    // must be evaluated before evaluating the clock edge\n    import \"DPI-C\" function void {lib}_protectlib_combo_ignore(\n        chandle handle__V"
    );
    args(&mut s, &data_in, &|_| "input");
    s.push_str("    );\n\n");
    let _ = writeln!(
        s,
        "    // Evaluates the library module's final process\n    import \"DPI-C\" function void {lib}_protectlib_final(chandle handle__V);\n"
    );
    // The handle is created by the variable's initializer, which runs before any process: an
    // `always_comb` that starts first (the LRM leaves the order open) never sees a null handle.
    let _ = writeln!(
        s,
        "    // verilator tracing_off\n    chandle handle__V = {lib}_protectlib_create($sformatf(\"%m\"));\n    time last_combo_seqnum__V;"
    );
    if has_clk {
        s.push_str("    time last_seq_seqnum__V;\n");
    }
    s.push('\n');
    for p in &outs {
        let _ = writeln!(s, "    {} {}_combo__V;", sv_type(p), p.name);
    }
    if has_clk {
        for p in &outs {
            let _ = writeln!(s, "    {} {}_seq__V;", sv_type(p), p.name);
        }
        for p in &outs {
            let _ = writeln!(s, "    {} {}_tmp__V;", sv_type(p), p.name);
        }
    }
    let _ = writeln!(
        s,
        "    // Hash value to make sure this file and the corresponding\n    // library agree\n    localparam int protectlib_hash__V /*verilator public_flat_rd*/ = 32'd{hash};\n"
    );
    let _ = writeln!(
        s,
        "    initial {lib}_protectlib_check_hash(protectlib_hash__V);\n"
    );
    let _ = writeln!(
        s,
        "    // Combinatorially evaluate changes to inputs\n    always_comb begin\n        last_combo_seqnum__V = {lib}_protectlib_combo_update(\n            handle__V"
    );
    for p in &combo_ports {
        let _ = writeln!(
            s,
            "            , {}{}",
            p.name,
            if p.input { "" } else { "_combo__V" }
        );
    }
    s.push_str("        );\n    end\n\n");
    if has_clk {
        let _ = writeln!(
            s,
            "    // Evaluate clock edges\n    always @({}) begin\n        {lib}_protectlib_combo_ignore(\n            handle__V",
            clk_in
                .iter()
                .map(|p| p.name.as_str())
                .collect::<Vec<_>>()
                .join(" or ")
        );
        for p in &data_in {
            let _ = writeln!(s, "            , {}", p.name);
        }
        s.push_str("        );\n");
        let _ = writeln!(
            s,
            "        last_seq_seqnum__V <= {lib}_protectlib_seq_update(\n            handle__V"
        );
        for p in &seq_ports {
            let _ = writeln!(
                s,
                "            , {}{}",
                p.name,
                if p.input { "" } else { "_tmp__V" }
            );
        }
        s.push_str("        );\n");
        for p in &outs {
            let _ = writeln!(s, "        {}_seq__V <= {}_tmp__V;", p.name, p.name);
        }
        s.push_str("    end\n\n");
        s.push_str(
            "    // Select between combinatorial and sequential results\n    always_comb begin\n        if (last_seq_seqnum__V > last_combo_seqnum__V) begin\n",
        );
        for p in &outs {
            let _ = writeln!(s, "            {} = {}_seq__V;", p.name, p.name);
        }
        s.push_str("        end else begin\n");
        for p in &outs {
            let _ = writeln!(s, "            {} = {}_combo__V;", p.name, p.name);
        }
        s.push_str("        end\n    end\n\n");
    } else {
        s.push_str(
            "    // No clocks: the combinational results are the outputs\n    always_comb begin\n",
        );
        for p in &outs {
            let _ = writeln!(s, "        {} = {}_combo__V;", p.name, p.name);
        }
        s.push_str("    end\n\n");
    }
    let _ = writeln!(
        s,
        "    final {lib}_protectlib_final(handle__V);\n\nendmodule\n/*verilator lint_restore*/"
    );
    s
}

/// The Rust parameter name of port `p` in the C ABI functions: a port may be named like a Rust
/// keyword (`in`), so every parameter is `p_<name>` with non-identifier characters replaced.
fn pname(p: &LibPort) -> String {
    let clean: String = p
        .name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("p_{clean}")
}

/// Rust parameter of the C ABI function for port `p`.
fn c_param(p: &LibPort, out: bool) -> String {
    let n = pname(p);
    if p.width == 1 {
        if out {
            format!("{n}: *mut u8")
        } else {
            format!("{n}: u8")
        }
    } else if out {
        format!("{n}: *mut SvLogicVecVal")
    } else {
        format!("{n}: *const SvLogicVecVal")
    }
}

/// The C ABI and Rust API text appended to the generated model source (`main_tail`).
pub fn rust_tail(lib: &str, model: &str, ports: &[LibPort]) -> String {
    let hash = port_hash(lib, ports);
    let has_clk = ports.iter().any(|p| p.clock);
    let combo_ports: Vec<&LibPort> = ports.iter().filter(|p| !p.clock).collect();
    let seq_ports: Vec<&LibPort> = ports.iter().filter(|p| p.clock || !p.input).collect();
    let data_in: Vec<&LibPort> = ports.iter().filter(|p| p.input && !p.clock).collect();
    let mut s = String::new();
    s.push_str(
        r#"
// ---- the library interface (`carcilator --lib-create`) --------------------------------------
#[allow(non_camel_case_types, dead_code, clippy::all)]
mod carc_lib {
    use super::*;
    use std::cell::RefCell;
    use std::ffi::{CStr, c_char, c_void};

    /// `svLogicVecVal`: one 32-bit chunk of a packed `logic` vector.
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct SvLogicVecVal {
        pub aval: u32,
        pub bval: u32,
    }

    thread_local! {
        static SCOPE: RefCell<String> = const { RefCell::new(String::new()) };
    }

    /// The text of `%m` for a scope under the library's top: the wrapper's own scope, then the
    /// library's path below its top module.
    pub fn lib_scope(rest: &str) -> String {
        SCOPE.with(|s| format!("{}{}", s.borrow(), rest))
    }

    /// One instance of the library: the model, the wrapper's scope and the sequence number.
    pub struct Container {
        pub ctx: ContextRef,
        pub model: "#,
    );
    s.push_str(model);
    s.push_str(
        r#",
        pub scope: String,
        pub seqnum: i64,
    }

    impl Container {
        fn enter(&self) {
            SCOPE.with(|s| *s.borrow_mut() = self.scope.clone());
        }
    }

    fn set_in(m: &mut "#,
    );
    s.push_str(model);
    s.push_str(
        r#", name: &str, width: u32, p: *const SvLogicVecVal) {
        let limbs = m.port_mut(name).expect("library port");
        for l in limbs.iter_mut() {
            *l = 0;
        }
        let words = (width as usize).div_ceil(32);
        for i in 0..words {
            // X and Z read as 0: the library model is two-state.
            let w = unsafe { *p.add(i) };
            let v = u64::from(w.aval & !w.bval);
            limbs[i / 2] |= v << (32 * (i % 2));
        }
        if let Some(top) = limbs.get_mut((width as usize - 1) / 64) {
            let r = width % 64;
            if r != 0 {
                *top &= (1u64 << r) - 1;
            }
        }
    }

    fn get_out(m: &"#,
    );
    s.push_str(model);
    s.push_str(
        r#", name: &str, width: u32, p: *mut SvLogicVecVal) {
        let limbs = m.port(name).expect("library port");
        let words = (width as usize).div_ceil(32);
        for i in 0..words {
            let v = limbs.get(i / 2).copied().unwrap_or(0) >> (32 * (i % 2));
            unsafe {
                *p.add(i) = SvLogicVecVal { aval: v as u32, bval: 0 };
            }
        }
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn "#,
    );
    let _ = writeln!(s, "{lib}_protectlib_check_hash(protectlib_hash__V: i32) {{");
    let _ = write!(
        s,
        "        const EXPECTED: i32 = {hash}u32 as i32;\n        if protectlib_hash__V != EXPECTED {{\n            eprintln!(\"%Error: cannot use {lib} library, Verilog ({{}}) and library ({{}}) hash values do not agree\", protectlib_hash__V as u32, EXPECTED as u32);\n            std::process::exit(1);\n        }}\n    }}\n\n"
    );
    let _ = write!(
        s,
        "    #[unsafe(no_mangle)]\n    pub unsafe extern \"C\" fn {lib}_protectlib_create(scope: *const c_char) -> *mut c_void {{\n        let scope = unsafe {{ CStr::from_ptr(scope) }}.to_string_lossy().into_owned();\n        let ctx = ContextRef::new();\n        SCOPE.with(|s| *s.borrow_mut() = scope.clone());\n        let model = <{model} as VerilatedModel>::with_name(&ctx, &scope);\n        Box::into_raw(Box::new(Container {{ ctx, model, scope, seqnum: 0 }})).cast()\n    }}\n\n"
    );
    // combo_update
    let _ = write!(
        s,
        "    #[unsafe(no_mangle)]\n    pub unsafe extern \"C\" fn {lib}_protectlib_combo_update(\n        vhandle: *mut c_void"
    );
    for p in &combo_ports {
        let _ = write!(s, ",\n        {}", c_param(p, !p.input));
    }
    s.push_str(") -> i64 {\n        let c = unsafe { &mut *vhandle.cast::<Container>() };\n        c.enter();\n");
    for p in combo_ports.iter().filter(|p| p.input) {
        s.push_str(&set_in_text(p));
    }
    s.push_str("        c.model.eval();\n");
    for p in ports.iter().filter(|p| !p.input) {
        s.push_str(&get_out_text(p));
    }
    s.push_str("        let n = c.seqnum;\n        c.seqnum += 1;\n        n\n    }\n\n");
    if has_clk {
        let _ = write!(
            s,
            "    #[unsafe(no_mangle)]\n    pub unsafe extern \"C\" fn {lib}_protectlib_seq_update(\n        vhandle: *mut c_void"
        );
        for p in &seq_ports {
            let _ = write!(s, ",\n        {}", c_param(p, !p.input));
        }
        s.push_str(") -> i64 {\n        let c = unsafe { &mut *vhandle.cast::<Container>() };\n        c.enter();\n");
        for p in seq_ports.iter().filter(|p| p.input) {
            s.push_str(&set_in_text(p));
        }
        s.push_str("        c.model.eval();\n");
        for p in ports.iter().filter(|p| !p.input) {
            s.push_str(&get_out_text(p));
        }
        s.push_str("        let n = c.seqnum;\n        c.seqnum += 1;\n        n\n    }\n\n");
    }
    let _ = write!(
        s,
        "    #[unsafe(no_mangle)]\n    pub unsafe extern \"C\" fn {lib}_protectlib_combo_ignore(\n        vhandle: *mut c_void"
    );
    for p in &data_in {
        let _ = write!(s, ",\n        {}", c_param(p, false));
    }
    s.push_str(") {\n        let _ = vhandle;\n");
    for p in &data_in {
        let _ = writeln!(s, "        let _ = {};", pname(p));
    }
    s.push_str("    }\n\n");
    let _ = write!(
        s,
        "    #[unsafe(no_mangle)]\n    pub unsafe extern \"C\" fn {lib}_protectlib_final(vhandle: *mut c_void) {{\n        let mut c = unsafe {{ Box::from_raw(vhandle.cast::<Container>()) }};\n        c.enter();\n        c.model.final_();\n    }}\n}}\n\npub use carc_lib::{{Container as LibContainer, lib_scope as carc_lib_scope}};\n"
    );
    s
}

fn set_in_text(p: &LibPort) -> String {
    let n = pname(p);
    if p.width == 1 {
        format!(
            "        {{\n            let v = SvLogicVecVal {{ aval: u32::from({n} & 1), bval: u32::from({n} >> 1 & 1) }};\n            set_in(&mut c.model, {:?}, 1, &v);\n        }}\n",
            p.name
        )
    } else {
        format!(
            "        set_in(&mut c.model, {:?}, {}, {n});\n",
            p.name, p.width
        )
    }
}

fn get_out_text(p: &LibPort) -> String {
    let n = pname(p);
    if p.width == 1 {
        format!(
            "        {{\n            let mut v = SvLogicVecVal::default();\n            get_out(&c.model, {:?}, 1, &mut v);\n            unsafe {{ *{n} = (v.aval & 1) as u8 }};\n        }}\n",
            p.name
        )
    } else {
        format!(
            "        get_out(&c.model, {:?}, {}, {n});\n",
            p.name, p.width
        )
    }
}

/// Rewrite the generated top crate so it builds as the library: `[lib]` with the three crate
/// types instead of the executable, and every baked `%m` scope replaced by the run-time scope.
///
/// # Errors
/// An `%Error` text when the generated files cannot be rewritten.
pub fn convert_to_lib(ws: &Path, lib: &str, top_token: &str) -> Result<PathBuf, String> {
    let krate = ws.join("c/n_top");
    let toml_path = krate.join("Cargo.toml");
    let toml = std::fs::read_to_string(&toml_path)
        .map_err(|e| format!("%Error: Can't read {}: {e}", toml_path.display()))?;
    // Drop the `[[bin]]` table (its three lines); keep package and dependencies.
    let mut out = String::new();
    let mut skip = false;
    for line in toml.lines() {
        if line.starts_with("[[bin]]") {
            skip = true;
            continue;
        }
        if skip && line.starts_with('[') {
            skip = false;
        }
        if skip {
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    let lib_table = format!(
        "\n[lib]\nname = {lib:?}\npath = \"src/lib.rs\"\ncrate-type = [\"staticlib\", \"cdylib\", \"rlib\"]\n"
    );
    // `[lib]` goes before `[dependencies]` for readability only.
    let out = match out.find("[dependencies]") {
        Some(i) => format!("{}{}\n{}", &out[..i], lib_table.trim_start(), &out[i..]),
        None => format!("{out}{lib_table}"),
    };
    std::fs::write(&toml_path, out)
        .map_err(|e| format!("%Error: Can't write {}: {e}", toml_path.display()))?;
    // `%m` scopes: `"<token>.rest"` / `"<token>"` become `&carc_lib_scope(".rest")`.
    let src_path = krate.join("src/main.rs");
    let src = std::fs::read_to_string(&src_path)
        .map_err(|e| format!("%Error: Can't read {}: {e}", src_path.display()))?;
    let needle = format!("\"{top_token}");
    let mut res = String::with_capacity(src.len());
    let mut rest = src.as_str();
    while let Some(i) = rest.find(&needle) {
        res.push_str(&rest[..i]);
        let after = &rest[i + needle.len()..];
        let Some(end) = after.find('"') else {
            return Err("%Error: carcilator: unterminated scope literal".to_owned());
        };
        // A `const`/`static` item cannot call a function: its literal keeps the placeholder (the
        // DPI scope table; only `svGetScope` style calls read it).
        let line_start = res.rfind('\n').map_or(0, |n| n + 1);
        let item = res[line_start..].trim_start();
        if item.starts_with("const ")
            || item.starts_with("static ")
            || item.starts_with("pub const ")
        {
            let _ = write!(res, "\"{top_token}{}\"", &after[..end]);
        } else {
            let _ = write!(res, "&carc_lib_scope(\"{}\")", &after[..end]);
        }
        rest = &after[end + 1..];
    }
    res.push_str(rest);
    // A library is `src/lib.rs`: `src/main.rs` would also be a (failing to link) binary target.
    std::fs::write(krate.join("src/lib.rs"), res)
        .map_err(|e| format!("%Error: Can't write lib.rs in {}: {e}", krate.display()))?;
    let _ = std::fs::remove_file(&src_path);
    Ok(krate)
}

/// The stub makefile: the targets Verilator's `<prefix>.mk` has, each a cargo build.
pub fn makefile(exe: &Path, ws: &Path, mdir: &Path, lib: &str) -> String {
    let build = format!(
        "'{}' --carc-lib-build '{}' '{}' '{lib}'",
        exe.display(),
        ws.display(),
        mdir.display()
    );
    format!(
        "# Carcilator: the library is a Rust crate; cargo builds lib{lib}.a, lib{lib}.so and the rlib.\n# Execute from the object directory: make -f <prefix>.mk\n\ndefault: lib{lib}\n\nlib{lib}: lib{lib}.a lib{lib}.so\n\nlib{lib}.a lib{lib}.so:\n\t@{build}\n\n.PHONY: default lib{lib}\n"
    )
}

/// Name of the model type the native generator emits for top module `name` (`V<top>`).
fn model_type(name: &str) -> String {
    let mut s: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    s.insert(0, 'V');
    s
}

fn fail(msg: &str) -> i32 {
    eprintln!("{msg}");
    1
}

/// Build the library crate in `ws` and install `lib<name>.{a,so,rlib}` in `mdir`.
///
/// # Errors
/// The cargo error text.
pub fn build_lib(ws: &Path, mdir: &Path, lib: &str, jobs: Option<i32>) -> Result<(), String> {
    let (target, _slot) = crate::rust_run::target_dir(ws);
    let built = crate::rust_run::cargo_build(jobs, ws, "n_top", &format!("lib{lib}.a"), &target)?;
    let dir = built.parent().map(Path::to_path_buf).unwrap_or(target);
    for ext in ["a", "so", "rlib"] {
        let name = format!("lib{lib}.{ext}");
        let from = find_artifact(&dir, &name);
        if let Some(from) = from {
            std::fs::copy(&from, mdir.join(&name)).map_err(|e| {
                format!(
                    "%Error: Can't copy {} to {}: {e}",
                    from.display(),
                    mdir.display()
                )
            })?;
        }
    }
    Ok(())
}

/// `lib<name>.<ext>` of a finished build: in the target profile directory, where cargo uplifts it, or, when this cargo keeps
/// an intermediate artifact (the rlib of a crate that also builds a `staticlib` and a `cdylib`) in its build directory only
/// (`build/<pkg>/<hash>/out/` on the nightly cargo, `deps/` on older ones), the newest copy there.
fn find_artifact(dir: &Path, name: &str) -> Option<PathBuf> {
    let direct = dir.join(name);
    if direct.exists() {
        return Some(direct);
    }
    let mut found: Vec<PathBuf> = vec![dir.join("deps").join(name)];
    if let Ok(pkgs) = std::fs::read_dir(dir.join("build")) {
        for pkg in pkgs.flatten() {
            if let Ok(hashes) = std::fs::read_dir(pkg.path()) {
                found.extend(hashes.flatten().map(|h| h.path().join("out").join(name)));
            }
        }
    }
    found
        .into_iter()
        .filter_map(|p| Some((std::fs::metadata(&p).ok()?.modified().ok()?, p)))
        .max()
        .map(|(_, p)| p)
}

/// `carcilator --carc-lib-build <workspace> <Mdir> <name>`: what the stub makefile runs.
pub fn lib_build_main(args: &[String]) -> i32 {
    let (Some(ws), Some(mdir), Some(lib)) = (args.get(1), args.get(2), args.get(3)) else {
        return fail("%Error: --carc-lib-build needs <workspace> <Mdir> <name>");
    };
    match build_lib(Path::new(ws), Path::new(mdir), lib, None) {
        Ok(()) => 0,
        Err(e) => fail(&format!(
            "{e}\n%Error: carcilator: cargo build of the library failed"
        )),
    }
}

/// The `--lib-create`/`--protect-lib` flow; returns the exit status.
pub fn run(opts: &Options, design: &sv_lang::Design, diag: &mut Diag) -> i32 {
    diag.exit_if_errors();
    let Some(mut d) = crate::interp_run::elaborate(design, diag, opts) else {
        return 1;
    };
    diag.exit_if_errors();
    crate::stats::stage("elab");
    crate::rust_run::count_design(&d, "Design, ops before opt");
    if opts.timing == Some(true) && has_delay(&d) {
        return fail(&unsupported("--lib-create with --timing and delays"));
    }
    // DPI imports are allowed: a library may hold another library's wrapper, whose C functions
    // the final link resolves (the user names every library on the command line).
    if !d.exports.is_empty() {
        return fail(&unsupported("--lib-create of a design with DPI exports"));
    }
    let (module, mut lib_ports) = match ports(&d) {
        Ok(p) => p,
        Err(e) => return fail(&e),
    };
    let names: Vec<String> = lib_ports.iter().map(|p| p.name.clone()).collect();
    let ranges = declared_ranges(design, &names);
    for p in &mut lib_ports {
        p.range = ranges.get(&p.name).copied();
    }
    let lib = opts.lib_create.clone();
    let prefix = if opts.prefix.is_empty() {
        crate::default_prefix(opts)
    } else {
        opts.prefix.clone()
    };
    let mdir = PathBuf::from(&opts.mdir);
    if let Err(e) = std::fs::create_dir_all(&mdir) {
        return fail(&format!(
            "%Error: Can't create directory {}: {e}",
            mdir.display()
        ));
    }
    let opt_stats = carc_opt::optimize(&mut d, &carc_opt::Options::default());
    crate::rust_run::count_opt(&opt_stats);
    crate::rust_run::count_design(&d, "Design, ops after opt");
    crate::stats::stage("opt");
    carc_codegen_native::fold_bit_loops(&mut d, &crate::rust_run::bitfold_config(opts));
    // a library's variables can be traced or reached by VPI by whoever links it: nothing is dropped
    carc_codegen_native::unroll_const_loops(
        &mut d,
        &carc_codegen_native::TraceUnrollConfig {
            observable: true,
            ..Default::default()
        },
    );
    carc_codegen_native::fold_parity(&mut d);
    // `--protect-lib`: the names inside the library are keyed hashes (the ports keep theirs: they
    // are the interface).
    let mut d = if opts.flag("protect-ids") {
        crate::rust_run::protect_ids(&d, opts.string("protect-key")).0
    } else {
        d
    };
    // `%m` inside the library is the wrapper's scope, known only at run time.
    let Some(&top) = d.tops.first() else {
        return fail("%Error: --lib-create: no top module");
    };
    d.insts[top].name = carc_ir::Symbol::new(SCOPE_TOKEN);
    let mut gopts = carc_codegen_native::GenOptions {
        crate_prefix: "n".into(),
        x_initial_edge: opts.flag("x-initial-edge"),
        change_init: opts.flag("legacy-change-init"),
        legacy_random_stream: opts.flag("legacy-random-stream"),
        // One crate: the `%m` rewrite and the C ABI live in the top crate.
        defs_per_group: usize::MAX / 2,
        ..Default::default()
    };
    if let Ok(root) = std::env::var("CARCILATOR_ROOT") {
        gopts.crates_root = PathBuf::from(root).join("crates");
    }
    gopts.main_tail = rust_tail(&lib, &model_type(&module), &lib_ports);
    let ws = mdir.join(format!(".{prefix}_rsn"));
    let report = match carc_codegen_native::generate(&d, &gopts, &ws) {
        Ok(r) => r,
        Err(e) => {
            return fail(&format!(
                "%Error-UNSUPPORTED: carcilator: --lib-create: {e}\n%Error: Exiting due to 1 error(s)"
            ));
        }
    };
    crate::stats::count("Codegen, functions", report.functions as u64);
    crate::stats::stage("sched-codegen");
    let ws = std::fs::canonicalize(&ws).unwrap_or(ws);
    if let Err(e) = convert_to_lib(&ws, &lib, SCOPE_TOKEN) {
        return fail(&e);
    }
    let sv = wrapper_sv(&lib, &module, &lib_ports);
    if let Err(e) = std::fs::write(mdir.join(format!("{lib}.sv")), sv) {
        return fail(&format!("%Error: Can't write {lib}.sv: {e}"));
    }
    let mdir_abs = std::fs::canonicalize(&mdir).unwrap_or(mdir);
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("carcilator"));
    if let Err(e) = std::fs::write(
        mdir_abs.join(format!("{prefix}.mk")),
        makefile(&exe, &ws, &mdir_abs, &lib),
    ) {
        return fail(&format!("%Error: Can't write {prefix}.mk: {e}"));
    }
    if opts.build {
        let jobs = opts.build_jobs_given.then_some(opts.build_jobs);
        if let Err(e) = build_lib(&ws, &mdir_abs, &lib, jobs) {
            return fail(&format!(
                "{e}\n%Error: carcilator: cargo build of the library failed"
            ));
        }
        crate::stats::stage("cargo-build");
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(name: &str, input: bool, width: u32, clock: bool) -> LibPort {
        LibPort {
            name: name.into(),
            input,
            width,
            clock,
            range: None,
        }
    }

    #[test]
    fn wrapper_has_the_protectlib_contract() {
        let ports = [
            p("wide", true, 63, false),
            p("clk", true, 1, true),
            p("sum", false, 31, false),
            p("flag", false, 1, false),
        ];
        let sv = wrapper_sv("sub", "sub", &ports);
        for want in [
            "module sub (",
            "input logic [62:0]  wide",
            "import \"DPI-C\" function chandle sub_protectlib_create(string scope__V);",
            "chandle handle__V = sub_protectlib_create($sformatf(\"%m\"));",
            "import \"DPI-C\" function longint sub_protectlib_combo_update(",
            "import \"DPI-C\" function longint sub_protectlib_seq_update(",
            "import \"DPI-C\" function void sub_protectlib_final(chandle handle__V);",
            "always @(clk) begin",
            "if (last_seq_seqnum__V > last_combo_seqnum__V) begin",
            "final sub_protectlib_final(handle__V);",
        ] {
            assert!(sv.contains(want), "missing {want:?} in\n{sv}");
        }
        // The seq update carries the clock and every output, never a data input.
        let seq = sv
            .split("sub_protectlib_seq_update(")
            .nth(1)
            .expect("seq import")
            .split(");")
            .next()
            .expect("seq end");
        assert!(
            seq.contains("clk") && seq.contains("sum") && !seq.contains("wide"),
            "{seq}"
        );
    }

    #[test]
    fn combinational_library_has_no_sequential_path() {
        let ports = [p("a", true, 1, false), p("y", false, 1, false)];
        let sv = wrapper_sv("c", "c", &ports);
        assert!(!sv.contains("seq_update"), "{sv}");
        assert!(sv.contains("y = y_combo__V;"), "{sv}");
    }

    #[test]
    fn keyword_port_names_get_safe_rust_parameters() {
        let ports = [p("in", true, 8, false), p("out", false, 8, false)];
        let t = rust_tail("k", "Vk", &ports);
        assert!(t.contains("p_in: *const SvLogicVecVal"), "{t}");
        assert!(!t.contains(" in: "), "{t}");
        // The model is still addressed by the port's own name.
        assert!(t.contains("set_in(&mut c.model, \"in\", 8, p_in);"), "{t}");
    }

    #[test]
    fn hash_changes_with_the_ports() {
        let a = [p("a", true, 8, false)];
        let b = [p("a", true, 9, false)];
        assert_ne!(port_hash("l", &a), port_hash("l", &b));
        assert_eq!(port_hash("l", &a), port_hash("l", &a));
    }

    #[test]
    fn scope_literals_become_runtime_calls() {
        let dir = std::env::temp_dir().join(format!("carc-libtest-{}", std::process::id()));
        let krate = dir.join("c/n_top");
        std::fs::create_dir_all(krate.join("src")).expect("mkdir");
        std::fs::write(
            krate.join("Cargo.toml"),
            "[package]\nname = \"n_top\"\n\n[[bin]]\nname = \"x\"\npath = \"src/main.rs\"\n\n[dependencies]\nfoo = 1\n",
        )
        .expect("toml");
        std::fs::write(
            krate.join("src/main.rs"),
            "render(&k.ctx, \"f\", &a, 0, \"\", \"__CARC_LIB_SCOPE__.blk\"); f(\"__CARC_LIB_SCOPE__\");\nconst X: [&str; 1] = [\"__CARC_LIB_SCOPE__\"];",
        )
        .expect("src");
        convert_to_lib(&dir, "sub", SCOPE_TOKEN).expect("convert");
        let t = std::fs::read_to_string(krate.join("Cargo.toml")).expect("read");
        assert!(
            t.contains("[lib]") && t.contains("staticlib") && !t.contains("[[bin]]"),
            "{t}"
        );
        let s = std::fs::read_to_string(krate.join("src/lib.rs")).expect("read");
        assert!(
            s.contains("const X: [&str; 1] = [\"__CARC_LIB_SCOPE__\"];"),
            "{s}"
        );
        assert!(
            s.contains("&carc_lib_scope(\".blk\")") && s.contains("&carc_lib_scope(\"\")"),
            "{s}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
