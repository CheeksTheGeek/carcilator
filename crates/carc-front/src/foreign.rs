// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Foreign modules (`docs/design/foreign.md`): a module declared with `(* carc_foreign = "<rust path>" *)` and an empty body gets a
//! generated SystemVerilog body for the compile (a shadow copy of its file, like the `$c` rewrite of `inline_c.rs`). The body creates
//! the Rust instance at time 0 and evaluates it on the clock edge (`carc_clock`) or whenever an input changes; its two calls are DPI
//! imports with reserved names (`__carc_foreign_new__<hex path>`, `__carc_foreign_eval__<hex path>`) that the native generator emits as
//! direct calls into the instance (`carcilator_rt::foreign`).

use std::collections::BTreeMap;

use carc_options::options::Options;
use sv_lang_kinds::SymbolKind as YK;

pub use carc_ir::foreign::{EVAL_PREFIX, NEW_PREFIX, Reserved, hex, reserved};

/// A foreign module of the design.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForeignMod {
    /// Module name.
    pub name: String,
    /// Rust type path (`carc_foreign`).
    pub path: String,
    /// The clock input and its edge (`true`: posedge), `None` for a combinational model.
    pub clock: Option<(String, bool)>,
    /// Input port names, in declaration order.
    pub inputs: Vec<String>,
    /// Output port names, in declaration order.
    pub outputs: Vec<String>,
    /// Parameter names, `true` for a `string` parameter.
    pub params: Vec<(String, bool)>,
}

fn attr<'d>(sym: &sv_lang::Symbol<'d>, key: &str) -> Option<String> {
    let v = sym
        .attributes()
        .find(|a| a.name() == key)?
        .attribute_value()?;
    if let Some(s) = v.as_str() {
        return Some(s.to_string());
    }
    // a string literal is an integral value, eight bits per character, the first character in the top byte (LRM 5.9)
    let bits = v.as_integer()?.bits();
    let mut bytes = Vec::new();
    for c in bits.chunks(8).rev() {
        let mut b = 0u8;
        for (i, bit) in c.iter().enumerate() {
            if *bit == sv_lang::Bit::One {
                b |= 1 << i;
            }
        }
        bytes.push(b);
    }
    let s: Vec<u8> = bytes.into_iter().skip_while(|b| *b == 0).collect();
    String::from_utf8(s).ok()
}

/// The foreign modules of `design`: the definitions with `carc_foreign`, their ports and parameters from their first instance.
pub fn collect(design: &sv_lang::Design) -> Vec<ForeignMod> {
    let mut out: BTreeMap<String, ForeignMod> = BTreeMap::new();
    for def in design.definitions() {
        let Some(path) = attr(&def, "carc_foreign") else {
            continue;
        };
        let clock = attr(&def, "carc_clock").map(|c| {
            let neg = attr(&def, "carc_edge").is_some_and(|e| e == "negedge");
            (c, !neg)
        });
        out.insert(
            def.name().to_string(),
            ForeignMod {
                name: def.name().to_string(),
                path,
                clock,
                inputs: Vec::new(),
                outputs: Vec::new(),
                params: Vec::new(),
            },
        );
    }
    if out.is_empty() {
        return Vec::new();
    }
    let mut seen: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut stack: Vec<sv_lang::Symbol<'_>> = design.top_instances().collect();
    while let Some(s) = stack.pop() {
        if let Some(body) = s.instance_body() {
            let dname = body
                .instance_body_definition()
                .map(|d| d.name().to_string())
                .unwrap_or_default();
            if let Some(m) = out.get_mut(&dname)
                && seen.insert(dname.clone())
            {
                for p in body.instance_body_ports() {
                    match p.port_direction() {
                        sv_lang::ArgumentDirection::In => m.inputs.push(p.name().to_string()),
                        sv_lang::ArgumentDirection::Out => m.outputs.push(p.name().to_string()),
                        _ => {}
                    }
                }
                for p in body.members() {
                    if p.kind() == YK::Parameter {
                        let is_str = p.declared_type().is_some_and(|t| t.is_string());
                        m.params.push((p.name().to_string(), is_str));
                    }
                }
            }
            stack.extend(body.members());
        } else if matches!(
            s.kind(),
            YK::GenerateBlock | YK::GenerateBlockArray | YK::InstanceArray
        ) {
            stack.extend(s.members());
        }
    }
    // a foreign module nothing instantiates gets no body
    out.into_values()
        .filter(|m| seen.contains(&m.name))
        .collect()
}

/// The generated body of `m`.
pub fn body(m: &ForeignMod) -> String {
    let h = hex(&m.path);
    let bits = |p: &str| format!("logic [$bits({p})-1:0]");
    let mut s = String::from(
        "\n/* ---- carcilator foreign module body (generated; docs/design/foreign.md) ---- */\n",
    );
    let pdecl: Vec<String> = m
        .params
        .iter()
        .map(|(p, st)| format!("input {} p__{p}", if *st { "string" } else { "longint" }))
        .collect();
    s.push_str(&format!(
        "import \"DPI-C\" function int {NEW_PREFIX}{h}(input string inst{}{});\n",
        if pdecl.is_empty() { "" } else { ", " },
        pdecl.join(", ")
    ));
    let mut eargs = vec!["input int h".to_string(), "input int rst".to_string()];
    for i in &m.inputs {
        eargs.push(format!("input {} i__{i}", bits(i)));
    }
    for o in &m.outputs {
        eargs.push(format!("inout {} o__{o}", bits(o)));
    }
    let form = if m.clock.is_some() { 'c' } else { 'm' };
    s.push_str(&format!(
        "import \"DPI-C\" function int {EVAL_PREFIX}{form}{h}({});\n",
        eargs.join(", ")
    ));
    s.push_str("int __carc_fh = -1;\n");
    for (k, o) in m.outputs.iter().enumerate() {
        s.push_str(&format!(
            "{} __carc_o{k};\nassign {o} = __carc_o{k};\n",
            bits(o)
        ));
    }
    let pvals: Vec<String> = m
        .params
        .iter()
        .map(|(p, st)| {
            if *st {
                p.clone()
            } else {
                format!("longint'({p})")
            }
        })
        .collect();
    let new_call = format!(
        "__carc_fh = {NEW_PREFIX}{h}($sformatf(\"%m\"){}{});",
        if pvals.is_empty() { "" } else { ", " },
        pvals.join(", ")
    );
    let ins: Vec<String> = m.inputs.clone();
    let tmps: Vec<String> = (0..m.outputs.len())
        .map(|k| format!("__carc_t{k}"))
        .collect();
    let call = |rst: u8| {
        let mut a = vec!["__carc_fh".to_string(), rst.to_string()];
        a.extend(ins.iter().cloned());
        a.extend(tmps.iter().cloned());
        format!("__carc_r = {EVAL_PREFIX}{form}{h}({});", a.join(", "))
    };
    let decls = |s: &mut String| {
        s.push_str("  int __carc_r;\n");
        for (k, o) in m.outputs.iter().enumerate() {
            s.push_str(&format!("  {} __carc_t{k};\n", bits(o)));
        }
    };
    let load = |s: &mut String| {
        for k in 0..m.outputs.len() {
            s.push_str(&format!("  __carc_t{k} = __carc_o{k};\n"));
        }
    };
    let store = |s: &mut String, op: &str| {
        for k in 0..m.outputs.len() {
            s.push_str(&format!("  __carc_o{k} {op} __carc_t{k};\n"));
        }
    };
    let control = "  case (__carc_r) 1: $stop; 2: $finish; 3: $fatal(1); default: ; endcase\n";
    // creation (time 0), and the outputs the model gives before its first evaluation
    let make = |s: &mut String| {
        s.push_str(&format!("  if (__carc_fh < 0) begin\n    {new_call}\n"));
        for k in 0..m.outputs.len() {
            s.push_str(&format!("    __carc_t{k} = __carc_o{k};\n"));
        }
        s.push_str(&format!("    {}\n", call(1)));
        for k in 0..m.outputs.len() {
            s.push_str(&format!("    __carc_o{k} = __carc_t{k};\n"));
        }
        s.push_str("  end\n");
    };
    // a combinational model only gets its handle here (its `always_comb` owns the outputs, and runs again once the handle exists:
    // it reads it)
    s.push_str("initial begin\n");
    decls(&mut s);
    if m.clock.is_some() {
        make(&mut s);
    } else {
        s.push_str(&format!("  if (__carc_fh < 0) {new_call}\n"));
    }
    s.push_str("end\n");
    match &m.clock {
        Some((c, pos)) => {
            s.push_str(&format!(
                "always @({} {c}) begin\n",
                if *pos { "posedge" } else { "negedge" }
            ));
            decls(&mut s);
            make(&mut s);
            load(&mut s);
            s.push_str(&format!("  {}\n", call(0)));
            store(&mut s, "<=");
            s.push_str(control);
            s.push_str("end\n");
        }
        None => {
            s.push_str("always_comb begin\n");
            decls(&mut s);
            for k in 0..m.outputs.len() {
                s.push_str(&format!("  __carc_t{k} = 'x;\n"));
            }
            s.push_str(&format!("  if (__carc_fh >= 0) begin\n    {}\n", call(0)));
            for k in 0..m.outputs.len() {
                s.push_str(&format!("    __carc_o{k} = __carc_t{k};\n"));
            }
            s.push_str("  ");
            s.push_str(control.trim_start());
            s.push_str("  end\nend\n");
        }
    }
    s.push_str("/* ---- end of the generated body ---- */\n");
    s
}

/// `src` with the generated body of each module of `mods` it declares inserted before that module's `endmodule`, or `None` when it
/// declares none of them.
pub fn rewrite(src: &str, mods: &[ForeignMod]) -> Option<String> {
    let masked = crate::src_text::mask_comments(src);
    let mut edits: Vec<(usize, String)> = Vec::new();
    for m in mods {
        let key = format!("module {}", m.name);
        let mut from = 0;
        while let Some(off) = masked[from..].find(&key) {
            let at = from + off;
            from = at + key.len();
            let after = masked.as_bytes().get(from).copied().unwrap_or(b' ');
            if crate::src_text::is_ident_byte(after) {
                continue;
            }
            if let Some(e) = masked[from..].find("endmodule") {
                // one line (the body has no `//` comment): the lines after it keep their numbers for diagnostics
                edits.push((from + e, body(m).replace('\n', " ")));
            }
            break;
        }
    }
    if edits.is_empty() {
        return None;
    }
    edits.sort_by_key(|e| std::cmp::Reverse(e.0));
    let mut out = src.to_string();
    for (at, text) in edits {
        out.insert_str(at, &text);
    }
    Some(out)
}

/// The rewritten command-line files (`spelling -> text`) for the foreign modules of `design`, empty when it has none.
pub fn plan(opts: &Options, design: &sv_lang::Design) -> BTreeMap<String, String> {
    let mods = collect(design);
    // `CARC_FOREIGN_DEBUG=1`: what was found
    if std::env::var_os("CARC_FOREIGN_DEBUG").is_some() {
        eprintln!("carc-foreign: {} foreign module(s): {mods:?}", mods.len());
    }
    let mut files = BTreeMap::new();
    if mods.is_empty() {
        return files;
    }
    for f in &opts.files {
        let path = crate::compile::resolve_file(opts, f).unwrap_or_else(|| f.clone());
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        if !text.contains("carc_foreign") {
            continue;
        }
        if let Some(r) = rewrite(&text, &mods) {
            files.insert(f.clone(), r);
        }
    }
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(clock: Option<(&str, bool)>) -> ForeignMod {
        ForeignMod {
            name: "Ctr".into(),
            path: "toy::Ctr".into(),
            clock: clock.map(|(c, p)| (c.to_string(), p)),
            inputs: vec!["clk".into(), "en".into()],
            outputs: vec!["q".into()],
            params: vec![("Step".into(), false), ("Tag".into(), true)],
        }
    }

    #[test]
    fn the_import_names_spell_the_rust_path_and_form() {
        let n = format!("{EVAL_PREFIX}c{}", hex("toy::Ctr"));
        assert_eq!(
            reserved(&n),
            Some(Reserved::Eval("toy::Ctr".to_string(), true))
        );
        let n = format!("{EVAL_PREFIX}m{}", hex("toy::Add"));
        assert_eq!(
            reserved(&n),
            Some(Reserved::Eval("toy::Add".to_string(), false))
        );
        assert_eq!(
            reserved(&format!("{NEW_PREFIX}{}", hex("a::B"))),
            Some(Reserved::New("a::B".to_string()))
        );
        assert_eq!(reserved("pvh_clock"), None);
    }

    #[test]
    fn a_clocked_body_creates_evaluates_on_the_edge_and_applies_outputs_late() {
        let b = body(&m(Some(("clk", true))));
        assert!(b.contains("always @(posedge clk) begin"), "{b}");
        assert!(b.contains("__carc_o0 <= __carc_t0;"), "{b}");
        assert!(b.contains("assign q = __carc_o0;"), "{b}");
        assert!(b.contains("$sformatf(\"%m\"), longint'(Step), Tag)"), "{b}");
        assert!(b.contains("input string p__Tag"), "{b}");
        assert!(b.contains("inout logic [$bits(q)-1:0] o__q"), "{b}");
        assert!(!b.contains("always_comb"), "{b}");
    }

    #[test]
    fn a_combinational_body_is_always_comb_with_direct_outputs() {
        let b = body(&m(None));
        assert!(b.contains("always_comb begin"), "{b}");
        assert!(b.contains("    __carc_o0 = __carc_t0;"), "{b}");
        assert!(!b.contains("<="), "{b}");
    }

    #[test]
    fn the_body_goes_before_the_modules_own_endmodule() {
        let src = "module Ctrl; endmodule\n(* carc_foreign = \"toy::Ctr\" *)\nmodule Ctr #(parameter Step = 1, parameter string Tag = \"t\") (input clk, input en, output [7:0] q);\nendmodule // Ctr\nmodule top; endmodule\n";
        let r = rewrite(src, &[m(None)]).unwrap();
        let at = r.find("carcilator foreign module body").unwrap();
        // one line: the module's `endmodule` keeps its line number
        assert_eq!(
            r.lines().position(|l| l.contains("endmodule // Ctr")),
            src.lines().position(|l| l.contains("endmodule // Ctr")),
            "{r}"
        );
        assert!(r[..at].contains("module Ctr #"), "{r}");
        assert!(r[at..].contains("endmodule // Ctr"), "{r}");
        assert!(r.starts_with("module Ctrl; endmodule"), "{r}");
    }
}
