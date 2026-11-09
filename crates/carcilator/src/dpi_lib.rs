// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! DPI-C libraries for `--interp`: sorting the `.c`/`.cpp` files on the command line, writing the
//! `V<prefix>__Dpi.h` and `svdpi.h` the user C code includes, and compiling the user code into one
//! shared object that `carc_dpi::CHost` loads.
//!
//! Verilator reads: `V3EmitCSyms.cpp:1892` (`emitDpiHdr`: the header layout, exports before imports,
//! each sorted by name), `V3AstNodes.cpp:48-115,4414` (`dpiPrimitiveType`, `dpiArgType`: the C type
//! of every argument), `include/verilated.mk.in:88-110` (the compile defines the user code
//! relies on: `VERILATOR`, `VM_PREFIX_INCLUDE_DPI`).
//! Departures: the `// DPI import at file:line` decoration comments are omitted; the user code is
//! compiled once into a shared object instead of being linked into a C++ model.

use crate::options::Options;
use carc_ir::{ArgDir, Design, DpiC};
use carcilator_rt::driver_main::DriverMain;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

/// What the `.c`/`.cpp` files on the command line are.
#[derive(Default)]
pub(crate) struct Parts {
    /// The regression driver's generated main (absolute path, parsed).
    pub driver: Option<(String, DriverMain)>,
    /// Stem of a hand-written testbench main that `test_regress_rs` ports.
    pub tb: Option<String>,
    /// User DPI sources (no `main`), resolved.
    pub libs: Vec<String>,
    /// `TestVpiMain.cpp`, the cocotb-style `main` of the VPI tests: it only builds the model,
    /// runs the VPI callbacks and steps time, which is what the generated `--vpi` main does.
    pub vpi_main: bool,
    /// A test's own C++ file with a `main()` (`--exe`, no `--binary`): compiled unchanged against
    /// the shim headers of `carcilator-vpi` and run by the generated testbench (`shim.rs`).
    pub cpp_main: Option<String>,
}

/// The instance name a C++ `main` gives its model: the last string literal among the arguments of
/// `new VM_PREFIX{..}` / `VM_PREFIX{..}` / `new V<top>(..)`. `None`: the default name.
pub(crate) fn cxx_top_name(text: &str, prefix: &str) -> Option<String> {
    for pat in ["VM_PREFIX", prefix] {
        let mut from = 0;
        while let Some(i) = text[from..].find(pat) {
            let at = from + i + pat.len();
            from = at;
            let rest = &text[at..];
            let Some(open) = rest.chars().next().filter(|c| *c == '{' || *c == '(') else {
                continue;
            };
            let close = if open == '{' { '}' } else { ')' };
            let Some(end) = rest.find(close) else {
                continue;
            };
            let args = &rest[1..end];
            if let Some(q2) = args.rfind('"')
                && let Some(q1) = args[..q2].rfind('"')
            {
                return Some(args[q1 + 1..q2].to_owned());
            }
        }
    }
    None
}

/// Where a command-line file is: as given, else relative to `-Mdir`, else relative to the
/// directory of the first source file (the regression driver passes `../obj_vlt/<t>/...`, which
/// only exists from the test's `t/` directory).
pub(crate) fn resolve(opts: &Options, file: &str) -> String {
    if Path::new(file).exists() {
        return file.to_owned();
    }
    let mut bases = vec![PathBuf::from(&opts.mdir)];
    bases.extend(
        opts.files
            .iter()
            .filter_map(|f| Path::new(f).parent().map(Path::to_path_buf)),
    );
    for b in bases {
        let p = b.join(file);
        if p.exists() {
            return p.display().to_string();
        }
    }
    // The driver's `../obj_vlt/<t>/..` for a test whose own source is in the object directory: the
    // `..` climbs out of the test's `t/` directory in Verilator's makefile (`VPATH`), which is the
    // cwd's `obj_vlt` here.
    let stripped = file.trim_start_matches("../");
    if stripped != file && Path::new(stripped).exists() {
        return stripped.to_owned();
    }
    file.to_owned()
}

/// The text of the files `text` includes by an absolute path (`#include "/abs/x.cpp"`, the
/// one-line wrapper the regression driver writes for a test's own C++): one level, so that a
/// `main` behind the wrapper is found.
fn included_text(text: &str) -> String {
    text.lines()
        .filter_map(|l| {
            let rest = l
                .trim_start()
                .strip_prefix('#')?
                .trim_start()
                .strip_prefix("include")?;
            let path = rest.trim().strip_prefix('"')?.split('"').next()?;
            Path::new(path)
                .is_absolute()
                .then(|| std::fs::read_to_string(path).ok())?
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// True when C/C++ `text` defines a function named `main`.
fn defines_main(text: &str) -> bool {
    let b = text.as_bytes();
    let mut from = 0;
    while let Some(i) = text[from..].find("main") {
        let at = from + i;
        from = at + 4;
        let before_ok = at == 0 || !(b[at - 1].is_ascii_alphanumeric() || b[at - 1] == b'_');
        let rest = text[at + 4..].trim_start();
        if before_ok && rest.starts_with('(') {
            // `main (` as a call is rare in a DPI file; require a type before it on the line.
            let line_start = text[..at].rfind('\n').map_or(0, |n| n + 1);
            if text[line_start..at].trim_start().starts_with("int") {
                return true;
            }
        }
    }
    false
}

/// The Rust DPI module among `opts.rs_files`: the first `.rs` file that does not define
/// `fn main` (docs/dpi.md). A file with `main` is an `--exe` testbench.
pub(crate) fn rust_module(opts: &Options) -> Option<String> {
    opts.rs_files.iter().find_map(|f| {
        let path = resolve(opts, f);
        let text = std::fs::read_to_string(path).ok()?;
        (!rs_defines_main(&text)).then_some(text)
    })
}

/// True when Rust `text` has a `fn main(` (a textual check, as documented).
fn rs_defines_main(text: &str) -> bool {
    text.match_indices("fn main").any(|(i, _)| {
        let before_ok = i == 0
            || !(text.as_bytes()[i - 1].is_ascii_alphanumeric() || text.as_bytes()[i - 1] == b'_');
        before_ok && text[i + 7..].trim_start().starts_with('(')
    })
}

/// Partition `opts.cpp_files`. `Err` is a driver-main feature that is not implemented.
pub(crate) fn classify(opts: &Options) -> Result<Parts, String> {
    let mut parts = Parts::default();
    for f in &opts.cpp_files {
        let path = resolve(opts, f);
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        if let Some(dm) = DriverMain::parse(&text) {
            if let Some(why) = dm.unsupported() {
                return Err(why.to_string());
            }
            let abs = std::fs::canonicalize(&path)
                .map(|p| p.display().to_string())
                .unwrap_or(path);
            parts.driver = Some((abs, dm));
            continue;
        }
        let stem = Path::new(f).file_stem().and_then(|s| s.to_str());
        if stem == Some("TestVpiMain") {
            parts.vpi_main = true;
            continue;
        }
        if let Some(stem) = stem
            && test_regress_rs::PORTED.contains(&stem)
        {
            parts.tb = Some(stem.to_owned());
            continue;
        }
        if defines_main(&text) || defines_main(&included_text(&text)) {
            // `--exe` with a hand-written `main`: it still has to be compiled, as the test's code.
            if opts.exe && !opts.binary && parts.cpp_main.is_none() {
                parts.cpp_main = Some(path.clone());
                parts.libs.push(path);
            }
        } else {
            parts.libs.push(path);
        }
    }
    Ok(parts)
}

fn base_c(c: DpiC) -> &'static str {
    match c {
        DpiC::Void => "void",
        DpiC::Int { bits: 8, unsigned } => ["char", "unsigned char"][usize::from(unsigned)],
        DpiC::Int { bits: 16, unsigned } => ["short", "unsigned short"][usize::from(unsigned)],
        DpiC::Int { bits: 64, unsigned } => {
            ["long long", "unsigned long long"][usize::from(unsigned)]
        }
        DpiC::Int { unsigned, .. } => ["int", "unsigned int"][usize::from(unsigned)],
        DpiC::Bit => "svBit",
        DpiC::Logic => "svLogic",
        DpiC::BitVec => "svBitVecVal",
        DpiC::LogicVec => "svLogicVecVal",
        DpiC::Real => "double",
        DpiC::ShortReal => "float",
        DpiC::Str => "const char*",
        DpiC::Chandle => "void*",
        DpiC::Other => "void*",
        DpiC::Open => "svOpenArrayHandle",
    }
}

/// `AstVar::dpiArgType` (`V3AstNodes.cpp:4414`): inputs by value (vectors by `const` pointer),
/// outputs and inouts by pointer.
fn arg_c(c: DpiC, dir: ArgDir) -> String {
    if c == DpiC::Open {
        return "const svOpenArrayHandle".to_owned();
    }
    let input = matches!(dir, ArgDir::Input);
    let base = base_c(c);
    match c {
        DpiC::BitVec | DpiC::LogicVec => {
            format!("{}{base}*", if input { "const " } else { "" })
        }
        _ if input => base.to_owned(),
        _ => format!("{base}*"),
    }
}

fn prototype(name: &str, ret: DpiC, args: &[(DpiC, ArgDir, String)]) -> String {
    let list: Vec<String> = args
        .iter()
        .map(|(c, d, n)| format!("{} {n}", arg_c(*c, *d)))
        .collect();
    format!("extern {} {name}({});\n", base_c(ret), list.join(", "))
}

/// The text of `V<prefix>__Dpi.h`.
pub(crate) fn dpi_header(prefix: &str, d: &Design) -> String {
    let mut exports = BTreeMap::new();
    for e in &d.exports {
        let args: Vec<_> = e
            .arg_c
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let dir = e.dirs.get(i).copied().unwrap_or(ArgDir::Input);
                let n = e
                    .arg_names
                    .get(i)
                    .map_or_else(String::new, |s| s.to_string());
                (*c, dir, if n.is_empty() { format!("x{i}") } else { n })
            })
            .collect();
        exports.insert(
            e.c_name.to_string(),
            prototype(e.c_name.as_str(), e.ret_c, &args),
        );
    }
    let mut imports = BTreeMap::new();
    for im in d.imports.iter() {
        let args: Vec<_> = im
            .arg_c
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let dir = im.dirs.get(i).copied().unwrap_or(ArgDir::Input);
                let n = im
                    .arg_names
                    .get(i)
                    .map_or_else(String::new, |s| s.to_string());
                (*c, dir, if n.is_empty() { format!("x{i}") } else { n })
            })
            .collect();
        imports.insert(
            im.name.to_string(),
            prototype(
                im.name.as_str(),
                if im.is_task {
                    DpiC::Int {
                        bits: 32,
                        unsigned: false,
                    }
                } else {
                    im.ret_c
                },
                &args,
            ),
        );
    }
    let guard = format!("VERILATED_{}__DPI_H_", prefix.to_uppercase());
    let mut s = String::new();
    s.push_str("// Verilated -*- C++ -*-\n");
    s.push_str(
        "// DESCRIPTION: Verilator output: Prototypes for DPI import and export functions.\n",
    );
    s.push_str("//\n");
    s.push_str(
        "// Verilator includes this file in all generated .cpp files that use DPI functions.\n",
    );
    s.push_str(
        "// Manually include this file where DPI .c import functions are declared to ensure\n",
    );
    s.push_str("// the C functions match the expectations of the DPI imports.\n\n");
    s.push_str(&format!("#ifndef {guard}\n#define {guard}  // guard\n\n"));
    s.push_str("#include \"svdpi.h\"\n\n#ifdef __cplusplus\nextern \"C\" {\n#endif\n\n");
    if !exports.is_empty() {
        s.push_str("\n// DPI EXPORTS\n");
        exports.values().for_each(|p| s.push_str(p));
    }
    if !imports.is_empty() {
        s.push_str("\n// DPI IMPORTS\n");
        imports.values().for_each(|p| s.push_str(p));
    }
    s.push_str("\n#ifdef __cplusplus\n}\n#endif\n\n#endif  // guard\n");
    s
}

/// Signature element for [`carc_dpi::carc_dpi_export`] (see `carc-dpi/src/export.rs`).
fn sig_elem(c: DpiC, width: u32) -> Option<String> {
    Some(match c {
        DpiC::Int { bits, unsigned } => format!("{}{bits}", if unsigned { 'u' } else { 'n' }),
        DpiC::Bit => "T1".to_owned(),
        DpiC::Logic => "G1".to_owned(),
        DpiC::BitVec => format!("V{width}"),
        DpiC::LogicVec => format!("L{width}"),
        DpiC::Real => "r64".to_owned(),
        DpiC::ShortReal => "f32".to_owned(),
        DpiC::Str => "s0".to_owned(),
        DpiC::Chandle => "c64".to_owned(),
        DpiC::Void | DpiC::Other | DpiC::Open => return None,
    })
}

/// C definitions of every `export "DPI-C"` function: each packs its arguments' addresses and calls
/// `carc_dpi_export`, which runs the SystemVerilog subroutine in the interpreter.
pub(crate) fn export_stubs(prefix: &str, d: &Design) -> String {
    let mut s = format!(
        "#include \"{prefix}__Dpi.h\"\nextern void carc_dpi_export(const char*, const char*, void* const*, void*);\n"
    );
    let mut done = std::collections::BTreeSet::new();
    for e in &d.exports {
        let name = e.c_name.as_str();
        if !done.insert(name.to_owned()) {
            continue;
        }
        let mut sig = Vec::new();
        let mut params = Vec::new();
        let mut addrs = Vec::new();
        let mut ok = true;
        for (i, c) in e.arg_c.iter().enumerate() {
            let dir = e.dirs.get(i).copied().unwrap_or(ArgDir::Input);
            let w = e.arg_w.get(i).copied().unwrap_or(0);
            let Some(el) = sig_elem(*c, w) else {
                ok = false;
                break;
            };
            let d = match dir {
                ArgDir::Input => 'i',
                ArgDir::Output => 'o',
                _ => 'x',
            };
            sig.push(format!("{el}{d}"));
            let n = format!("x{i}");
            let ptr = matches!(dir, ArgDir::Output | ArgDir::Inout)
                || (matches!(c, DpiC::BitVec | DpiC::LogicVec));
            addrs.push(if ptr {
                format!("(void*){n}")
            } else {
                format!("(void*)&{n}")
            });
            params.push(format!("{} {n}", arg_c(*c, dir)));
        }
        if !ok {
            continue;
        }
        let void = matches!(e.ret_c, DpiC::Void | DpiC::Other);
        s.push_str(&format!(
            "{} {name}({}) {{\n  void* a[] = {{{}0}};\n",
            base_c(e.ret_c),
            if params.is_empty() {
                "void".to_owned()
            } else {
                params.join(", ")
            },
            addrs.iter().map(|a| format!("{a}, ")).collect::<String>(),
        ));
        if !void {
            s.push_str(&format!("  {} r;\n", base_c(e.ret_c)));
        }
        s.push_str(&format!(
            "  carc_dpi_export(\"{name}\", \"{}\", a, {});\n",
            sig.join(","),
            if void { "0" } else { "&r" }
        ));
        if !void {
            s.push_str("  return r;\n");
        }
        s.push_str("}\n");
    }
    s
}

const VERILATED_H: &str = include_str!("../../carcilator-dpi/include/verilated.h");
const VPI_USER_H: &str = include_str!("../../carcilator-vpi/include/vpi_user.h");
const SV_VPI_USER_H: &str = include_str!("../../carcilator-vpi/include/sv_vpi_user.h");
const SHIM_VERILATED_H: &str = include_str!("../../carcilator-vpi/include/verilated.h");
const SHIM_VERILATED_VPI_H: &str = include_str!("../../carcilator-vpi/include/verilated_vpi.h");
const SHIM_VCD_H: &str = include_str!("../../carcilator-vpi/include/verilated_vcd_c.h");
const SHIM_SAIF_H: &str = include_str!("../../carcilator-vpi/include/verilated_saif_c.h");
const SHIM_COV_H: &str = include_str!("../../carcilator-vpi/include/verilated_cov.h");
const SHIM_OS_H: &str = include_str!("../../carcilator-vpi/include/verilatedos.h");
const SHIM_FST_H: &str = include_str!("../../carcilator-vpi/include/verilated_fst_c.h");
const SVDPI_H: &str = include_str!("../../carcilator-dpi/include/svdpi.h");

fn run_cc(cmd: &mut Command, what: &str) -> Result<(), String> {
    let out = cmd
        .output()
        .map_err(|e| format!("%Error: cannot run the C compiler for {what}: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "%Error: compiling {what} failed:\n{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ))
    }
}

/// Compile the user DPI sources to objects in `mdir_abs` (position-independent, with the
/// defines Verilator's `verilated.mk.in:88-110` gives user code).
fn compile_libs(
    opts: &Options,
    mdir_abs: &Path,
    prefix: &str,
    libs: &[String],
) -> Result<Vec<PathBuf>, String> {
    let mut defs = vec![
        "-DVERILATOR=1".to_owned(),
        format!("-DVM_PREFIX_INCLUDE_DPI=<{prefix}__Dpi.h>"),
        format!("-D{}", prefix.trim_start_matches('V').to_uppercase()),
    ];
    for f in &opts.cflags_passthrough {
        // make runs in the object directory: a relative `-I<dir>` names a directory below `-Mdir`
        defs.extend(f.split_whitespace().map(|w| match w.strip_prefix("-I") {
            Some(d) if !d.is_empty() && Path::new(d).is_relative() => {
                format!("-I{}", mdir_abs.join(d).display())
            }
            _ => w.to_owned(),
        }));
    }
    let inc = opts.string("compiler-include");
    if !inc.is_empty() {
        let p = resolve(opts, inc);
        let p = std::fs::canonicalize(&p).map_or(p, |a| a.display().to_string());
        defs.extend(["-include".to_owned(), p]);
    }
    for f in &opts.force_incs {
        let p = resolve(opts, f);
        let p = std::fs::canonicalize(&p).map_or(p, |a| a.display().to_string());
        defs.extend(["-include".to_owned(), p]);
    }
    // `<prefix>.mk` `VM_TRACE*`: a test main guards its tracer with them.
    let traced =
        opts.trace || opts.trace_enabled_vcd || opts.trace_enabled_fst || opts.trace_enabled_saif;
    if traced {
        defs.push("-DVM_TRACE=1".to_owned());
        if opts.trace_enabled_fst {
            defs.push("-DVM_TRACE_FST=1".to_owned());
        } else if opts.trace_enabled_saif {
            defs.push("-DVM_TRACE_SAIF=1".to_owned());
        } else {
            defs.push("-DVM_TRACE_VCD=1".to_owned());
        }
    }
    let mut objs = Vec::new();
    for (i, src) in libs.iter().enumerate() {
        let c_lang = Path::new(src).extension().is_some_and(|e| e == "c");
        let o = mdir_abs.join(format!("{prefix}__dpi{i}.o"));
        let mut cc = Command::new(if c_lang { "cc" } else { "c++" });
        cc.args(["-c", "-fPIC", "-w", "-O1", "-I"])
            .arg(mdir_abs)
            .args(&defs);
        if !c_lang && std::fs::read_to_string(src).is_ok_and(|t| defines_main(&t)) {
            // The test's own `main` runs under the generated testbench (`carcilator_vpi::shim`).
            let sdir = Path::new(src)
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_default();
            cc.arg(format!("-DVM_PREFIX={prefix}"))
                .arg(format!("-DVM_PREFIX_INCLUDE=<{prefix}.h>"))
                .arg(format!("-DVM_PREFIX_ROOT_INCLUDE=<{prefix}___024root.h>"))
                .arg(format!("-DTEST_OBJ_DIR={}", mdir_abs.display()))
                .arg("-I")
                .arg(&sdir);
            if let Some(up) = sdir.parent() {
                cc.arg("-I").arg(up);
            }
        }
        cc.arg(src).arg("-o").arg(&o);
        run_cc(&mut cc, src)?;
        if !c_lang && std::fs::read_to_string(src).is_ok_and(|t| defines_main(&t)) {
            // The test's `main` keeps its C++ semantics (falling off the end returns 0) and is
            // renamed in the object, so the generated testbench can call it.
            run_cc(
                Command::new("objcopy")
                    .arg("--redefine-sym")
                    .arg("main=carc_cxx_main")
                    .arg(&o),
                "the test's main",
            )?;
        }
        objs.push(o);
    }
    Ok(objs)
}

/// A C++ identifier for Verilog name `n`: anything outside `[A-Za-z0-9_]` becomes `__0<hex>`
/// (`AstNode::encodeName`).
fn cxx_ident(n: &str) -> String {
    let mut s = String::new();
    for (i, c) in n.chars().enumerate() {
        if i == 0 && c.is_ascii_digit() {
            s.push_str(&format!("__0{:02x}", c as u32));
        } else if c.is_ascii_alphanumeric() || c == '_' {
            s.push(c);
        } else {
            s.push_str(&format!("__0{:02x}", c as u32));
        }
    }
    s
}

/// C++ type of a port of `bits` bits (`V3EmitCModel.cpp` / `AstVar::cType`).
fn port_ctype(bits: u32) -> String {
    match bits {
        0..=8 => "CData".to_owned(),
        9..=16 => "SData".to_owned(),
        17..=32 => "IData".to_owned(),
        33..=64 => "QData".to_owned(),
        _ => format!("VlWide<{}>", bits.div_ceil(32)),
    }
}

/// `V<top>___024root.h`: the class `rootp->` points to. Its members are the public variables of
/// the hierarchy under their flattened names (`t__DOT__sub__DOT__x`), held like the ports and
/// moved to and from the model by the VPI table (`carc_shim_var_get` / `_set`). `scope_prefix`
/// is the model name when the top instance carries one (`top.t`).
pub(crate) fn root_header(prefix: &str, d: &Design, scope_prefix: &str) -> String {
    let mut members = String::new();
    let mut adds = String::new();
    if let Some(&top) = d.tops.first() {
        let mut stack = vec![(top, String::new(), String::new())];
        while let Some((i, dotted, flat)) = stack.pop() {
            let inst = &d.insts[i];
            let nm = inst.name.as_str();
            let nm = nm.strip_prefix(scope_prefix).unwrap_or(nm);
            let (dotted, flat) = if dotted.is_empty() {
                (nm.to_owned(), cxx_ident(nm))
            } else {
                (
                    format!("{dotted}.{nm}"),
                    format!("{flat}__DOT__{}", cxx_ident(nm)),
                )
            };
            for v in d.defs[inst.def].vars.iter() {
                if !(v.attrs.public || v.attrs.forceable)
                    || matches!(v.kind, carc_ir::VarKind::Param { .. })
                {
                    continue;
                }
                let Some(b) = d.types.bits_info(v.ty) else {
                    continue;
                };
                // The names the model registers: the variable itself when it is public, and
                // the two force controls of a `forceable` one (V3Force `__VforceEn`/`__VforceVal`).
                let mut names = Vec::new();
                if v.attrs.public {
                    names.push(v.name.as_str().to_owned());
                }
                if v.attrs.forceable && matches!(d.types.get(v.ty), carc_ir::Type::Bits { .. }) {
                    names.push(format!("{}__VforceEn", v.name.as_str()));
                    names.push(format!("{}__VforceVal", v.name.as_str()));
                }
                for nm in names {
                    let id = format!("{flat}__DOT__{}", cxx_ident(&nm));
                    members.push_str(&format!("    {} {id}{{}};\n", port_ctype(b.width.max(1))));
                    adds.push_str(&format!(
                        "        p.add(\"{scope_prefix}{dotted}.{nm}\", &{id}, sizeof({id}), {}, true, true);\n",
                        (b.width.max(1) as usize).div_ceil(64)
                    ));
                }
            }
            for &c in inst.children.iter().rev() {
                stack.push((c, dotted.clone(), flat.clone()));
            }
        }
    }
    format!(
        "#ifndef CARCILATOR_ROOT_H_{prefix}\n#define CARCILATOR_ROOT_H_{prefix}\n#include \"verilated.h\"\n\
class {prefix}___024root final {{\npublic:\n{members}\
    void carcAdd(CarcPorts& p) {{\n{adds}    }}\n}};\n#endif\n"
    )
}

/// `V<top>.h` for the C++ shim: the class whose public members are the top ports
/// (`V3EmitCModel.cpp` `emitHeader`). The members hold the values the test reads and writes;
/// `CarcPorts` (verilated.h) moves them to and from the Rust model by name around `eval()`.
pub(crate) fn model_header(prefix: &str, d: &Design) -> String {
    // (name, bits, is input)
    let mut ports: Vec<(String, u32, bool)> = Vec::new();
    if let Some(&top) = d.tops.first() {
        for v in d.defs[d.insts[top].def].vars.iter() {
            if let carc_ir::VarKind::Port { dir } = &v.kind {
                let bits = d.types.bits_info(v.ty).map_or(64, |b| b.width.max(1));
                ports.push((
                    v.name.to_string(),
                    bits,
                    !matches!(dir, carc_ir::PortDir::Output),
                ));
            }
        }
    }
    let mut members = String::new();
    let mut descs = String::new();
    for (p, bits, input) in &ports {
        let id = cxx_ident(p);
        members.push_str(&format!("    {} {id}{{}};\n", port_ctype(*bits)));
        descs.push_str(&format!(
            "        m_ports.add(\"{p}\", &{id}, sizeof({id}), {}, {input});\n",
            (*bits as usize).div_ceil(64).max(1)
        ));
    }
    format!(
        "#ifndef CARCILATOR_MODEL_H_{prefix}\n#define CARCILATOR_MODEL_H_{prefix}\n#include \"verilated.h\"\n#include \"{prefix}___024root.h\"\n\
class {prefix} final : public VerilatedModel {{\npublic:\n{members}    {prefix}___024root* const rootp = &m_root;\n\
    explicit {prefix}(VerilatedContext* contextp, const char* name = \"TOP\")\n        : VerilatedModel(*contextp), m_name(name) {{ init(); }}\n\
    explicit {prefix}(const char* name = \"TOP\")\n        : VerilatedModel(*Verilated::defaultContextp()), m_name(name) {{ init(); }}\n\
    {prefix}(const {prefix}&) = delete;\n    {prefix}& operator=(const {prefix}&) = delete;\n\
    ~{prefix}() override {{ carc_shim_register_sync(nullptr, nullptr); }}\n\
    void eval() {{ carc_shim_eval(); }}\n    void eval_step() {{ carc_shim_eval_step(); }}\n\
    void eval_end_step() {{ carc_shim_eval_end_step(); }}\n    void final() {{ carc_shim_final(); }}\n\
    bool eventsPending() {{ m_ports.push(); return carc_shim_events_pending() != 0; }}\n\
    uint64_t nextTimeSlot() {{ return carc_shim_next_time_slot(); }}\n\
    template <typename T> void trace(T* tfp, int levels, int = 0) {{ tfp->carcAttach(levels); }}\n\
    const char* name() const override {{ return m_name.c_str(); }}\n\
    const char* hierName() const override {{ return m_name.c_str(); }}\n\
    const char* modelName() const override {{ return \"{prefix}\"; }}\n\
private:\n    static {prefix}*& self() {{ static {prefix}* s = nullptr; return s; }}\n\
    static void doPush() {{ if (self()) self()->m_ports.push(); }}\n\
    static void doPull() {{ if (self()) self()->m_ports.pull(); }}\n\
    void init() {{\n{descs}        m_root.carcAdd(m_ports);\n        self() = this; carc_shim_register_sync(&doPush, &doPull); m_ports.pull(); }}\n\
    std::string m_name;\n    CarcPorts m_ports;\n    {prefix}___024root m_root;\n\
}};\n#endif\n"
    )
}

/// The C++ functions behind `$c` text (`Design::inline_c`): operands are `int`/`long long`
/// parameters `a<i>`; a statement calling a plain function `f("..", 1)` first declares it
/// `extern "C"` from its literal arguments (the test's own C++ defines it).
pub(crate) fn inline_c_glue(d: &Design, forced: bool) -> String {
    use carc_ir::InlinePart;
    let mut s = String::from("#include \"verilated.h\"\n");
    for ic in &d.inline_c {
        let mut body = String::new();
        for p in &ic.parts {
            match p {
                InlinePart::Text(t) => body.push_str(t),
                InlinePart::Arg(i) => body.push_str(&format!("a{i}")),
            }
        }
        let params: Vec<String> = (0..ic.nargs).map(|i| format!("long long a{i}")).collect();
        let params = if params.is_empty() {
            "void".to_owned()
        } else {
            params.join(", ")
        };
        let t = body.trim_start();
        // Text ending in `;` is a statement (`CStmt`), whatever type the operand carried.
        let stmt = ic.ret_bits == 0 || body.trim_end().ends_with(';');
        if stmt {
            // A `-FI` header declares what the text calls; `VL_*`/`vl_*` are the runtime's macros
            // and functions (verilated.h).
            if let Some((name, args)) = t.split_once('(')
                && !forced
                && !name.trim_start().starts_with("VL_")
                && !name.trim_start().starts_with("vl_")
                && !name.contains("::")
                && !name.trim().is_empty()
                && name
                    .trim()
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_')
            {
                let tys: Vec<&str> =
                    split_args(args.trim_end().trim_end_matches(';').trim_end_matches(')'))
                        .iter()
                        .map(|a| {
                            if a.trim_start().starts_with('"') {
                                "const char*"
                            } else {
                                "long long"
                            }
                        })
                        .collect();
                s.push_str(&format!(
                    "extern \"C\" void {}({});\n",
                    name.trim(),
                    tys.join(", ")
                ));
            }
            // The body has C++ linkage (its block-scope `extern` declarations name the test's
            // C++ functions); only the thin wrapper is `extern "C"`.
            let call: Vec<String> = (0..ic.nargs).map(|i| format!("a{i}")).collect();
            s.push_str(&format!(
                "static void {0}_body({params}) {{ {body} }}\nextern \"C\" {2} {0}({params}) {{ {0}_body({1}); {3}}}\n",
                ic.name,
                call.join(", "),
                if ic.ret_bits == 0 { "void" } else { "int" },
                if ic.ret_bits == 0 { "" } else { "return 0; " }
            ));
        } else {
            let ty = if ic.ret_bits <= 32 {
                "int"
            } else {
                "long long"
            };
            let call: Vec<String> = (0..ic.nargs).map(|i| format!("a{i}")).collect();
            s.push_str(&format!(
                "static {ty} {0}_body({params}) {{ return {body}; }}\nextern \"C\" {ty} {0}({params}) {{ return {0}_body({1}); }}\n",
                ic.name,
                call.join(", ")
            ));
        }
    }
    s
}

/// Split a C argument list at top-level commas (string literals respected).
fn split_args(a: &str) -> Vec<String> {
    let (mut out, mut cur, mut depth, mut quote, mut esc) =
        (Vec::new(), String::new(), 0, false, false);
    for c in a.chars() {
        if quote {
            cur.push(c);
            if esc {
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else if c == '"' {
                quote = false;
            }
            continue;
        }
        match c {
            '"' => {
                quote = true;
                cur.push(c);
            }
            '(' | '[' | '{' => {
                depth += 1;
                cur.push(c);
            }
            ')' | ']' | '}' => {
                depth -= 1;
                cur.push(c);
            }
            ',' if depth == 0 => out.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur);
    }
    out
}

/// One `-LDFLAGS` word. A library file named relative to `-Mdir` (`secret/libsecret.a`: Verilator's
/// makefile links from the object directory) becomes an absolute path; anything else is kept.
fn link_token(opts: &Options, t: &str) -> String {
    let is_lib = [".a", ".so", ".o"].iter().any(|e| t.ends_with(e));
    if is_lib && !t.starts_with('-') {
        let p = resolve(opts, t);
        if Path::new(&p).exists() {
            return std::fs::canonicalize(&p).map_or(p, |a| a.display().to_string());
        }
    }
    t.to_owned()
}

/// What the native flow links for the C compatibility layer.
pub(crate) struct NativeLink {
    /// Static archive of the compiled user code (`None`: only prebuilt libraries).
    pub archive: Option<PathBuf>,
    /// Extra linker arguments (prebuilt `.a`/`.so`/`.o` files, `-l`, flags).
    pub link: Vec<String>,
    /// Any user source is C++.
    pub cxx: bool,
}

/// The native flow's counterpart of [`prepare`]: write the same headers, compile the user code,
/// and archive it (`ar`) for the generated crate's `build.rs` to link, instead of a shared
/// object for `dlopen`. Exports are not stubbed here: the generated crate defines them itself.
pub(crate) fn prepare_native(
    opts: &Options,
    d: &Design,
    prefix: &str,
    libs: &[String],
    scope_prefix: &str,
) -> Result<Option<NativeLink>, String> {
    let mdir = Path::new(&opts.mdir);
    if d.imports.is_empty() && d.exports.is_empty() && libs.is_empty() {
        return Ok(None);
    }
    std::fs::create_dir_all(mdir).map_err(|e| format!("%Error: {}: {e}", mdir.display()))?;
    let w = |name: String, text: &str| {
        std::fs::write(mdir.join(&name), text)
            .map_err(|e| format!("%Error: Can't write {name} in {}: {e}", mdir.display()))
    };
    w(format!("{prefix}__Dpi.h"), &dpi_header(prefix, d))?;
    w("svdpi.h".to_owned(), SVDPI_H)?;
    w("verilated.h".to_owned(), VERILATED_H)?;
    w("vpi_user.h".to_owned(), VPI_USER_H)?;
    w("sv_vpi_user.h".to_owned(), SV_VPI_USER_H)?;
    // A test's own C++ `main`, and `$c` text, are compiled against the shim view of `Verilated*`
    // and `V<top>`.
    let has_main = libs
        .iter()
        .any(|l| std::fs::read_to_string(l).is_ok_and(|t| defines_main(&t)));
    if has_main || !d.inline_c.is_empty() {
        w("verilated.h".to_owned(), SHIM_VERILATED_H)?;
        w("verilated_vpi.h".to_owned(), SHIM_VERILATED_VPI_H)?;
        w("verilated_vcd_c.h".to_owned(), SHIM_VCD_H)?;
        w("verilated_fst_c.h".to_owned(), SHIM_FST_H)?;
        w("verilated_saif_c.h".to_owned(), SHIM_SAIF_H)?;
        w("verilated_cov.h".to_owned(), SHIM_COV_H)?;
        w("verilatedos.h".to_owned(), SHIM_OS_H)?;
    }
    if has_main {
        w(format!("{prefix}.h"), &model_header(prefix, d))?;
        w(
            format!("{prefix}___024root.h"),
            &root_header(prefix, d, scope_prefix),
        )?;
    }
    let mut link = Vec::new();
    for f in &opts.ld_lib_files {
        let p = resolve(opts, f);
        let p = std::fs::canonicalize(&p).map_or(p, |a| a.display().to_string());
        if let Some(dir) = Path::new(&p).parent().filter(|_| p.ends_with(".so")) {
            link.push(format!("-Wl,-rpath,{}", dir.display()));
        }
        link.push(p);
    }
    for f in &opts.ldflags {
        link.extend(f.split_whitespace().map(|t| link_token(opts, t)));
    }
    if libs.is_empty() && d.inline_c.is_empty() {
        return Ok(Some(NativeLink {
            archive: None,
            link,
            cxx: false,
        }));
    }
    let mdir_abs = std::fs::canonicalize(mdir).map_err(|e| e.to_string())?;
    let mut all_libs = libs.to_vec();
    if !d.inline_c.is_empty() {
        let g = mdir_abs.join(format!("{prefix}__inline_c.cpp"));
        std::fs::write(&g, inline_c_glue(d, !opts.force_incs.is_empty()))
            .map_err(|e| format!("%Error: Can't write {}: {e}", g.display()))?;
        all_libs.push(g.display().to_string());
    }
    let libs = &all_libs[..];
    let objs = compile_libs(opts, &mdir_abs, prefix, libs)?;
    let ar = mdir_abs.join(format!("lib{prefix}__dpi.a"));
    let _ = std::fs::remove_file(&ar);
    let mut cmd = Command::new("ar");
    cmd.arg("crs").arg(&ar).args(&objs);
    run_cc(&mut cmd, "the DPI archive")?;
    let cxx = libs
        .iter()
        .any(|l| !Path::new(l).extension().is_some_and(|e| e == "c"));
    Ok(Some(NativeLink {
        archive: Some(ar),
        link,
        cxx,
    }))
}

/// Write the DPI headers into `-Mdir` and compile the user DPI code. Returns the shared object.
pub(crate) fn prepare(
    opts: &Options,
    d: &Design,
    prefix: &str,
    libs: &[String],
) -> Result<Option<String>, String> {
    let mdir = Path::new(&opts.mdir);
    let has_dpi = !d.imports.is_empty() || !d.exports.is_empty();
    if !has_dpi && libs.is_empty() {
        return Ok(None);
    }
    std::fs::create_dir_all(mdir).map_err(|e| format!("%Error: {}: {e}", mdir.display()))?;
    let w = |name: String, text: &str| {
        std::fs::write(mdir.join(&name), text)
            .map_err(|e| format!("%Error: Can't write {name} in {}: {e}", mdir.display()))
    };
    w(format!("{prefix}__Dpi.h"), &dpi_header(prefix, d))?;
    w("svdpi.h".to_owned(), SVDPI_H)?;
    w("verilated.h".to_owned(), VERILATED_H)?;
    w("vpi_user.h".to_owned(), VPI_USER_H)?;
    w("sv_vpi_user.h".to_owned(), SV_VPI_USER_H)?;
    // Without imports or exports nothing calls into the C code; a `--vpi` PLI file stays unloaded
    // (there is no VPI yet to resolve its `vpi_*` references).
    if !has_dpi || (libs.is_empty() && opts.ld_lib_files.is_empty()) {
        return Ok(None);
    }
    let mdir_abs = std::fs::canonicalize(mdir).map_err(|e| e.to_string())?;
    let mut objs = compile_libs(opts, &mdir_abs, prefix, libs)?;
    if !d.exports.is_empty() {
        let c = mdir_abs.join(format!("{prefix}__dpi_exports.c"));
        std::fs::write(&c, export_stubs(prefix, d))
            .map_err(|e| format!("%Error: Can't write {}: {e}", c.display()))?;
        let o = mdir_abs.join(format!("{prefix}__dpi_exports.o"));
        let mut cc = Command::new("cc");
        cc.args(["-c", "-fPIC", "-w", "-I"])
            .arg(&mdir_abs)
            .arg(&c)
            .arg("-o")
            .arg(&o);
        run_cc(&mut cc, "the DPI export stubs")?;
        objs.push(o);
    }
    let so = mdir_abs.join(format!("{prefix}__dpi.so"));
    let mut ld = Command::new("c++");
    ld.args(["-shared", "-fPIC", "-o"]).arg(&so).args(&objs);
    // A library named on the command line is wanted even if no object here refers to it.
    ld.arg("-Wl,--no-as-needed");
    for f in &opts.ld_lib_files {
        let p = resolve(opts, f);
        let p = std::fs::canonicalize(&p).map_or(p, |a| a.display().to_string());
        if let Some(dir) = Path::new(&p).parent().filter(|_| p.ends_with(".so")) {
            ld.arg(format!("-Wl,-rpath,{}", dir.display()));
        }
        if p.ends_with(".a") {
            ld.args(["-Wl,--whole-archive", &p, "-Wl,--no-whole-archive"]);
        } else {
            ld.arg(p);
        }
    }
    for f in &opts.ldflags {
        ld.args(f.split_whitespace());
    }
    run_cc(&mut ld, "the DPI library link")?;
    Ok(Some(so.display().to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cxx_model_name_and_port_types() {
        let t = "std::unique_ptr<VM_PREFIX> top{new VM_PREFIX{ctx.get(), \"top\"}};";
        assert_eq!(cxx_top_name(t, "Vt_x").as_deref(), Some("top"));
        assert_eq!(
            cxx_top_name("new Vt_x(\"tb\")", "Vt_x").as_deref(),
            Some("tb")
        );
        assert_eq!(cxx_top_name("new VM_PREFIX;", "Vt_x"), None);
        assert_eq!(port_ctype(1), "CData");
        assert_eq!(port_ctype(33), "QData");
        assert_eq!(port_ctype(128), "VlWide<4>");
    }

    #[test]
    fn main_detection() {
        assert!(defines_main(
            "#include <x>\nint main(int argc, char** argv) {}"
        ));
        assert!(!defines_main(
            "int dpii_main_helper(int x);\nvoid domain(void);"
        ));
        assert!(!defines_main(
            "int dpii_string(const char* s) { return 0; }"
        ));
    }

    #[test]
    fn cxx_names() {
        assert_eq!(cxx_ident("b.c"), "b__02ec");
        assert_eq!(cxx_ident("9num"), "__039num");
        assert_eq!(cxx_ident("clk"), "clk");
    }

    #[test]
    fn inline_c_wrappers_keep_cxx_linkage_inside() {
        use carc_ir::{InlineC, InlinePart, Symbol};
        let mut d = Design::new();
        d.inline_c.push(InlineC {
            name: Symbol::new("carc_cpp_0"),
            parts: vec![InlinePart::Text(
                "[] { extern int f_cpp(); return f_cpp(); }()".into(),
            )],
            nargs: 0,
            ret_bits: 32,
            rust: false,
            pure_fn: false,
            at: Default::default(),
        });
        d.inline_c.push(InlineC {
            name: Symbol::new("carc_cpp_1"),
            parts: vec![InlinePart::Text("t_put(\"t.x\", \"5b\");".into())],
            nargs: 0,
            ret_bits: 32,
            rust: false,
            pure_fn: false,
            at: Default::default(),
        });
        let g = inline_c_glue(&d, false);
        // The test's C++ function is declared inside a C++-linkage body, not an `extern "C"` one.
        assert!(g.contains("static int carc_cpp_0_body(void) { return [] {"));
        assert!(g.contains("extern \"C\" int carc_cpp_0(void) { return carc_cpp_0_body(); }"));
        // Statement text declares the callee `extern "C"` from its literal arguments.
        assert!(g.contains("extern \"C\" void t_put(const char*, const char*);"));
        assert!(g.contains("extern \"C\" int carc_cpp_1(void) { carc_cpp_1_body(); return 0; }"));
        assert_eq!(split_args("\"a,b\", 3, f(1,2)").len(), 3);
    }

    #[test]
    fn arg_types() {
        assert_eq!(
            arg_c(
                DpiC::Int {
                    bits: 8,
                    unsigned: false
                },
                ArgDir::Output
            ),
            "char*"
        );
        assert_eq!(arg_c(DpiC::BitVec, ArgDir::Input), "const svBitVecVal*");
        assert_eq!(arg_c(DpiC::Str, ArgDir::Inout), "const char**");
        assert_eq!(arg_c(DpiC::Chandle, ArgDir::Output), "void**");
    }
}
