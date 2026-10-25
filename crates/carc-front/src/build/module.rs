// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Modules: which instance bodies become `MODULE`s (one per distinct parameterisation, the
//! way `V3Param` dedupes and names them), their ports, parameters, cells and pins.

use std::collections::HashMap;

use carc_ast::{NodeId, NodeKind, VDirection, VTimescale, VVarType};
use carc_util::FileLineId;
use sv_lang::{ArgumentDirection, ParameterAssignment, Symbol};
use sv_lang_kinds::{ExpressionKind, SymbolKind};

use super::{Builder, sha512};

/// A parameter override that differs from the default.
#[derive(Clone, Debug)]
pub(crate) struct Override {
    pub(crate) name: String,
    /// `Number::ascii()` of the value (carries width and signedness; the dedupe key).
    pub(crate) ascii: String,
    /// The decimal text when the value is a plain 32-bit two-state number.
    pub(crate) decimal: Option<String>,
}

type Key = (String, Vec<(String, String)>);

/// One module to emit.
pub(crate) struct ModPlan<'d> {
    pub(crate) inst: Symbol<'d>,
    pub(crate) overrides: Vec<Override>,
    pub(crate) node: NodeId,
    pub(crate) level: i32,
    pub(crate) order: usize,
    /// VAR of each port/parameter/signal, by name (used to resolve cell pins).
    pub(crate) vars: HashMap<String, NodeId>,
}

/// All modules plus the instantiation edges between them.
pub(crate) struct Plans<'d> {
    pub(crate) list: Vec<ModPlan<'d>>,
    map: HashMap<Key, usize>,
    edges: Vec<(usize, usize)>,
    /// `V3Param::paramSmallName` state: per definition, letter use counts and the names
    /// handed out so far.
    letters: HashMap<String, HashMap<char, u32>>,
    smallnames: HashMap<(String, String), String>,
}

/// An integer literal's value, for comparing an override against its default expression.
fn parse_simple_int(text: &str) -> Option<i128> {
    let t: String = text.chars().filter(|c| *c != '_').collect();
    t.parse::<i128>().ok()
}

impl<'a, 'd> Builder<'a, 'd> {
    /// The non-local parameters of an instance body, in declaration order.
    fn port_params(&self, inst: Symbol<'d>) -> Vec<Symbol<'d>> {
        match inst.instance_body() {
            Some(body) => body
                .members()
                .filter(|m| m.kind() == SymbolKind::Parameter && !m.parameter_is_local_param())
                .collect(),
            None => Vec::new(),
        }
    }

    /// Whether the override applied to `p` is just its default value.
    fn is_default_value(&self, p: Symbol<'d>) -> bool {
        let value = p
            .constant_value()
            .and_then(|c| c.as_integer().and_then(|i| i.as_i64()))
            .map(i128::from);
        for tree in &self.trees {
            if let Some(node) = p.parameter_default_syntax(tree) {
                return match (parse_simple_int(node.text().trim()), value) {
                    (Some(d), Some(v)) => d == v,
                    _ => false,
                };
            }
        }
        false
    }

    /// The effective overrides of `inst` (default-valued ones dropped).
    fn overrides_of(&mut self, inst: Symbol<'d>) -> Vec<Override> {
        let mut out = Vec::new();
        for p in self.port_params(inst) {
            if p.parameter_assignment() == ParameterAssignment::None || self.is_default_value(p) {
                continue;
            }
            let Some(cv) = p.constant_value() else {
                continue;
            };
            let Some(sv) = cv.as_integer() else {
                let fl = FileLineId::NONE;
                self.unsupported(fl, "non-integer parameter override");
                continue;
            };
            let num = Self::svint_to_number(sv);
            let decimal = if num.width() == 32 && !num.is_four_state() {
                Some(num.ascii_with(false, false))
            } else {
                None
            };
            out.push(Override {
                name: p.name().to_string(),
                ascii: num.ascii(),
                decimal,
            });
        }
        out
    }

    fn def_name(inst: Symbol<'d>) -> String {
        inst.instance_definition()
            .map(|d| d.name().to_string())
            .unwrap_or_else(|| inst.name().to_string())
    }

    /// `V3Param::paramSmallName`: a short per-definition name for a parameter.
    fn small_name(plans: &mut Plans<'d>, def: &str, param: &str) -> String {
        if let Some(s) = plans.smallnames.get(&(def.to_string(), param.to_string())) {
            return s.clone();
        }
        let first = param.chars().next().map(|c| c.to_ascii_uppercase());
        let ch = match first {
            Some(c) if c.is_ascii_uppercase() => c,
            _ => 'Z',
        };
        let counts = plans.letters.entry(def.to_string()).or_default();
        let slot = counts.entry(ch).or_insert(0);
        let mut index = *slot;
        *slot += 1;
        let mut s = String::from(ch);
        while index > 0 {
            s.push((b'A' + (index % 25) as u8) as char);
            index /= 26;
        }
        plans
            .smallnames
            .insert((def.to_string(), param.to_string()), s.clone());
        s
    }

    /// `V3Param::moduleNameFor`'s digest: the shortest unused prefix (8+ hex digits) of the
    /// SHA-512 of `text`.
    fn digest_suffix(&mut self, long_name: bool, text: &str) -> String {
        let memo_key = (long_name, text.to_string());
        if let Some(s) = self.suffix_memo.get(&memo_key) {
            return s.clone();
        }
        let hex = sha512::digest_hex(text.as_bytes());
        let set = if long_name {
            &mut self.long_suffixes
        } else {
            &mut self.value_suffixes
        };
        let mut digits = 8;
        loop {
            let prefix = &hex[..digits];
            if set.insert(prefix.to_string()) {
                let s = prefix.to_string();
                self.suffix_memo.insert(memo_key, s.clone());
                return s;
            }
            digits += 1;
        }
    }

    fn module_name(&mut self, plans: &mut Plans<'d>, def: &str, ovs: &[Override]) -> String {
        if ovs.is_empty() {
            return def.to_string();
        }
        let mut longname = format!("{def}_");
        for o in ovs {
            let small = Self::small_name(plans, def, &o.name);
            let val = match &o.decimal {
                Some(d) => d.clone(),
                None => format!("z{}", self.digest_suffix(false, &o.ascii)),
            };
            longname.push('_');
            longname.push_str(&small);
            longname.push_str(&val);
        }
        if longname.len() > 30 {
            format!("{def}__pi{}", self.digest_suffix(true, &longname))
        } else {
            longname
        }
    }

    /// The plan index of the module `inst` instantiates, creating it (and, recursively, its
    /// children's) on first sight.
    fn plan_instance(&mut self, plans: &mut Plans<'d>, inst: Symbol<'d>) -> usize {
        let def = Self::def_name(inst);
        let ovs = self.overrides_of(inst);
        let key: Key = (
            def.clone(),
            ovs.iter()
                .map(|o| (o.name.clone(), o.ascii.clone()))
                .collect(),
        );
        if let Some(&i) = plans.map.get(&key) {
            return i;
        }
        let name = self.module_name(plans, &def, &ovs);
        let node = self.ast.new_node(NodeKind::Module, FileLineId::NONE);
        {
            let d = self.ast.module_data_mut(node);
            d.name = name;
            d.orig_name = def;
            d.libname = "work".into();
            d.timeunit = VTimescale::TS_1PS;
            d.depth = 2;
        }
        let idx = plans.list.len();
        plans.list.push(ModPlan {
            inst,
            overrides: ovs,
            node,
            level: 1,
            order: idx,
            vars: HashMap::new(),
        });
        plans.map.insert(key, idx);
        if let Some(body) = inst.instance_body() {
            let kids: Vec<Symbol<'d>> = body
                .members()
                .filter(|m| m.kind() == SymbolKind::Instance)
                .collect();
            for child in kids {
                let ci = self.plan_instance(plans, child);
                plans.edges.push((idx, ci));
            }
        }
        idx
    }

    /// The plan index of an already planned instance.
    fn plan_of(&mut self, plans: &mut Plans<'d>, inst: Symbol<'d>) -> usize {
        let def = Self::def_name(inst);
        let ovs = self.overrides_of(inst);
        let key: Key = (
            def,
            ovs.iter()
                .map(|o| (o.name.clone(), o.ascii.clone()))
                .collect(),
        );
        plans.map[&key]
    }

    /// Plan, build and link every module under `netlist`.
    pub(crate) fn build_modules(&mut self, netlist: NodeId) {
        let mut plans = Plans {
            list: Vec::new(),
            map: HashMap::new(),
            edges: Vec::new(),
            letters: HashMap::new(),
            smallnames: HashMap::new(),
        };
        let tops: Vec<Symbol<'d>> = self.design.top_instances().collect();
        for t in tops {
            self.plan_instance(&mut plans, t);
        }
        // Level = longest instantiation chain from a top.
        let mut changed = true;
        while changed {
            changed = false;
            for &(p, c) in &plans.edges {
                let want = plans.list[p].level + 1;
                if plans.list[c].level < want {
                    plans.list[c].level = want;
                    changed = true;
                }
            }
        }
        // A definition that has both a plain and a specialised module is a template.
        let mut templates = Vec::new();
        for (i, a) in plans.list.iter().enumerate() {
            if !a.overrides.is_empty() {
                continue;
            }
            let def = Self::def_name(a.inst);
            let specialised = plans
                .list
                .iter()
                .any(|b| !b.overrides.is_empty() && Self::def_name(b.inst) == def);
            if specialised {
                templates.push(i);
            }
        }
        for i in templates {
            self.ast
                .module_data_mut(plans.list[i].node)
                .parameterized_template = true;
        }
        for p in &plans.list {
            self.ast.module_data_mut(p.node).level = p.level;
        }
        // Children first, so a cell's pins can find the port VARs of its module.
        let mut build_order: Vec<usize> = (0..plans.list.len()).collect();
        build_order.sort_by_key(|&i| std::cmp::Reverse(plans.list[i].level));
        for i in build_order {
            self.build_body(&mut plans, i);
        }
        // Netlist order: level, then (packages, plain modules, specialisations).
        let pkgs = self.make_packages();
        {
            // AstNetlist::dollarUnitPkgp / constPoolPkgp (not printed in the dump).
            let d = self.ast.netlist_data_mut(netlist);
            d.dollar_unit_pkgp = Some(pkgs[0]);
            d.const_pool_pkgp = Some(pkgs[1]);
        }
        let mut entries: Vec<(i32, u8, usize, NodeId)> = plans
            .list
            .iter()
            .map(|p| {
                let class = if p.overrides.is_empty() { 1 } else { 2 };
                (p.level, class, p.order, p.node)
            })
            .collect();
        for (k, n) in pkgs.into_iter().enumerate() {
            entries.push((2, 0, k, n));
        }
        entries.sort_by_key(|&(l, c, o, _)| (l, c, o));
        for (_, _, _, n) in entries {
            self.ast.add_op1p(netlist, n);
        }
    }

    /// `__024unit` and `__Vconstpool`.
    fn make_packages(&mut self) -> Vec<NodeId> {
        let mut out = Vec::new();
        for name in ["__024unit", "__Vconstpool"] {
            let p = self.ast.new_node(NodeKind::Package, FileLineId::NONE);
            let d = self.ast.package_data_mut(p);
            d.name = name.into();
            d.libname = "work".into();
            d.in_library = true;
            d.timeunit = VTimescale::TS_1PS;
            d.level = 2;
            d.depth = 3;
            out.push(p);
        }
        out
    }

    /// Fill the `MODULE` of plan `i`.
    fn build_body(&mut self, plans: &mut Plans<'d>, i: usize) {
        let inst = plans.list[i].inst;
        let modn = plans.list[i].node;
        let Some(body) = inst.instance_body() else {
            return;
        };
        self.vars.clear();
        let mut dirs: HashMap<String, VDirection> = HashMap::new();
        for m in body.members() {
            if m.kind() == SymbolKind::Port {
                let d = match m.port_direction() {
                    ArgumentDirection::In => VDirection::INPUT,
                    ArgumentDirection::Out => VDirection::OUTPUT,
                    ArgumentDirection::InOut => VDirection::INOUT,
                    ArgumentDirection::Ref => VDirection::REF,
                };
                dirs.insert(m.name().to_string(), d);
            }
        }
        for m in body.members() {
            match m.kind() {
                SymbolKind::Port
                | SymbolKind::EmptyMember
                | SymbolKind::Attribute
                | SymbolKind::TransparentMember
                | SymbolKind::TypeAlias => {}
                SymbolKind::Parameter => self.build_parameter(modn, m),
                SymbolKind::Net | SymbolKind::Variable => {
                    let dir = dirs.get(m.name()).copied();
                    self.build_signal(modn, m, dir);
                }
                SymbolKind::Instance => self.build_cell(plans, modn, m),
                SymbolKind::ContinuousAssign => {
                    if let Some(n) = self.build_cont_assign(m) {
                        self.ast.add_op1p(modn, n);
                    }
                }
                SymbolKind::ProceduralBlock => {
                    if let Some(n) = self.build_procedural_block(m) {
                        self.ast.add_op1p(modn, n);
                    }
                }
                other => {
                    let fl = FileLineId::NONE;
                    self.unsupported(fl, &format!("{other:?}"));
                }
            }
        }
        plans.list[i].vars = std::mem::take(&mut self.vars);
    }

    /// `VAR name GPARAM` with its `CONST` initial value in op3.
    fn build_parameter(&mut self, modn: NodeId, m: Symbol<'d>) {
        let fl = FileLineId::NONE;
        let Some(ty) = m.declared_type() else {
            self.unsupported(fl, "parameter without a type");
            return;
        };
        let Some(dt) = self.dtype_of(fl, ty) else {
            return;
        };
        let v = self.ast.new_node(NodeKind::Var, fl);
        {
            let d = self.ast.var_data_mut(v);
            d.name = m.name().to_string();
            d.orig_name = m.name().to_string();
            d.var_type = if m.parameter_is_local_param() {
                VVarType::LPARAM
            } else {
                VVarType::GPARAM
            };
            d.is_const = true;
        }
        self.ast.set_dtype(v, Some(dt));
        if let Some(sv) = m.constant_value().as_ref().and_then(|c| c.as_integer()) {
            let c = self.ast.new_node(NodeKind::Const, fl);
            self.ast.const_data_mut(c).num = Self::svint_to_number(sv);
            self.ast.set_dtype(c, Some(dt));
            self.ast.add_op3p(v, c);
        } else {
            self.unsupported(fl, "non-integer parameter value");
        }
        self.vars.insert(m.name().to_string(), v);
        self.ast.add_op1p(modn, v);
    }

    /// A net/variable, port or internal, plus the continuous assignment of a net initializer.
    fn build_signal(&mut self, modn: NodeId, m: Symbol<'d>, dir: Option<VDirection>) {
        let fl = FileLineId::NONE;
        let Some(ty) = m.declared_type() else {
            self.unsupported(fl, "signal without a type");
            return;
        };
        let Some(dt) = self.dtype_of(fl, ty) else {
            return;
        };
        let is_net = m.kind() == SymbolKind::Net;
        let v = self.ast.new_node(NodeKind::Var, fl);
        {
            let d = self.ast.var_data_mut(v);
            d.name = m.name().to_string();
            d.orig_name = m.name().to_string();
            d.var_type = if dir.is_some() {
                VVarType::PORT
            } else if is_net {
                VVarType::WIRE
            } else {
                VVarType::VAR
            };
            if let Some(dir) = dir {
                d.direction = dir;
                d.decl_direction = dir;
                d.primary_io = true;
            }
        }
        self.ast.set_dtype(v, Some(dt));
        self.vars.insert(m.name().to_string(), v);
        self.ast.add_op1p(modn, v);
        if let Some(init) = m.initializer() {
            if is_net {
                let lhs = self.var_ref(fl, v, m.name(), true);
                if let Some(rhs) = self.expr(init, false) {
                    let a = self.make_assign_w(fl, rhs, lhs);
                    self.ast.add_op1p(modn, a);
                }
            } else {
                let fl = self.fl(init.source_range());
                self.unsupported(fl, "variable initializer");
            }
        }
    }

    /// `CELL` with one `PIN` per port connection.
    fn build_cell(&mut self, plans: &mut Plans<'d>, modn: NodeId, inst: Symbol<'d>) {
        let fl = FileLineId::NONE;
        if inst.instance_body().is_none() {
            self.unsupported(fl, "instance without a body");
            return;
        }
        let ci = self.plan_of(plans, inst);
        let child = plans.list[ci].node;
        let child_name = self.ast.module_data(child).name.clone();
        let cell = self.ast.new_node(NodeKind::Cell, fl);
        {
            let d = self.ast.cell_data_mut(cell);
            d.name = inst.name().to_string();
            d.orig_name = inst.name().to_string();
            d.mod_name = child_name;
            d.modp = Some(child);
            d.array_idx = -1;
        }
        for (n, pc) in inst.instance_port_connections().enumerate() {
            let pname = pc.port().name().to_string();
            let Some(&mv) = plans.list[ci].vars.get(&pname) else {
                continue;
            };
            let pin = self.ast.new_node(NodeKind::Pin, fl);
            {
                let d = self.ast.pin_data_mut(pin);
                d.name = pname;
                d.mod_varp = Some(mv);
                d.pin_num = n as i32 + 1;
                d.sv_dot_name = true;
            }
            if let Some(e) = pc.expression() {
                let is_out = self.ast.var_data(mv).direction == VDirection::OUTPUT;
                let target = if e.kind() == ExpressionKind::Assignment {
                    e.operands().into_iter().next().unwrap_or(e)
                } else {
                    e
                };
                if let Some(x) = self.expr(target, is_out) {
                    self.ast.add_op1p(pin, x);
                }
            }
            self.ast.add_op1p(cell, pin);
        }
        self.ast.add_op1p(modn, cell);
    }
}
