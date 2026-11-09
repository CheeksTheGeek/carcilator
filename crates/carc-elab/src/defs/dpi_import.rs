// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! DPI-C import declarations (LRM 35.5): each `import "DPI-C"` subroutine becomes one
//! [`carc_ir::DpiImport`] in `Design::imports`, and calls to it lower to `Op::DpiCall`.
//!
//! The imports are created in phase 1 (serial) so that their `TypeId`s live in the seed table that
//! every worker copies; the workers only look the `ImportId` up (`PkgTable::dpi`). The C name is
//! not available from slang's symbol (`import "DPI-C" c_name = function f`), so it is read back
//! from the declaration's syntax.

use super::*;
use carc_ir::{ArgDir, DpiC, DpiExport, DpiImport, ImportId};
use sv_lang::MethodFlags;

/// The pieces of an `import "DPI-C"` header that slang's symbol does not expose.
pub(crate) struct DpiHeader {
    pub c_name: Option<String>,
    pub pure_fn: bool,
}

/// Parse the text of a `import "DPI-C" [context|pure] [c_name =] function|task ...` declaration.
pub(crate) fn parse_header(text: &str) -> DpiHeader {
    // The node text starts with its leading trivia (comments such as `//=====`, which may
    // themselves say "imported"): start at the keyword `import` that is followed by the string.
    let text = &text[import_keyword(text)..];
    let spaced = text.replace('=', " = ").replace('(', " ( ");
    let mut toks = spaced.split_whitespace();
    let mut c_name = None;
    let mut pure_fn = false;
    let mut prev = "";
    for t in toks.by_ref() {
        match t {
            "function" | "task" | "(" => break,
            "pure" => pure_fn = true,
            "=" => c_name = Some(prev.trim_start_matches('\\').to_string()),
            _ => {}
        }
        prev = t;
    }
    DpiHeader { c_name, pure_fn }
}

/// Offset of the `import` keyword of the declaration: a whole word followed by `"`.
fn import_keyword(text: &str) -> usize {
    let b = text.as_bytes();
    text.match_indices("import")
        .map(|(i, _)| i)
        .find(|&i| {
            let before = i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_');
            before && text[i + 6..].trim_start().starts_with('"')
        })
        .unwrap_or(0)
}

/// The C class of a DPI argument or return of slang type `t` (LRM H.7; Verilator's
/// `AstBasicDType::isDpiBitVec/isDpiLogicVec`, `V3AstNodeDType.h:529-541`).
pub(crate) fn dpi_class(t: &sv_lang::Type<'_>) -> DpiC {
    use sv_lang::{PredefinedIntegerKind as K, ScalarKind};
    let t = t.canonical();
    if crate::types::is_open_array(&t) {
        return DpiC::Open;
    }
    if t.is_void() {
        return DpiC::Void;
    }
    if t.is_floating() {
        return if t.bit_width() == 32 {
            DpiC::ShortReal
        } else {
            DpiC::Real
        };
    }
    if t.is_string() {
        return DpiC::Str;
    }
    if t.is_chandle() {
        return DpiC::Chandle;
    }
    if t.is_enum() {
        return t.enum_base().map_or(DpiC::Other, |b| dpi_class(&b));
    }
    if !t.is_integral() {
        return DpiC::Other;
    }
    let int = |bits: u8| DpiC::Int {
        bits,
        unsigned: !t.is_signed(),
    };
    if t.is_predefined_integer() {
        return match t.predefined_integer_kind() {
            K::Byte => int(8),
            K::ShortInt => int(16),
            K::Int => int(32),
            K::LongInt => int(64),
            _ => DpiC::LogicVec,
        };
    }
    if t.is_scalar() {
        return match t.scalar_kind() {
            ScalarKind::Bit => DpiC::Bit,
            _ => DpiC::Logic,
        };
    }
    if t.is_four_state() {
        DpiC::LogicVec
    } else {
        DpiC::BitVec
    }
}

impl<'d> P1<'d> {
    /// The declaration text of DPI import `m`.
    fn dpi_decl_text(&self, m: &SSym<'d>) -> Option<String> {
        for t in &self.trees {
            let Some(mut n) = m.syntax(t) else { continue };
            loop {
                if n.first_token().is_some_and(|t| t.text() == "import") {
                    return Some(n.text());
                }
                n = n.parent()?;
            }
        }
        None
    }

    /// The definition and function of module-level subroutine `sub`, which may live in an
    /// instance other than the one that represents its definition (instances of one definition
    /// share a single `DefInfo`, built from the first).
    fn export_home(&self, sub: &SSym<'_>) -> Option<(carc_ir::DefId, carc_ir::FuncId)> {
        if let Some((di, f)) = self
            .infos
            .iter()
            .enumerate()
            .find_map(|(di, i)| i.funcs.get(&sub.id()).map(|&f| (di, f)))
        {
            return Some((carc_ir::id(di), f));
        }
        let path = sub.hierarchical_path();
        let (mut ipath, name) = path.rsplit_once('.')?;
        // The subroutine may sit in generate blocks of the instance (`top.u.gen_x.f`, OpenTitan
        // ibex_if_stage): the instance is the nearest enclosing path that names one.
        let k = loop {
            if let Some(k) = self
                .inst_syms
                .iter()
                .position(|s| s.hierarchical_path() == ipath)
            {
                break k;
            }
            ipath = ipath.rsplit_once('.')?.0;
        };
        let di = self.out.insts[carc_ir::id::<carc_ir::InstId>(k)].def;
        let info = &self.infos[di.index()];
        let f = info.func_syms.iter().position(|s| s.name() == name)?;
        Some((di, carc_ir::id(f)))
    }

    /// Record every `export "DPI-C"` directive in `Design::exports`.
    pub(super) fn collect_dpi_exports(&mut self) {
        let mut done = std::collections::HashSet::new();
        for ex in self.design.dpi_exports() {
            let sub = ex.subroutine();
            // slang also lists exports of generate branches that are not instantiated (OpenTitan
            // ibex_if_stage `gen_prefetch_buffer` with ICache=1); they do not exist in the design.
            if in_uninstantiated_block(sub) {
                continue;
            }
            let c_name = ex.c_identifier();
            let home = if let Some(&(pid, f)) = self.pkgs.funcs.get(&sub.id()) {
                Some((Some(pid), None, f))
            } else {
                self.export_home(&sub).map(|(di, f)| (None, Some(di), f))
            };
            let Some((pkg, def, func)) = home else {
                self.note(format!(
                    "Unsupported in carcilator: DPI export '{c_name}' of '{}' (not found in a representative instance)",
                    sub.name()
                ));
                continue;
            };
            let e = Self::export_entry(&c_name, &sub, pkg, def, func);
            self.out.exports.push(e);
            done.insert(sub.id());
        }
        self.collect_slang_dropped_exports(&done);
    }

    /// The `DpiExport` of `sub` under C name `c_name`.
    fn export_entry(
        c_name: &str,
        sub: &SSym<'_>,
        pkg: Option<carc_ir::PkgId>,
        def: Option<carc_ir::DefId>,
        func: carc_ir::FuncId,
    ) -> DpiExport {
        let mut arg_c = Vec::new();
        let mut arg_names = Vec::new();
        let mut dirs = Vec::new();
        let mut arg_w = Vec::new();
        for a in sub.subroutine_arguments() {
            let Some(t) = a.declared_type().or_else(|| a.value_type()) else {
                continue;
            };
            arg_c.push(dpi_class(&t));
            arg_names.push(carc_ir::Symbol::new(a.name()));
            arg_w.push(t.bit_width() as u32);
            dirs.push(match a.formal_argument_direction() {
                sv_lang::ArgumentDirection::In => ArgDir::Input,
                sv_lang::ArgumentDirection::Out => ArgDir::Output,
                sv_lang::ArgumentDirection::InOut => ArgDir::Inout,
                sv_lang::ArgumentDirection::Ref => ArgDir::Ref,
            });
        }
        let ret_c = sub
            .subroutine_return_type()
            .map_or(DpiC::Void, |t| dpi_class(&t));
        DpiExport {
            c_name: carc_ir::Symbol::new(c_name),
            pkg,
            def,
            func,
            arg_c,
            ret_c,
            arg_names,
            dirs,
            arg_w,
        }
    }

    /// Slang drops an export whose return type is a packed vector (not valid per the LRM) from
    /// `Design::dpi_exports`, but Verilator accepts it. Find those directives in the source text
    /// of the module that declares the function.
    fn collect_slang_dropped_exports(
        &mut self,
        done: &std::collections::HashSet<sv_lang::SymbolId>,
    ) {
        let mut found = Vec::new();
        for (di, info) in self.infos.iter().enumerate() {
            let mut text: Option<String> = None;
            for (fi, m) in info.func_syms.iter().enumerate() {
                if done.contains(&m.id()) || m.subroutine_flags().contains(MethodFlags::DPI_IMPORT)
                {
                    continue;
                }
                let txt = text.get_or_insert_with(|| self.module_text(m));
                if let Some(c) = export_c_name(txt, m.name()) {
                    found.push((di, fi, *m, c));
                }
            }
        }
        for (di, fi, m, c) in found {
            let e = Self::export_entry(&c, &m, None, Some(carc_ir::id(di)), carc_ir::id(fi));
            self.out.exports.push(e);
        }
    }

    /// The text of the module/interface/program declaration enclosing subroutine `m`.
    fn module_text(&self, m: &SSym<'d>) -> String {
        for t in &self.trees {
            let Some(mut n) = m.syntax(t) else { continue };
            let mut last = n.text();
            while let Some(p) = n.parent() {
                n = p;
                last = n.text();
                if n.first_token().is_some_and(|t| {
                    matches!(t.text(), "module" | "interface" | "program" | "macromodule")
                }) {
                    break;
                }
            }
            return last;
        }
        String::new()
    }

    /// Register `m` when it is a DPI import; its calls then lower to `Op::DpiCall`.
    pub(super) fn register_dpi_import(&mut self, m: &SSym<'d>) {
        if !m.subroutine_flags().contains(MethodFlags::DPI_IMPORT) {
            return;
        }
        let hdr = self
            .dpi_decl_text(m)
            .map(|t| parse_header(&t))
            .unwrap_or(DpiHeader {
                c_name: None,
                pure_fn: false,
            });
        let void = self.out.types.void();
        let ret = match m.subroutine_return_type() {
            None => void,
            Some(t) => {
                let four = self.mode.keep4(true);
                match lower_type(&mut self.out.types, &t, four, &self.classes.table) {
                    Ok(t) => t,
                    Err(e) => {
                        self.pkgs
                            .dpi_bad
                            .insert(m.id(), format!("return type of '{}': {e}", m.name()));
                        return;
                    }
                }
            }
        };
        let ret_c = match m.subroutine_return_type() {
            None => DpiC::Void,
            Some(t) => dpi_class(&t),
        };
        let mut args = Vec::new();
        let mut arg_c = Vec::new();
        let mut names = Vec::new();
        let mut dirs = Vec::new();
        for a in m.subroutine_arguments() {
            let Some(t) = a.declared_type().or_else(|| a.value_type()) else {
                continue;
            };
            let four = self.mode.keep4(true);
            arg_c.push(dpi_class(&t));
            names.push(carc_ir::Symbol::new(a.name()));
            match lower_type(&mut self.out.types, &t, four, &self.classes.table) {
                Ok(t) => args.push(t),
                Err(e) => {
                    self.pkgs
                        .dpi_bad
                        .insert(m.id(), format!("argument '{}': {e}", a.name()));
                    return;
                }
            }
            dirs.push(match a.formal_argument_direction() {
                sv_lang::ArgumentDirection::In => ArgDir::Input,
                sv_lang::ArgumentDirection::Out => ArgDir::Output,
                sv_lang::ArgumentDirection::InOut => ArgDir::Inout,
                sv_lang::ArgumentDirection::Ref => ArgDir::Ref,
            });
        }
        let name = hdr.c_name.unwrap_or_else(|| m.name().to_string());
        let mut imp = DpiImport::new(carc_ir::Symbol::new(&name), args, ret);
        imp.dirs = dirs;
        imp.arg_c = arg_c;
        imp.arg_names = names;
        imp.ret_c = ret_c;
        imp.pure_fn = hdr.pure_fn;
        imp.context = m.subroutine_flags().contains(MethodFlags::DPI_CONTEXT);
        imp.is_task = matches!(m.subroutine_kind(), Some(sv_lang::SubroutineKind::Task));
        let id: ImportId = self.out.imports.push(imp);
        self.pkgs.dpi.insert(m.id(), id);
    }
}

/// The C name of `export "DPI-C" [c_name =] function|task <name>;` in `text`, if present.
fn export_c_name(text: &str, name: &str) -> Option<String> {
    let spaced = text.replace('=', " = ").replace(';', " ; ");
    let toks: Vec<&str> = spaced.split_whitespace().collect();
    for (i, t) in toks.iter().enumerate() {
        if *t != "export" || toks.get(i + 1).map(|s| s.trim_matches('"')) != Some("DPI-C") {
            continue;
        }
        let mut j = i + 2;
        let mut c = None;
        if toks.get(j + 1) == Some(&"=") {
            c = Some(toks[j].trim_start_matches('\\').to_string());
            j += 2;
        }
        if matches!(toks.get(j), Some(&"function") | Some(&"task"))
            && toks.get(j + 1) == Some(&name)
        {
            return Some(c.unwrap_or_else(|| name.to_string()));
        }
    }
    None
}

/// `sym` is declared inside a generate block that was not instantiated.
fn in_uninstantiated_block(sym: SSym<'_>) -> bool {
    let mut p = sym.parent();
    while let Some(s) = p {
        if s.kind() == sv_lang_kinds::SymbolKind::GenerateBlock
            && s.generate_block_is_uninstantiated()
        {
            return true;
        }
        p = s.parent();
    }
    false
}

#[cfg(test)]
mod tests {
    use super::parse_header;

    #[test]
    fn leading_comment_is_not_a_c_name() {
        let h = parse_header(
            "\n  //=====\n  // Imports\n  import \"DPI-C\" function void f(input int i);",
        );
        assert_eq!(h.c_name, None);
    }

    #[test]
    fn comment_saying_imported_is_not_the_keyword() {
        // t_dpi_arg_*_unpack: the trivia holds `//====` lines after the word "imported".
        let h = parse_header(
            "\n  //=====\n  // Invoke all imported functions\n  //=====\n\n  import \"DPI-C\" context function void check_exports();",
        );
        assert_eq!(h.c_name, None);
        let h = parse_header("// imported = x\nimport \"DPI-C\" c_f = function int f();");
        assert_eq!(h.c_name.as_deref(), Some("c_f"));
    }

    #[test]
    fn c_name_and_qualifiers() {
        let h = parse_header("import \"DPI-C\" context c_f = function int f(input int a);");
        assert_eq!(h.c_name.as_deref(), Some("c_f"));
        assert!(!h.pure_fn);
        let h = parse_header("import \"DPI-C\" pure function int f(input int a);");
        assert_eq!(h.c_name, None);
        assert!(h.pure_fn);
        let h = parse_header("import \"DPI-C\" g=task t();");
        assert_eq!(h.c_name.as_deref(), Some("g"));
    }
}
