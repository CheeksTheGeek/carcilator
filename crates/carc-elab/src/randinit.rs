// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `--x-assign unique`: a literal with X bits is a variable holding a random value.
//!
//! `V3Unknown.cpp:330-385` replaces each four-state constant `K` of a module by a new variable
//! `__Vxrand___N` (`V3UniqueNames`, counted per module in source order) and reads
//! `ones(K) | (xmask(K) & __Vxrand___N)`. The variable is reset once with
//! `VL_SCOPED_RAND_RESET_ASSIGN_*` (always random, whatever `+verilator+rand+reset+` says), so a
//! given `'x` has one value for the whole run and the value depends only on the seed, the scope
//! and the variable's name. Classes keep the plain two-state replacement
//! (`m_allowXUnique = false`).

use crate::expr::Lower;
use carc_ir::{
    BinOp, BodyBuilder, Const, ConstBits, DefId, Design, Idx, InstId, Op, Place, SysFn, Type,
    TypeId, ValueId, Var, VarId, VarKind,
};
use carcilator_rt::rand::murmur64_hash;
use std::collections::HashMap;

/// The name of the `n`th unknown-literal variable of a module.
pub(crate) fn xrand_name(n: u32) -> String {
    format!("{XRAND_PREFIX}{n}")
}

/// Names of the variables [`Lower::xrand_const`] creates start with this.
pub const XRAND_PREFIX: &str = "__Vxrand___";

impl<'d> Lower<'_, '_, 'd, '_> {
    /// `K` (a constant with X/Z bits, type `ty`) under `--x-assign unique`: a read of a fresh
    /// random-valued variable, masked as `V3Unknown` does. `None` leaves `K` to the plain
    /// replacement (wildcards, four-state modes, tri-state literals, class code, code that has
    /// nowhere to put a helper variable).
    pub(crate) fn xrand_const(&mut self, ty: TypeId, c: &Const, wild: bool) -> Option<ValueId> {
        let Const::Bits(b) = c else { return None };
        let m = &self.cx.mode;
        if !m.x_unique || m.four_state || wild || b.unknown.iter().all(|u| *u == 0) {
            return None;
        }
        let has_z = b.value.iter().zip(&b.unknown).any(|(v, u)| v & u != 0);
        if has_z && m.nets4 {
            return None;
        }
        if !self.cx.samp.enabled || self.cx.in_class {
            return None;
        }
        let n = self.cx.samp.xrands;
        self.cx.samp.xrands += 1;
        let var = self.cx.samp.alloc(xrand_name(n), ty, None);
        let r = self.b.read(Place::Var(var), ty);
        let mut ones = ConstBits::zero(b.width);
        let mut xmask = ConstBits::zero(b.width);
        for i in 0..ones.value.len() {
            ones.value[i] = b.value[i] & !b.unknown[i];
            xmask.value[i] = b.unknown[i];
        }
        if ones.value.iter().all(|w| *w == 0) && xmask.value == full_mask(b.width) {
            return Some(r);
        }
        let k1 = self.b.konst(ty, Const::Bits(ones));
        let km = self.b.konst(ty, Const::Bits(xmask));
        let masked = self.b.bin(BinOp::And, km, r);
        Some(self.b.bin(BinOp::Or, k1, masked))
    }
}

fn full_mask(w: u32) -> Vec<u64> {
    let mut v = vec![u64::MAX; w.div_ceil(64) as usize];
    if w % 64 != 0
        && let Some(l) = v.last_mut()
    {
        *l = (1u64 << (w % 64)) - 1;
    }
    v
}

/// What [`apply`] needs to know besides the design.
pub struct ResetSpec<'a> {
    /// The model's name (`top` under the regression driver, `""` for `--binary`): the first
    /// component of every scope name.
    pub root: &'a str,
    /// Give every ordinary variable a random reset value too (`--x-initial unique`); the value is
    /// 0, all ones or random as `+verilator+rand+reset+` says when the model runs. Off: only the
    /// `__Vxrand___N` variables of `--x-assign unique` are initialised.
    pub reset_vars: bool,
    /// Does the module called this keep its own Verilator scope (`/*verilator no_inline_module*/`)
    /// instead of being inlined into its parent's?
    pub no_inline: &'a dyn Fn(&str) -> bool,
}

/// Where an instance's variables live in Verilator's flattened model: the scope that holds them
/// (the instance path of the nearest enclosing `no_inline` module, `""` for the model itself) and
/// the dotted path from that scope to the instance.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
struct Home {
    scope: String,
    rel: String,
}

fn join(a: &str, b: &str) -> String {
    if b.is_empty() {
        a.to_string()
    } else if a.is_empty() {
        b.to_string()
    } else {
        format!("{a}.{b}")
    }
}

fn homes(d: &Design, spec: &ResetSpec<'_>) -> Vec<Option<Home>> {
    let mut out: Vec<Option<Home>> = vec![None; d.insts.len()];
    let mut stack: Vec<(InstId, String)> = Vec::new();
    for &t in &d.tops {
        stack.push((t, String::new()));
    }
    while let Some((i, parent_full)) = stack.pop() {
        let inst = &d.insts[i];
        let full = join(&parent_full, inst.name.as_str());
        let home = if (spec.no_inline)(d.defs[inst.def].name.as_str()) {
            Home {
                scope: full.clone(),
                rel: String::new(),
            }
        } else if let Some(p) = inst.parent.and_then(|p| out[p.index()].clone()) {
            Home {
                scope: p.scope,
                rel: join(&p.rel, inst.name.as_str()),
            }
        } else {
            Home {
                scope: String::new(),
                rel: inst.name.to_string(),
            }
        };
        out[i.index()] = Some(home);
        for &c in inst.children.iter().rev() {
            stack.push((c, full.clone()));
        }
    }
    out
}

/// Is `v` a variable that gets a reset value, and is it an `'x` variable (`assign`)?
fn reset_kind(
    d: &Design,
    def: &carc_ir::Definition,
    v: &Var,
    spec: &ResetSpec<'_>,
) -> Option<bool> {
    if v.init.is_some() || !matches!(v.kind, VarKind::Variable { .. }) {
        return None;
    }
    if v.name.as_str().starts_with(XRAND_PREFIX) {
        return Some(true);
    }
    let plain = matches!(d.types.get(v.ty), Type::Bits { .. });
    let info = d.types.bits_info(v.ty)?;
    (spec.reset_vars
        && plain
        && !def.four_state
        && !info.four_state
        && !v.name.as_str().starts_with("__V"))
    .then_some(false)
}

/// Give the variables that start at a random value their reset body (`Var::init`, run before any
/// process), with the scope and salt Verilator would use. Definitions shared by instances that
/// Verilator would place in different scopes are cloned so each copy holds its own constants.
pub fn apply(d: &mut Design, spec: &ResetSpec<'_>) {
    let any = d.defs.iter().any(|def| {
        def.vars
            .iter()
            .any(|v| reset_kind(d, def, v, spec).is_some())
    });
    if !any {
        return;
    }
    let homes = homes(d, spec);
    // Instances of one definition in different homes get their own copy of the definition.
    let mut seen: HashMap<(usize, Home), DefId> = HashMap::new();
    let mut first: HashMap<usize, Home> = HashMap::new();
    let mut work: Vec<(DefId, Home)> = Vec::new();
    for i in 0..d.insts.len() {
        let Some(h) = homes[i].clone() else { continue };
        let id = carc_ir::id::<InstId>(i);
        let def = d.insts[id].def;
        let key = (def.index(), h.clone());
        if let Some(&c) = seen.get(&key) {
            d.insts[id].def = c;
            continue;
        }
        if first.contains_key(&def.index()) {
            let copy = d.defs[def].clone();
            let nd = d.defs.push(copy);
            seen.insert(key, nd);
            d.insts[id].def = nd;
            work.push((nd, h));
        } else {
            first.insert(def.index(), h.clone());
            seen.insert(key, def);
            work.push((def, h));
        }
    }
    for (def, home) in work {
        let n = d.defs[def].vars.len();
        for vi in 0..n {
            let vid = carc_ir::id::<VarId>(vi);
            let v = d.defs[def].vars[vid].clone();
            let Some(assign) = reset_kind(d, &d.defs[def], &v, spec) else {
                continue;
            };
            let salt = murmur64_hash(&join(&home.rel, v.name.as_str()));
            let mut b = BodyBuilder::new(&mut d.types);
            let r = b.emit(
                v.ty,
                Op::SysCall(
                    SysFn::RandReset {
                        scope: join(spec.root, &home.scope),
                        salt,
                        assign,
                    },
                    Vec::new(),
                ),
            );
            b.ret(Some(r));
            let body = d.defs[def].bodies.push(b.finish());
            d.defs[def].vars[vid].init = Some(body);
        }
        inline_in_inits(&mut d.defs[def], &home, spec);
    }
}

/// Declaration initialisers run in variable order, and the `__Vxrand___N` variables come after
/// the declared ones, so an initialiser that reads one would see 0. In those bodies the read
/// becomes the reset call itself (the value is a function of seed, scope and name only).
fn inline_in_inits(def: &mut carc_ir::Definition, home: &Home, spec: &ResetSpec<'_>) {
    let xr: HashMap<usize, u64> = def
        .vars
        .iter_enumerated()
        .filter(|(_, v)| v.name.as_str().starts_with(XRAND_PREFIX))
        .map(|(i, v)| (i.index(), murmur64_hash(&join(&home.rel, v.name.as_str()))))
        .collect();
    if xr.is_empty() {
        return;
    }
    let inits: Vec<_> = def.vars.iter().filter_map(|v| v.init).collect();
    for b in inits {
        for vd in def.bodies[b].values.iter_mut() {
            if let Op::Read(Place::Var(v)) = &vd.op
                && let Some(&salt) = xr.get(&v.index())
            {
                vd.op = Op::SysCall(
                    SysFn::RandReset {
                        scope: join(spec.root, &home.scope),
                        salt,
                        assign: true,
                    },
                    Vec::new(),
                );
            }
        }
    }
}
