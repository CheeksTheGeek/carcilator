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

/// The C class of a DPI argument or return of slang type `t` (LRM H.7; Verilator's
/// `AstBasicDType::isDpiBitVec/isDpiLogicVec`, `V3AstNodeDType.h:529-541`).
pub(crate) fn dpi_class(t: &sv_lang::Type<'_>) -> DpiC {
    use sv_lang::{PredefinedIntegerKind as K, ScalarKind};
    let t = t.canonical();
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
        let (ipath, name) = path.rsplit_once('.')?;
        let k = self
            .inst_syms
            .iter()
            .position(|s| s.hierarchical_path() == ipath)?;
        let di = self.out.insts[carc_ir::id::<carc_ir::InstId>(k)].def;
        let info = &self.infos[di.index()];
        let f = info.func_syms.iter().position(|s| s.name() == name)?;
        Some((di, carc_ir::id(f)))
    }

    /// Record every `export "DPI-C"` directive in `Design::exports`.
    pub(super) fn collect_dpi_exports(&mut self) {
        for ex in self.design.dpi_exports() {
            let sub = ex.subroutine();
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
            self.out.exports.push(DpiExport {
                c_name: carc_ir::Symbol::new(&c_name),
                pkg,
                def,
                func,
                arg_c,
                ret_c,
                arg_names,
                dirs,
                arg_w,
            });
        }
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
        imp.is_task = matches!(
            m.subroutine_kind(),
            Some(sv_lang::SubroutineKind::Task)
        );
        let id: ImportId = self.out.imports.push(imp);
        self.pkgs.dpi.insert(m.id(), id);
    }
}

#[cfg(test)]
mod tests {
    use super::parse_header;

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
