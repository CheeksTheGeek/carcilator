// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Definitions, instances and the per-definition worker (phases 1 to 3 of the crate docs).

use crate::class::{ClassSet, ClassTable, MethodCx, build_class, starts_with_super_new};
use crate::expr::{Cx, Lower};
use crate::loc::Locs;
use crate::types::svint_bits;
use crate::types::{Mode, const_of, lower_type, merge_types};
use crate::{ElabOptions, Msg};
use carc_ir::ConstBits;
use carc_ir::{
    ArgDir, Body, BodyBuilder, DefId, DefKind, Definition, Design, Func, FuncId, FuncKind,
    HierPath, Idx, Instance, Lifetime, NetKind, Op, Package, PkgId, Place, PortBinding, PortDir,
    ProcKind, Process, Resolution, Sensitivity, SrcLoc, Symbol, TimeUnit, TypeId, TypeTable, Var,
    VarAttrs, VarId, VarKind, WriteKind,
};
mod dpi_import;
mod specify1;
mod switch;
pub(crate) mod vpiexpr;
mod vpimeta;
use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap, HashSet};
use sv_lang::{Expression, Symbol as SSym, SymbolId};
use sv_lang_kinds::SymbolKind as YK;

/// An ordered item of a definition body that becomes a process.
#[derive(Clone, Copy)]
#[allow(clippy::enum_variant_names)]
pub(crate) enum Item<'d> {
    Cont(SSym<'d>),
    /// The resolution process of a net of a user nettype with a resolution function: entry
    /// `.0` of `DefInfo::user_res` (LRM 6.6.7).
    UserRes(usize),
    Proc(SSym<'d>),
    /// `wire w = expr;`
    NetInit(SSym<'d>, VarId),
    /// The event variable of clocking block `.0`, fired in the Observed region.
    ClockEvent(usize),
    /// Item `.1` of clocking block `.0`: the input sampling or output drive process.
    ClockItem(usize, usize),
    /// The drive process of output or inout item `.1` of clocking block `.0`.
    ClockDrive(usize, usize),
    /// The delay line of input item `.1` of clocking block `.0` with a positive input skew: it
    /// keeps the signal `skew` time units behind, which the clocking event then samples.
    ClockDelay(usize, usize),
    /// The continuous assignment of output formal `.2` of checker instance `.0` (connection
    /// `.1`) to its actual argument (`checker.rs`).
    CheckerOut(SSym<'d>, usize, SSym<'d>),
    /// A built-in gate instance (`prim.rs`).
    Gate(SSym<'d>, &'static str),
    /// Member `.1` of switch network `.0`: drives the member net with what the network gives it.
    SwNet(usize, usize),
    /// A combinational UDP instance: instance, primitive.
    Udp(SSym<'d>, SSym<'d>),
    /// State process of a sequential UDP: instance, primitive, state variable, first of the
    /// consecutive previous-input variables.
    UdpState(SSym<'d>, SSym<'d>, VarId, VarId),
    /// Output driver of a sequential UDP from its state variable.
    UdpOut(SSym<'d>, VarId),
    /// Scheduler of module path destination `.0` (`specify.rs`).
    PathSched(usize),
    /// The process that lands the scheduled updates of module path destination `.0`.
    PathLand(usize),
    /// System timing check `.0` (`specify.rs`).
    TimingCheck(usize),
    /// Delayed signal `.1` of timing check `.0`, driven as a copy of the original.
    TcCopy(usize, usize),
    /// The bits of a port left out of the select path destinations follow at once (`specify.rs`).
    PathPass(usize),
    /// Delayed signal `.0` of the negative-limit option (31.9): the delayed copy process.
    TcDelay(usize),
}

/// A clocking block of a definition (`clocking.rs`).
pub(crate) struct ClockInfo<'d> {
    pub sym: SSym<'d>,
    /// `event` variable: `@(cb)` and the `triggered` test of output drives.
    pub event: VarId,
    /// How many times the clocking event has occurred (counted before the event variable fires):
    /// when a cycle-delayed drive (`cb.v <= ##2 x`) matures.
    pub evno: VarId,
    pub items: Vec<ClockItemInfo<'d>>,
    pub default: bool,
    /// `global clocking` (`$global_clock`, the `*_gclk` functions).
    pub global: bool,
}

/// One clockvar of a clocking block.
pub(crate) struct ClockItemInfo<'d> {
    pub sym: SSym<'d>,
    pub dir: sv_lang::ArgumentDirection,
    /// Sampled value (input, inout) or the value being driven (output).
    pub var: VarId,
    /// Drive side of an `inout` clockvar (the sampled side is `var`).
    pub out_var: Option<VarId>,
    /// Flag set by a drive, cleared when the drive takes effect.
    pub driven: Option<VarId>,
    /// The delay line of an input with a positive skew (`Item::ClockDelay`).
    pub delayed: Option<VarId>,
}

pub(crate) struct ChildInfo<'d> {
    pub sym: SSym<'d>,
    pub def: usize,
}

/// An interface port of a definition: one alias variable per variable of the connected interface.
pub(crate) struct IfacePortInfo {
    /// Port name.
    pub name: String,
    /// `(alias variable, element key, member name in the interface definition)`; the element key
    /// is empty for a single interface and `[i][j]` for an element of an interface array.
    pub members: Vec<(VarId, String, String)>,
}

/// The elaborated instance tree, read-only for the workers.
pub(crate) struct InstTree {
    pub parent: Vec<Option<usize>>,
    pub children: Vec<Vec<usize>>,
    pub def: Vec<usize>,
    pub by_sym: HashMap<SymbolId, usize>,
    /// Instances by definition name, in elaboration order: the candidates a `virtual` interface
    /// handle of that interface can designate.
    pub by_defname: HashMap<String, Vec<usize>>,
    /// Each instance's own name (`u` for `sub u()`).
    pub name: Vec<String>,
}

impl InstTree {
    fn chain(&self, mut i: usize) -> Vec<usize> {
        let mut v = vec![i];
        while let Some(p) = self.parent[i] {
            v.push(p);
            i = p;
        }
        v
    }

    /// Path of instance `to` from its top (`HierRoot::Top`, tops numbered in order).
    pub(crate) fn abs_path(&self, to: usize) -> Option<HierPath> {
        let chain = self.chain(to);
        let root = *chain.last()?;
        let top = (0..root).filter(|&i| self.parent[i].is_none()).count() as u32;
        let mut steps = Vec::new();
        for w in chain.windows(2).rev() {
            steps.push(self.children[w[1]].iter().position(|x| *x == w[0])? as u32);
        }
        Some(HierPath {
            root: carc_ir::HierRoot::Top(top),
            steps,
        })
    }

    /// Path from instance `from` to instance `to`: up to the nearest common ancestor, then down.
    pub(crate) fn rel_path(&self, from: usize, to: usize) -> Option<HierPath> {
        let up = self.chain(from);
        let down = self.chain(to);
        // Separate top modules have no common ancestor: go by the top (`$root`-style).
        let Some((n, a)) = up.iter().enumerate().find(|(_, a)| down.contains(a)) else {
            return self.abs_path(to);
        };
        let at = down.iter().position(|x| x == a)?;
        let mut steps = Vec::new();
        for w in (0..at).rev() {
            let c = down[w];
            let par = self.parent[c]?;
            steps.push(self.children[par].iter().position(|x| *x == c)? as u32);
        }
        Some(HierPath {
            root: carc_ir::HierRoot::Up(n as u32),
            steps,
        })
    }
}

/// Everything phase 2 needs to know about a definition without looking at any other worker.
pub(crate) struct DefInfo<'d> {
    pub body: SSym<'d>,
    pub var_of: HashMap<SymbolId, VarId>,
    pub var_ty: Vec<TypeId>,
    /// Symbol per var (variables with a declaration initializer have it applied in phase 2).
    pub var_syms: Vec<Option<SSym<'d>>>,
    pub funcs: HashMap<SymbolId, FuncId>,
    pub func_syms: Vec<SSym<'d>>,
    pub children: Vec<ChildInfo<'d>>,
    pub ports: Vec<VarId>,
    pub port_by_name: HashMap<String, VarId>,
    pub items: Vec<Item<'d>>,
    /// First instance of this definition; hierarchical references resolve relative to it.
    pub rep_inst: usize,
    pub ifaces: Vec<IfacePortInfo>,
    /// Interface member symbol (in the representative's connected interface) to alias variable.
    pub iface_var_of: HashMap<SymbolId, VarId>,
    /// The definition's time unit as a power of ten of seconds (the IR default, 1ps, when the
    /// body has no `timescale`/`timeunit`).
    pub time_exp: i8,
    /// The definition's time precision as a power of ten of seconds (default 1ps like `time_exp`).
    pub time_prec: i8,
    /// Variable by its name with generate prefix.
    pub var_by_name: HashMap<String, VarId>,
    pub clocking: Vec<ClockInfo<'d>>,
    /// Clockvar symbol to `(clocking block, item)`.
    pub clk_item_of: HashMap<SymbolId, (usize, usize)>,
    /// Output port variable to its port-declaration initialiser (`output integer o = 5`).
    pub port_inits: HashMap<VarId, Expression<'d>>,
    /// Declared initial state of sequential UDPs (hidden state variable, value).
    pub udp_init: Vec<(VarId, ConstBits)>,
    /// Ports declared as nets of the default resolution (`output wire`, `inout tri`, an implicit
    /// `output x`): a connection of such an output to a net of the parent merges the two nets
    /// (IEEE 1800-2023 23.3.3.1, net collapsing).
    pub wire_ports: HashSet<VarId>,
    /// Event variables used as objects (`events.rs`), by symbol.
    pub ev_dyn: HashSet<SymbolId>,
    /// Dynamic event variable to its first object in the pool (`__Vevpool`).
    pub ev_base: HashMap<VarId, u32>,
    /// Objects handed out so far (object 0 is `null`).
    pub ev_next: u32,
    /// The pool of event objects, when the definition has dynamic events.
    pub ev_pool: Option<VarId>,
    /// Procedurally instantiated checker instance (17.3) to the variable holding the time (plus
    /// one) at which the instantiation was last reached.
    pub checker_reach: HashMap<SymbolId, VarId>,
    /// Procedurally instantiated checker instance to the clocking event of the always procedure
    /// that instantiates it (`$inferred_clock`).
    pub checker_clock: HashMap<SymbolId, sv_lang::TimingControl<'d>>,
    /// Checker free variables (`rand`, 17.7).
    pub free_vars: HashMap<VarId, crate::checker::FreeVar<'d>>,
    /// Nets of a user nettype with a resolution function: the net, the function and one hidden
    /// variable per driver. The resolution process calls the function on the drivers' values.
    pub user_res: Vec<(VarId, SSym<'d>, Vec<VarId>)>,
    /// Item index of a driver of such a net to the net's symbol and its hidden driver variable.
    pub user_drv: HashMap<usize, (SymbolId, VarId)>,
    /// `--vpi`: the assertion object (`VpiMeta::objs` index) of the statement at `(line, column)`,
    /// so the lowering of a concurrent assertion can report to the VPI layer (39.4).
    pub vpi_assert: HashMap<(u32, u32), u32>,
    /// Module path destination symbol to `(port variable, hidden variable, type)` (`specify.rs`).
    pub spec_split: HashMap<SymbolId, (VarId, VarId, TypeId)>,
    /// Bidirectional switch networks solved at run time (28.8): see [`SwGroup`].
    pub sw_groups: Vec<SwGroup<'d>>,
    /// Member net variable to the hidden variable its own drivers write.
    pub net_ext: HashMap<VarId, VarId>,
    /// Member net variable to `(group, member index)`.
    pub sw_member: HashMap<VarId, (usize, usize)>,
    /// Destinations a path names that cannot take a delay (reported once).
    pub spec_unsupported: HashSet<SymbolId>,
    /// Module path destinations with their scheduler state.
    pub pdests: Vec<crate::specify::SpecDest<'d>>,
    /// Ports with select path destinations: `(port, hidden variable, type, uncovered (lsb, width) runs)`.
    pub ppass: Vec<crate::specify::PassRuns>,
    /// Specparams that SDF `LABEL` can annotate (32.4.3), by symbol: the real variable that holds
    /// the current value; references to them are not folded to constants.
    pub sparams: HashMap<SymbolId, VarId>,
    pub sparam_list: Vec<crate::specify::Sparam>,
    /// System timing checks (`specify.rs`).
    pub tchecks: Vec<crate::specify::TcCheck<'d>>,
    /// Delayed reference/data signals of the negative-limit option (31.9), per signal.
    pub dlys: Vec<crate::specify::DlySig<'d>>,
    /// Setup/hold constraints between delayed signals (31.9.1).
    pub negc: Vec<crate::specify::NegCons>,
    /// Flag: the inconsistent-limits warning was issued.
    pub neg_warn: Option<VarId>,
    /// Input ports with a module input port delay: `(name, port variable, delayed copy, type)`.
    pub spec_in: Vec<(String, VarId, VarId, TypeId)>,
    /// Items whose concurrent assertion keeps the Preponed shadows: the whole-design check refused
    /// the static lowering in the instances of this definition (`svastatic`).
    pub sva_deny: Vec<usize>,
}

/// Package-scope variables and subroutines (packages and `$unit`), by slang symbol.
#[derive(Default)]
pub(crate) struct PkgTable {
    pub vars: HashMap<SymbolId, (PkgId, VarId, TypeId)>,
    /// Package variables whose type is not supported (a reference reports instead of silently
    /// becoming a local).
    pub bad: HashSet<SymbolId>,
    pub funcs: HashMap<SymbolId, (PkgId, FuncId)>,
    /// DPI-C import subroutines (`dpi_import.rs`).
    pub dpi: HashMap<SymbolId, carc_ir::ImportId>,
    /// DPI-C imports whose signature cannot be passed to C yet, with the reason.
    pub dpi_bad: HashMap<SymbolId, String>,
}

/// What phase 2 needs to lower one package.
struct PkgInfo<'d> {
    id: PkgId,
    /// Variables with their declaration (for the initialiser).
    vars: Vec<(VarId, SSym<'d>)>,
    funcs: Vec<SSym<'d>>,
}

/// Result of lowering one package.
struct PkgOut {
    pkg: Package,
    types: TypeTable,
    /// Per function: diagnostics and the package functions it calls. Reported only when the
    /// function is reachable from a definition (an unused package must not fail the run).
    func_msgs: Vec<FuncMsgs>,
    msgs: Vec<Msg>,
    names: BTreeMap<u32, String>,
    saw_z: bool,
}

/// Result of one worker.
struct DefOut {
    /// `--vpi`: property trees of the definition's assertions (`vpiassert.rs`), by assertion object.
    vpi_trees: Vec<(u32, vpiexpr::Frag)>,
    def: Definition,
    types: TypeTable,
    conns: Vec<Vec<PortBinding>>,
    msgs: Vec<Msg>,
    names: BTreeMap<u32, String>,
    saw_z: bool,
    /// Processes lowered with a Z literal (continuous assigns, net initialisers, gates, UDPs).
    z_lit: Vec<usize>,
    /// Variables a procedural assignment drives with Z, by path from the definition (`zset`).
    ptv: Vec<(Option<carc_ir::HierPath>, VarId)>,
    pkg_calls: Vec<(PkgId, FuncId)>,
    /// The static concurrent assertions of the definition: item and family processes.
    sva_sites: Vec<(usize, Vec<carc_ir::ProcId>, Option<VarId>)>,
}

pub(crate) fn time_exp(u: sv_lang::TimeUnit, magnitude: u8) -> i8 {
    use sv_lang::TimeUnit as T;
    let base: i8 = match u {
        T::Seconds => 0,
        T::Milliseconds => -3,
        T::Microseconds => -6,
        T::Nanoseconds => -9,
        T::Picoseconds => -12,
        T::Femtoseconds => -15,
        _ => -12,
    };
    base + match magnitude {
        10 => 1,
        100 => 2,
        _ => 0,
    }
}

fn net_kinds(k: sv_lang::NetKind) -> (NetKind, Resolution) {
    use sv_lang::NetKind as N;
    match k {
        N::WAnd => (NetKind::Wand, Resolution::Wand),
        N::TriAnd => (NetKind::Triand, Resolution::Wand),
        N::WOr => (NetKind::Wor, Resolution::Wor),
        N::TriOr => (NetKind::Trior, Resolution::Wor),
        N::Tri => (NetKind::Tri, Resolution::Wire),
        N::Tri0 => (NetKind::Tri0, Resolution::Tri0),
        N::Tri1 => (NetKind::Tri1, Resolution::Tri1),
        N::TriReg => (NetKind::Trireg, Resolution::Trireg),
        N::Supply0 => (NetKind::Supply0, Resolution::Tri0),
        N::Supply1 => (NetKind::Supply1, Resolution::Tri1),
        N::UWire => (NetKind::Uwire, Resolution::Wire),
        _ => (NetKind::Wire, Resolution::Wire),
    }
}

/// Members of `scope` with generate blocks and instance arrays flattened; the string is the
/// hierarchical prefix (`genblk1.`, `g[2].`).
pub(crate) fn flatten<'d>(scope: SSym<'d>, prefix: &str, out: &mut Vec<(SSym<'d>, String)>) {
    for m in scope.members() {
        match m.kind() {
            YK::GenerateBlock => {
                if !m.generate_block_is_uninstantiated() {
                    flatten(m, &format!("{prefix}{}.", m.name()), out);
                }
            }
            YK::GenerateBlockArray => {
                for e in m.generate_block_array_entries() {
                    if e.generate_block_is_uninstantiated() {
                        continue;
                    }
                    let idx = e
                        .generate_block_array_index()
                        .and_then(|c| c.as_integer().and_then(|i| i.as_i64()))
                        .unwrap_or(0);
                    flatten(e, &format!("{prefix}{}[{idx}].", m.name()), out);
                }
            }
            YK::InstanceArray => {
                let mut tmp = Vec::new();
                flatten_array(m, prefix, &mut tmp);
                out.extend(tmp);
            }
            // A checker instance (IEEE 1800-2023 17.3) is a scope of the enclosing definition:
            // its variables, processes and assertions are one copy per instantiation.
            YK::CheckerInstance => {
                out.push((m, prefix.to_string()));
                flatten(m, &format!("{prefix}{}.", m.name()), out);
            }
            // The block itself is a member (block statics are promoted and its class types declared
            // from it), and so are the checker instances declared in it (the other members of such a
            // block are allocated when a process uses them).
            YK::StatementBlock => {
                out.push((m, prefix.to_string()));
                flatten_block_checkers(m, prefix, out);
            }
            _ => out.push((m, prefix.to_string())),
        }
    }
}

fn flatten_block_checkers<'d>(blk: SSym<'d>, prefix: &str, out: &mut Vec<(SSym<'d>, String)>) {
    for m in blk.members() {
        match m.kind() {
            YK::CheckerInstance => {
                out.push((m, prefix.to_string()));
                flatten(m, &format!("{prefix}{}.", m.name()), out);
            }
            YK::StatementBlock => flatten_block_checkers(m, prefix, out),
            _ => {}
        }
    }
}

/// The bodies of the interface instances connected to `body`'s interface ports, in port order.
fn iface_conn_bodies<'d>(body: SSym<'d>) -> Vec<Vec<SSym<'d>>> {
    body.members()
        .filter(|m| m.kind() == YK::InterfacePort)
        .map(|m| {
            m.interface_port_connection()
                .0
                .map(iface_targets)
                .unwrap_or_default()
                .into_iter()
                .filter_map(|(_, i)| i.instance_body())
                .collect()
        })
        .collect()
}

/// The interface instances behind a connection: the instance itself (key `""`) or the elements of
/// an array of instances (key `[i][j]`).
pub(crate) fn iface_targets<'d>(conn: SSym<'d>) -> Vec<(String, SSym<'d>)> {
    match conn.kind() {
        YK::Instance => vec![(String::new(), conn)],
        YK::InstanceArray => {
            let mut tmp = Vec::new();
            flatten_array(conn, "", &mut tmp);
            tmp.into_iter()
                .map(|(e, p)| {
                    let k = p.strip_prefix(conn.name()).unwrap_or(&p);
                    (k.strip_suffix('#').unwrap_or(k).to_string(), e)
                })
                .collect()
        }
        _ => Vec::new(),
    }
}

/// Two instances share a definition when slang says their bodies have the same type and their
/// interface ports are connected to interfaces of the same type (the port members, and so the
/// variable widths, come from the connected interface).
fn same_body<'d>(a: SSym<'d>, b: SSym<'d>) -> bool {
    a.instance_body_has_same_type(&b)
        && iface_conn_bodies(a)
            .into_iter()
            .zip(iface_conn_bodies(b))
            .all(|(x, y)| {
                x.len() == y.len()
                    && x.iter()
                        .zip(&y)
                        .all(|(x, y)| x.instance_body_has_same_type(y))
            })
}

/// The static local variables of a module- or package-level subroutine that must live outside
/// its frame: those with a declaration initialiser (run once, not per call) and, in an
/// `automatic` subroutine, every one declared `static` (the frame would not keep them).
pub(crate) fn static_locals<'d>(sub: SSym<'d>) -> Vec<SSym<'d>> {
    fn walk<'d>(scope: SSym<'d>, auto: bool, ret: &Option<SymbolId>, out: &mut Vec<SSym<'d>>) {
        for m in scope.members() {
            match m.kind() {
                YK::Variable
                    if Some(m.id()) != *ret
                        && m.variable_lifetime() == sv_lang::VariableLifetime::Static
                        && (auto || m.initializer().is_some()) =>
                {
                    out.push(m);
                }
                YK::StatementBlock => walk(m, auto, ret, out),
                _ => {}
            }
        }
    }
    let auto = sub.subroutine_default_lifetime() == Some(sv_lang::VariableLifetime::Automatic);
    let mut out = Vec::new();
    walk(
        sub,
        auto,
        &sub.subroutine_return_val_var().map(|r| r.id()),
        &mut out,
    );
    out
}

/// The name a hierarchical path gives `sym` below the instance body `body`: generate-block and
/// named-block names (and the subroutine's) then the symbol itself, `gen[1].outer.a`.
/// Unnamed blocks add nothing; `None` when a scope is not an ordinary one.
pub(crate) fn scope_key<'d>(sym: SSym<'d>, body: SSym<'d>) -> Option<String> {
    let mut parts = vec![sym.name().to_string()];
    let mut cur = sym.parent();
    while let Some(s) = cur {
        if s.id() == body.id() {
            parts.reverse();
            return Some(parts.join("."));
        }
        match s.kind() {
            YK::StatementBlock | YK::Subroutine | YK::ClockingBlock if !s.name().is_empty() => {
                parts.push(s.name().to_string());
            }
            // An unnamed block adds nothing to a path.
            YK::StatementBlock => {}
            YK::GenerateBlock => {
                let arr = s.parent().filter(|p| p.kind() == YK::GenerateBlockArray);
                match arr {
                    Some(a) => {
                        let idx = s
                            .generate_block_array_index()
                            .and_then(|c| c.as_integer().and_then(|i| i.as_i64()))
                            .unwrap_or(0);
                        parts.push(format!("{}[{idx}]", a.name()));
                        cur = a.parent();
                        continue;
                    }
                    None => parts.push(s.name().to_string()),
                }
            }
            _ => return None,
        }
        cur = s.parent();
    }
    None
}

/// Whether `v` is a static variable declared in a statement block or a subroutine's own scope:
/// the kind a hierarchical name can reach from outside its process.
fn is_block_static(v: SSym<'_>) -> bool {
    v.kind() == YK::Variable
        && v.variable_lifetime() == sv_lang::VariableLifetime::Static
        && v.parent()
            .is_some_and(|p| matches!(p.kind(), YK::StatementBlock | YK::Subroutine))
}

/// Static variables of statement blocks inside procedural blocks and subroutines that the
/// design names through a hierarchical reference (`t.outer.inner.b`), as (definition name,
/// [`scope_key`]). They live in the definition instead of a process frame (LRM 23.6, 6.21).
fn hier_block_vars(design: &sv_lang::Design) -> HashSet<(String, String)> {
    let mut out = HashSet::new();
    let mut stack: Vec<SSym<'_>> = design.top_instances().collect();
    let mut seen_nodes: HashSet<SymbolId> = HashSet::new();
    while let Some(inst) = stack.pop() {
        let Some(body) = inst.instance_body() else {
            continue;
        };
        let mut members = Vec::new();
        flatten(body, "", &mut members);
        let mut visit = |n: sv_lang::SemNode<'_>| {
            let mut st = vec![n];
            while let Some(n) = st.pop() {
                if let Some(e) = n.as_expression()
                    && e.kind() == sv_lang_kinds::ExpressionKind::HierarchicalValue
                    && let Some(t) = e.referenced_symbol()
                    && is_block_static(t)
                    && seen_nodes.insert(t.id())
                {
                    let mut c = t.parent();
                    while let Some(s) = c {
                        if s.kind() == YK::InstanceBody {
                            if let (Some(oi), Some(k)) =
                                (s.instance_body_parent_instance(), scope_key(t, s))
                            {
                                let dn = oi
                                    .instance_definition()
                                    .map(|d| d.name().to_string())
                                    .unwrap_or_else(|| oi.name().to_string());
                                out.insert((dn, k));
                            }
                            break;
                        }
                        c = s.parent();
                    }
                }
                st.extend(n.children());
            }
        };
        for (m, _) in &members {
            match m.kind() {
                YK::Variable | YK::Net => {
                    if let Some(i) = m.initializer() {
                        visit(i.as_sem_node());
                    }
                }
                YK::ContinuousAssign => {
                    if let Some(a) = m.continuous_assign_assignment() {
                        visit(a.as_sem_node());
                    }
                }
                YK::ProceduralBlock | YK::Subroutine => {
                    if let Some(b) = m.body() {
                        visit(b.as_sem_node());
                    }
                }
                YK::Instance => stack.push(*m),
                _ => {}
            }
        }
    }
    out
}

/// The statically-allocated variables declared in the statement blocks under `scope`.
fn block_statics<'d>(scope: SSym<'d>, ret: &Option<SymbolId>, out: &mut Vec<SSym<'d>>) {
    for m in scope.members() {
        match m.kind() {
            YK::StatementBlock => block_statics(m, ret, out),
            YK::Variable if is_block_static(m) && Some(m.id()) != *ret => out.push(m),
            _ => {}
        }
    }
}

/// A bidirectional switch whose conduction is decided at run time or that reduces strength
/// (28.8, 28.14): both terminals are whole nets of the body.
pub(crate) struct SwPrim<'d> {
    pub id: SymbolId,
    pub a: SSym<'d>,
    pub b: SSym<'d>,
    /// 0 always on, 1 on at control 1, 2 on at control 0.
    pub sense: u8,
    pub resistive: bool,
    pub ctl: Option<sv_lang::Expression<'d>>,
    /// A unidirectional device (`rnmos`...): terminal `a` is its input and `b` its output.
    pub directed: bool,
}

/// A bidirectional switch network: nets joined by `tran`-family switches (28.8). Each member keeps
/// a hidden variable for its own drivers (`DefInfo::net_ext`); one process per member computes
/// the member's value from every member's own signal and the switches' controls.
pub(crate) struct SwGroup<'d> {
    /// `(visible net variable, hidden driver variable, type, width, charge level)`; the charge
    /// level is that of a `trireg` (small 1, medium 2, large 4) and 0 for any other net.
    pub members: Vec<(VarId, VarId, TypeId, u32, u8)>,
    /// `(a, b, sense, resistive, control index)` over member indices.
    pub edges: Vec<(u8, u8, u8, bool, u8, bool)>,
    /// The distinct control expressions.
    pub ctls: Vec<sv_lang::Expression<'d>>,
}

/// The `tran`-family switches that [`net_alias_groups`] leaves alone and whose terminals are whole
/// nets.
fn switch_prims<'d>(
    members: &[(SSym<'d>, String)],
    trees: &[sv_lang::SyntaxTree],
    alias_ok: &HashSet<SymbolId>,
) -> Vec<SwPrim<'d>> {
    let mut out = Vec::new();
    for (m, _) in members {
        if m.kind() != YK::PrimitiveInstance || alias_ok.contains(&m.id()) {
            continue;
        }
        let kw = crate::prim::keyword(trees, *m).unwrap_or_default();
        let (sense, resistive, n) = match kw.as_str() {
            // a unidirectional resistive MOS device: input to output (28.14)
            "rnmos" | "rpmos" | "rcmos" => {
                let conns: Vec<_> = m
                    .primitive_instance_port_connections()
                    .map(|c| {
                        if c.kind() == sv_lang_kinds::ExpressionKind::Assignment {
                            c.operands().first().copied().unwrap_or(c)
                        } else {
                            c
                        }
                    })
                    .collect();
                let net = |e: &sv_lang::Expression<'d>| {
                    (e.kind() == sv_lang_kinds::ExpressionKind::NamedValue)
                        .then(|| e.referenced_symbol())
                        .flatten()
                        .filter(|s| s.kind() == YK::Net)
                };
                let want = if kw == "rcmos" { 4 } else { 3 };
                if conns.len() != want {
                    continue;
                }
                let (Some(o), Some(i)) = (net(&conns[0]), net(&conns[1])) else {
                    continue;
                };
                let ctls: Vec<(u8, sv_lang::Expression<'d>)> = match kw.as_str() {
                    "rnmos" => vec![(1, conns[2])],
                    "rpmos" => vec![(2, conns[2])],
                    _ => vec![(1, conns[2]), (2, conns[3])],
                };
                for (sense, c) in ctls {
                    out.push(SwPrim {
                        id: m.id(),
                        a: i,
                        b: o,
                        sense,
                        resistive: true,
                        ctl: Some(c),
                        directed: true,
                    });
                }
                continue;
            }
            "tran" => (0, false, 2),
            "rtran" => (0, true, 2),
            "tranif1" => (1, false, 3),
            "tranif0" => (2, false, 3),
            "rtranif1" => (1, true, 3),
            "rtranif0" => (2, true, 3),
            _ => continue,
        };
        let conns: Vec<_> = m
            .primitive_instance_port_connections()
            .map(|c| {
                if c.kind() == sv_lang_kinds::ExpressionKind::Assignment {
                    c.operands().first().copied().unwrap_or(c)
                } else {
                    c
                }
            })
            .collect();
        if conns.len() != n {
            continue;
        }
        let net = |e: &sv_lang::Expression<'d>| {
            (e.kind() == sv_lang_kinds::ExpressionKind::NamedValue)
                .then(|| e.referenced_symbol())
                .flatten()
                .filter(|s| s.kind() == YK::Net)
        };
        let (Some(a), Some(b)) = (net(&conns[0]), net(&conns[1])) else {
            continue;
        };
        out.push(SwPrim {
            id: m.id(),
            a,
            b,
            sense,
            resistive,
            ctl: conns.get(2).copied(),
            directed: false,
        });
    }
    out
}

/// The nets that `alias` declarations of a body join into one: net symbol -> group (the first
/// net named), and the alias declarations that were fully understood. Only whole nets of this
/// body qualify (no selects, no hierarchical names); the others stay unsupported.
///
/// A `tran` switch (28.8) between two whole nets, and a `tranif0`/`tranif1` whose control is a
/// constant that turns it on, join their nets the same way (an always-conducting bidirectional
/// connection is exactly an alias); one that a constant turns off joins nothing. A switch with a
/// run-time control, and the resistive `rtran*`, stay unsupported.
fn net_alias_groups<'d>(
    members: &[(SSym<'d>, String)],
    trees: &[sv_lang::SyntaxTree],
) -> (HashMap<SymbolId, SymbolId>, HashSet<SymbolId>) {
    let mut parent: HashMap<SymbolId, SymbolId> = HashMap::new();
    let mut ok = HashSet::new();
    fn find(p: &mut HashMap<SymbolId, SymbolId>, x: SymbolId) -> SymbolId {
        let mut r = x.clone();
        while let Some(n) = p.get(&r) {
            if *n == r {
                break;
            }
            r = n.clone();
        }
        r
    }
    for (m, _) in members {
        let tran_conns: Option<Vec<sv_lang::Expression<'d>>> = if m.kind() == YK::PrimitiveInstance
        {
            let kw = crate::prim::keyword(trees, *m).unwrap_or_default();
            // an inout terminal arrives as an assignment between the net and its port expression
            let conns: Vec<_> = m
                .primitive_instance_port_connections()
                .map(|c| {
                    if c.kind() == sv_lang_kinds::ExpressionKind::Assignment {
                        c.operands().first().copied().unwrap_or(c)
                    } else {
                        c
                    }
                })
                .collect();
            let on = |c: Option<&sv_lang::Expression<'d>>, want: u64| {
                c.and_then(|c| c.constant_value())
                    .and_then(|v| v.as_integer().cloned())
                    .filter(|v| !v.has_unknown())
                    .map(|v| (v.count_ones() != 0) == (want == 1))
            };
            match kw.as_str() {
                "tran" if conns.len() == 2 => Some(conns),
                "tranif1" | "tranif0" if conns.len() == 3 => {
                    match on(conns.get(2), u64::from(kw == "tranif1")) {
                        Some(true) => Some(conns[..2].to_vec()),
                        Some(false) => {
                            ok.insert(m.id());
                            continue;
                        }
                        None => continue,
                    }
                }
                _ => continue,
            }
        } else if m.kind() == YK::NetAlias {
            None
        } else {
            continue;
        };
        let refs: Vec<sv_lang::Expression<'d>> = match tran_conns {
            Some(c) => c,
            None => m.net_alias_net_references().collect(),
        };
        let nets: Vec<Option<SSym<'d>>> = refs
            .into_iter()
            .map(|e| {
                (e.kind() == sv_lang_kinds::ExpressionKind::NamedValue)
                    .then(|| e.referenced_symbol())
                    .flatten()
                    .filter(|s| s.kind() == YK::Net)
            })
            .collect();
        if nets.len() < 2 || nets.iter().any(|n| n.is_none()) {
            continue;
        }
        ok.insert(m.id());
        let ids: Vec<SymbolId> = nets.iter().flatten().map(|s| s.id()).collect();
        let first = find(&mut parent, ids[0].clone());
        parent.entry(first.clone()).or_insert_with(|| first.clone());
        for id in &ids[1..] {
            let r = find(&mut parent, id.clone());
            parent.entry(r.clone()).or_insert_with(|| r.clone());
            if r != first {
                parent.insert(r, first.clone());
            }
        }
    }
    let keys: Vec<SymbolId> = parent.keys().cloned().collect();
    let group = keys
        .into_iter()
        .map(|k| {
            let r = find(&mut parent, k.clone());
            (k, r)
        })
        .collect();
    (group, ok)
}

/// The instance (not an interface) that owns `sym`, when it is not `body` itself.
fn foreign_owner<'d>(sym: SSym<'d>, body: SSym<'d>) -> Option<SSym<'d>> {
    let mut cur = sym.parent();
    while let Some(s) = cur {
        if s.kind() == YK::InstanceBody {
            if s.id() == body.id() {
                return None;
            }
            let inst = s.instance_body_parent_instance()?;
            return (!inst.instance_is_interface()).then_some(inst);
        }
        cur = s.parent();
    }
    None
}

/// The instances from the top down to `inst`, each with its name relative to its parent instance
/// (generate-block names included: `gen[1].c`), the units of a route in the instance tree.
fn inst_chain<'d>(inst: SSym<'d>) -> Vec<(SymbolId, String)> {
    let mut chain = Vec::new();
    let mut cur = Some(inst);
    while let Some(i) = cur {
        let path = i.hierarchical_path();
        let parent = i.parent().and_then(|mut p| {
            loop {
                if p.kind() == YK::InstanceBody {
                    break p.instance_body_parent_instance();
                }
                p = p.parent()?;
            }
        });
        let rel = match &parent {
            Some(pi) => path
                .strip_prefix(&format!("{}.", pi.hierarchical_path()))
                .unwrap_or(&path)
                .to_string(),
            None => path.clone(),
        };
        chain.push((i.id(), rel));
        cur = parent;
    }
    chain.reverse();
    chain
}

/// The hierarchical references of one instance, each as the path from this instance to the
/// target instance (`^n/name/name`: up `n` levels, then down by name).
///
/// A definition is shared by instances whose bodies have the same type, but a hierarchical name
/// resolves per instance (`$root.t.x` from different depths, `wrap.v` into different parents), so
/// the shared body would bake in the first instance's route. Instances only share a definition
/// when this signature agrees (departure from the one-definition-per-body-type rule of slang).
fn hier_sig<'d>(inst: SSym<'d>, body: SSym<'d>) -> Vec<String> {
    let mut members = Vec::new();
    flatten(body, "", &mut members);
    let here = inst_chain(inst);
    let mut sig = Vec::new();
    let mut seen: HashSet<SymbolId> = HashSet::new();
    let mut gclk = false;
    let mut visit = |n: sv_lang::SemNode<'d>| {
        let mut stack = vec![n];
        while let Some(n) = stack.pop() {
            if let Some(e) = n.as_expression() {
                // `$global_clock` names the global clocking of the nearest enclosing instance that
                // declares one (14.14): the definition is per instance (rare, so not shared).
                if e.kind() == sv_lang_kinds::ExpressionKind::Call
                    && !gclk
                    && e.call_subroutine_name()
                        .is_some_and(|c| c == "$global_clock" || c.ends_with("_gclk"))
                {
                    gclk = true;
                    sig.push(format!("$global_clock@{}", inst.hierarchical_path()));
                }
                let target = match e.kind() {
                    sv_lang_kinds::ExpressionKind::Call => e.call_subroutine(),
                    sv_lang_kinds::ExpressionKind::NamedValue
                    | sv_lang_kinds::ExpressionKind::HierarchicalValue => e.referenced_symbol(),
                    _ => None,
                };
                if let Some(t) = target
                    && let Some(owner) = foreign_owner(t, body)
                    && seen.insert(t.id())
                {
                    let there = inst_chain(owner);
                    let common = here
                        .iter()
                        .zip(&there)
                        .take_while(|(a, b)| a.0 == b.0)
                        .count();
                    sig.push(format!(
                        "{}^{}/{}",
                        t.name(),
                        here.len() - common,
                        there[common..]
                            .iter()
                            .map(|x| x.1.as_str())
                            .collect::<Vec<_>>()
                            .join("/")
                    ));
                }
            }
            stack.extend(n.children());
        }
    };
    for (m, _) in &members {
        match m.kind() {
            YK::Variable | YK::Net => {
                if let Some(i) = m.initializer() {
                    visit(i.as_sem_node());
                }
            }
            YK::ContinuousAssign => {
                if let Some(a) = m.continuous_assign_assignment() {
                    visit(a.as_sem_node());
                }
            }
            YK::ProceduralBlock | YK::Subroutine => {
                if let Some(b) = m.body() {
                    visit(b.as_sem_node());
                }
            }
            _ => {}
        }
    }
    sig
}

fn flatten_array<'d>(arr: SSym<'d>, prefix: &str, out: &mut Vec<(SSym<'d>, String)>) {
    for (i, e) in arr.instance_array_elements().enumerate() {
        if e.kind() == YK::InstanceArray {
            flatten_array(e, &format!("{prefix}{}[{i}].", arr.name()), out);
        } else if e.kind() == YK::CheckerInstance {
            // An array of checker instances: each element is a scope of its own.
            let p = format!("{prefix}{}[{i}].", arr.name());
            out.push((e, format!("{prefix}{}[{i}]#", arr.name())));
            flatten(e, &p, out);
        } else {
            out.push((e, format!("{prefix}{}[{i}]#", arr.name())));
        }
    }
}

pub(crate) fn inst_name(sym: SSym<'_>, prefix: &str) -> String {
    match prefix.strip_suffix('#') {
        Some(p) => p.to_string(),
        None => format!("{prefix}{}", sym.name()),
    }
}

struct P1<'d> {
    design: &'d sv_lang::Design,
    /// Syntax trees, to read a net's keyword (BR-elab-2: no `Net::netType` accessor).
    trees: Vec<sv_lang::SyntaxTree>,
    out: Design,
    infos: Vec<DefInfo<'d>>,
    /// Definition name to `(representative body, def index)`.
    buckets: HashMap<String, Vec<(SSym<'d>, usize, Vec<String>)>>,
    msgs: Vec<Msg>,
    prec: i8,
    inst_syms: Vec<SSym<'d>>,
    mode: Mode,
    /// A `tri*` net or an `inout` port exists.
    tristate: bool,
    /// Nets (definition index, variable name) that are Z sources by declaration: `tri*`, `trireg`,
    /// `inout` ports, nets with a drive-strength initialiser.
    z_decl: Vec<(usize, String)>,
    /// Items (definition index, item index = process index) that are Z sources: gates and UDPs with
    /// Z outputs or pulls, items with a drive strength.
    z_items: Vec<(usize, usize)>,
    /// Clockvar sampling items of the definition being built, appended after the member loop so
    /// that they are the last-defined processes: the wake order (last-defined first) then runs the
    /// `#1step` sample of a clocking event before any user process woken by the same event (the
    /// sampled value is the Preponed one, 14.13 / 4.4.2.1).
    clock_late: Vec<Item<'d>>,
    /// Every net or `inout` port: the variables that may be four-state (`zset`).
    z_cand: std::collections::HashSet<(usize, String)>,
    /// Plain variables (`logic` ports and locals): four-state only when Z reaches them through a
    /// continuous assign or port connection (`zset`).
    z_var_cand: std::collections::HashSet<(usize, String)>,
    /// `inout` ports declared `tri0`/`tri1`: the pull their alias chain inherits.
    pull_ports: Vec<(DefId, carc_ir::VarId, carc_ir::Resolution)>,
    pkgs: PkgTable,
    pkg_infos: Vec<PkgInfo<'d>>,
    classes: ClassSet<'d>,
    /// Block-local statics named by a hierarchical reference somewhere ([`hier_block_vars`]).
    hier_block_vars: HashSet<(String, String)>,
    /// Typespec objects already built, by typedef symbol (`--vpi`).
    vpi_memo: HashMap<String, u32>,
    /// Interface port connections `(instance, port, interface instance symbol)` still to resolve.
    vpi_ifc_pending: Vec<(carc_ir::InstId, String, sv_lang::SymbolId)>,
    /// Does any source file call `$sdf_annotate`? (decided on first use, `specify1.rs`)
    sdf_used: Option<bool>,
}

impl<'d> P1<'d> {
    fn note(&mut self, text: String) {
        self.msgs.push(Msg {
            file: String::new(),
            line: 0,
            col: 0,
            text,
            diag: None,
        });
    }

    fn type_of(&mut self, sym: SSym<'d>, what: &str, keep4: bool) -> Option<TypeId> {
        let t = sym.declared_type().or_else(|| sym.value_type())?;
        let four = self.mode.keep4(keep4);
        self.classes.declare_type(&mut self.out, &t);
        match lower_type(&mut self.out.types, &t, four, &self.classes.table) {
            Ok(id) => Some(id),
            Err(m) => {
                self.note(format!(
                    "Unsupported in carcilator: {what} '{}': {m}",
                    sym.name()
                ));
                None
            }
        }
    }

    /// Instance (and, the first time its body type is seen, definition) for `sym`.
    fn visit(
        &mut self,
        sym: SSym<'d>,
        name: String,
        parent: Option<carc_ir::InstId>,
    ) -> Option<carc_ir::InstId> {
        let Some(body) = sym.instance_body() else {
            self.note(format!(
                "Unsupported in carcilator: instance '{}' without a body",
                sym.name()
            ));
            return None;
        };
        let defname = sym
            .instance_definition()
            .map(|d| d.name().to_string())
            .unwrap_or_else(|| sym.name().to_string());
        let mut sig = hier_sig(sym, body);
        // An instance whose static assertions the whole-design check refused gets a definition of
        // its own (the same body, lowered with the Preponed shadows for those assertions).
        let denied: Vec<usize> = self
            .mode
            .sva_deny
            .and_then(|m| m.get(&self.out.insts.len()))
            .cloned()
            .unwrap_or_default();
        if !denied.is_empty() {
            sig.push(format!("\u{1}svadeny{denied:?}"));
        }
        let found = self
            .buckets
            .get(&defname)
            .and_then(|v| {
                v.iter()
                    .find(|(b, _, bs)| *bs == sig && same_body(body, *b))
            })
            .map(|(_, i, _)| *i);
        let (di, is_new) = match found {
            Some(i) => (i, false),
            None => {
                let i = self.infos.len();
                let kind = if sym.instance_is_interface() {
                    DefKind::Interface
                } else if sym.instance_definition().and_then(|d| d.definition_kind())
                    == Some(sv_lang::DefinitionKind::Program)
                {
                    DefKind::Program
                } else {
                    DefKind::Module
                };
                self.buckets
                    .entry(defname.clone())
                    .or_default()
                    .push((body, i, sig));
                let mut def = Definition::new(&defname, kind);
                def.four_state = self.mode.four_state;
                self.out.defs.push(def);
                self.infos.push(DefInfo {
                    body,
                    var_of: HashMap::new(),
                    var_ty: Vec::new(),
                    var_syms: Vec::new(),
                    funcs: HashMap::new(),
                    func_syms: Vec::new(),
                    children: Vec::new(),
                    ports: Vec::new(),
                    port_by_name: HashMap::new(),
                    items: Vec::new(),
                    rep_inst: self.out.insts.len(),
                    ifaces: Vec::new(),
                    iface_var_of: HashMap::new(),
                    time_exp: TimeUnit::PS.0,
                    time_prec: TimeUnit::PS.0,
                    var_by_name: HashMap::new(),
                    clocking: Vec::new(),
                    clk_item_of: HashMap::new(),
                    port_inits: HashMap::new(),
                    udp_init: Vec::new(),
                    wire_ports: HashSet::new(),
                    ev_dyn: HashSet::new(),
                    ev_base: HashMap::new(),
                    ev_next: 1,
                    ev_pool: None,
                    checker_reach: HashMap::new(),
                    checker_clock: HashMap::new(),
                    free_vars: HashMap::new(),
                    user_res: Vec::new(),
                    user_drv: HashMap::new(),
                    vpi_assert: HashMap::new(),
                    spec_split: HashMap::new(),
                    sw_groups: Vec::new(),
                    net_ext: HashMap::new(),
                    sw_member: HashMap::new(),
                    spec_unsupported: HashSet::new(),
                    pdests: Vec::new(),
                    ppass: Vec::new(),
                    sparams: HashMap::new(),
                    sparam_list: Vec::new(),
                    tchecks: Vec::new(),
                    dlys: Vec::new(),
                    negc: Vec::new(),
                    neg_warn: None,
                    spec_in: Vec::new(),
                    sva_deny: denied.clone(),
                });
                (i, true)
            }
        };
        let iid = self.out.insts.push(Instance {
            name: Symbol::new(&name),
            def: carc_ir::id(di),
            parent,
            children: vec![],
            ports: vec![],
            loc: SrcLoc::NONE,
        });
        self.inst_syms.push(sym);
        let mut members = Vec::new();
        flatten(body, "", &mut members);
        if is_new {
            self.collect_def(di, body, &members);
        }
        for (m, prefix) in members {
            if m.kind() != YK::Instance {
                continue;
            }
            let nm = inst_name(m, &prefix);
            let child = self.visit(m, nm, Some(iid));
            if let Some(c) = child {
                if self.mode.vpi {
                    self.vpi_conns(m, c, body);
                }
                let ci = self.out.insts[c].def.index();
                self.out.insts[iid].children.push(c);
                if is_new {
                    self.infos[di].children.push(ChildInfo { sym: m, def: ci });
                }
            }
        }
        Some(iid)
    }

    /// Variables, functions and items of a new definition.
    /// Give the static variables of `m`'s blocks that a hierarchical reference names a place in
    /// the definition (see [`hier_block_vars`]); `scope_key` is their name.
    fn promote_block_statics(&mut self, di: usize, did: DefId, body: SSym<'d>, m: SSym<'d>) {
        let ret = (m.kind() == YK::Subroutine)
            .then(|| m.subroutine_return_val_var().map(|r| r.id()))
            .flatten();
        let mut vars = Vec::new();
        block_statics(m, &ret, &mut vars);
        let defname = self.out.defs[did].name.to_string();
        for l in vars {
            if self.infos[di].var_of.contains_key(&l.id()) {
                continue;
            }
            // The key is relative to the instance body; the generate prefix is in it already.
            let key = scope_key(l, body);
            let named = key
                .as_ref()
                .is_some_and(|k| self.hier_block_vars.contains(&(defname.clone(), k.clone())));
            // A static with an initialiser takes it once (LRM 6.21), so it cannot be a frame
            // variable the block re-initialises on every pass.
            if !named && l.initializer().is_none() {
                continue;
            }
            let Some(ty) = self.type_of(l, "variable", false) else {
                continue;
            };
            let uniq = format!("{}__s{}", l.name(), self.out.defs[did].vars.len());
            let name = if named {
                key.clone().unwrap_or_default()
            } else {
                uniq
            };
            let v = self.out.defs[did].vars.push(Var {
                name: Symbol::new(&name),
                ty,
                kind: VarKind::Variable {
                    lifetime: Lifetime::Static,
                },
                init: None,
                attrs: VarAttrs::default(),
                loc: SrcLoc::NONE,
            });
            let info = &mut self.infos[di];
            info.var_of.insert(l.id(), v);
            if named {
                info.var_by_name.insert(name, v);
            }
            info.var_ty.push(ty);
            info.var_syms.push(Some(l));
        }
    }

    fn collect_def(&mut self, di: usize, body: SSym<'d>, members: &[(SSym<'d>, String)]) {
        if self.mode.vpi {
            self.vpi_collect(di, body, members);
        }
        let mut dirs: HashMap<String, PortDir> = HashMap::new();
        let mut port_order: Vec<String> = Vec::new();
        let mut port_inits: HashMap<String, Expression<'d>> = HashMap::new();
        // Initial values of checker output formals (17.2), by formal.
        let mut out_inits: HashMap<SymbolId, Expression<'d>> = HashMap::new();
        for m in body.members() {
            if m.kind() == YK::Port {
                let d = match m.port_direction() {
                    sv_lang::ArgumentDirection::In => PortDir::Input,
                    sv_lang::ArgumentDirection::Out => PortDir::Output,
                    sv_lang::ArgumentDirection::InOut => PortDir::Inout,
                    sv_lang::ArgumentDirection::Ref => PortDir::Ref,
                };
                dirs.insert(m.name().to_string(), d);
                port_order.push(m.name().to_string());
                if d == PortDir::Output
                    && let Some(i) = m.port_initializer()
                {
                    port_inits.insert(m.name().to_string(), i);
                }
            }
        }
        if let Some(ts) = body.time_scale() {
            let d = &mut self.out.defs[carc_ir::id::<DefId>(di)];
            d.time_unit = TimeUnit(time_exp(ts.base.unit, ts.base.magnitude));
            self.infos[di].time_exp = d.time_unit.0;
            d.time_precision = TimeUnit(time_exp(ts.precision.unit, ts.precision.magnitude));
            self.infos[di].time_prec = d.time_precision.0;
        }
        // `--timescale-override` replaces what the definition says (V3LinkLevel.cpp:132).
        let (ou, op) = self.mode.time_override;
        if let Some(u) = ou {
            let d = &mut self.out.defs[carc_ir::id::<DefId>(di)];
            d.time_unit = TimeUnit(u);
            self.infos[di].time_exp = u;
        }
        if let Some(pr) = op {
            self.out.defs[carc_ir::id::<DefId>(di)].time_precision = TimeUnit(pr);
            self.infos[di].time_prec = pr;
        }
        let did: DefId = carc_ir::id(di);
        if std::env::var_os("CARC_SPEC_DEBUG").is_some() {
            crate::specify::debug_dump(body);
        }
        // `--no-timing` ignores delays: specify blocks have no effect then
        let has_specify =
            !self.mode.no_timing && body.members().any(|m| m.kind() == YK::SpecifyBlock);
        let spec_dests = if has_specify {
            Self::spec_dest_set(body)
        } else {
            HashSet::new()
        };
        let (alias_group, alias_ok) = net_alias_groups(members, &self.trees);
        let sw_prims = if self.mode.four_state && self.mode.z.is_none() {
            switch_prims(members, &self.trees, &alias_ok)
        } else {
            Vec::new()
        };
        let mut alias_var: HashMap<SymbolId, carc_ir::VarId> = HashMap::new();
        // Nets of a user nettype with a resolution function: the variable and the function symbol
        // (the function may be declared after the net, so the id is patched in after the loop).
        let mut user_nets: Vec<(carc_ir::VarId, SSym<'d>, SSym<'d>)> = Vec::new();
        self.infos[di].ev_dyn = crate::events::dynamic_events(members);
        let has_checkers = members.iter().any(|(m, _)| m.kind() == YK::CheckerInstance);
        for (m, prefix) in members {
            let name = format!("{prefix}{}", m.name());
            match m.kind() {
                YK::Variable | YK::Net => {
                    if let Some(i) = m.initializer() {
                        self.classes.declare_calls(&mut self.out, i.as_sem_node());
                    }
                }
                YK::ContinuousAssign => {
                    if let Some(a) = m.continuous_assign_assignment() {
                        self.classes.declare_calls(&mut self.out, a.as_sem_node());
                    }
                }
                YK::ProceduralBlock | YK::Subroutine => {
                    if let Some(b) = m.body() {
                        self.classes.declare_calls(&mut self.out, b.as_sem_node());
                        if std::env::var_os("CARC_NO_REF_BOXES").is_none() {
                            self.classes.scan_ref_locals(
                                &mut self.out,
                                self.mode.four_state,
                                b.as_sem_node(),
                            );
                        }
                    }
                }
                _ => {}
            }
            if matches!(m.kind(), YK::StatementBlock | YK::Subroutine) {
                self.promote_block_statics(di, did, body, *m);
            }
            if matches!(m.kind(), YK::Subroutine | YK::StatementBlock) {
                if m.kind() == YK::Subroutine
                    && let Some(t) = m.declared_type()
                {
                    self.classes.declare_type(&mut self.out, &t);
                }
                self.classes.declare_scope(&mut self.out, *m);
            }
            match m.kind() {
                YK::Variable | YK::Net | YK::FormalArgument => {
                    let is_net = m.kind() == YK::Net;
                    let port = if prefix.is_empty() {
                        dirs.get(m.name()).copied()
                    } else {
                        None
                    };
                    let inout = port == Some(PortDir::Inout);
                    let nk = if is_net {
                        self.net_keyword(m)
                    } else {
                        sv_lang::NetKind::Unknown
                    };
                    if inout
                        || matches!(
                            nk,
                            sv_lang::NetKind::Tri
                                | sv_lang::NetKind::Tri0
                                | sv_lang::NetKind::Tri1
                                | sv_lang::NetKind::TriReg
                        )
                    {
                        self.tristate = true;
                        self.z_decl.push((di, name.clone()));
                    }
                    let may4 = is_net || inout;
                    if may4 {
                        self.z_cand.insert((di, name.clone()));
                    }
                    let is_var = !may4 && m.kind() == YK::Variable;
                    if is_var {
                        self.z_var_cand.insert((di, name.clone()));
                    }
                    let keep4 = (may4 && self.mode.net4(di, &name))
                        || (is_var
                            && self
                                .mode
                                .z
                                .is_some_and(|z| z.nets.contains(&(di, name.clone()))));
                    let Some(ty) = self.type_of(*m, "variable", keep4) else {
                        continue;
                    };
                    // `alias a = b;` makes the nets one: they share a variable (10.11).
                    if let Some(g) = alias_group.get(&m.id()).filter(|_| port.is_none())
                        && let Some(&v) = alias_var.get(g)
                    {
                        if self.infos[di].var_ty[v.index()] == ty {
                            let info = &mut self.infos[di];
                            info.var_of.insert(m.id(), v);
                            info.var_by_name.insert(name.clone(), v);
                            continue;
                        }
                        self.note(format!(
                            "Unsupported in carcilator: alias of nets of different types ('{}')",
                            m.name()
                        ));
                        continue;
                    }
                    // an event used as an object is a handle into the definition's pool
                    let (ty, ev_objs) = match crate::events::handle_type(&mut self.out.types, ty) {
                        Some((h, n)) if !is_net && self.infos[di].ev_dyn.contains(&m.id()) => {
                            (h, Some(n))
                        }
                        _ => (ty, None),
                    };
                    let proc_tri = !is_net
                        && self
                            .mode
                            .z
                            .is_some_and(|z| z.ptv.contains(&(di, name.clone())));
                    let user_nt = if is_net && port.is_none() {
                        self.user_nettype_of(m)
                    } else {
                        None
                    };
                    let kind = match (port, is_net) {
                        (None, false) if proc_tri => VarKind::Net {
                            kind: carc_ir::NetKind::Wire,
                            resolution: carc_ir::Resolution::Wire,
                        },
                        // An input declared `tri0`/`tri1` is a net that pulls when nothing (or
                        // Z) drives it: `.tn()`, a missing pin, or a Z connection (23.3.3.2).
                        (Some(PortDir::Input), true)
                            if matches!(nk, sv_lang::NetKind::Tri0 | sv_lang::NetKind::Tri1) =>
                        {
                            let (kind, resolution) = net_kinds(nk);
                            VarKind::Net { kind, resolution }
                        }
                        (Some(dir), _) => VarKind::Port { dir },
                        // A net of a user nettype without a resolution function has one driver and
                        // starts as the data type's default (LRM 6.7.3): a variable that one
                        // continuous assignment drives.
                        (None, true) if user_nt.is_some() => {
                            VarKind::Variable {
                                lifetime: Lifetime::Static,
                            }
                        }
                        (None, true) => {
                            let (kind, resolution) = net_kinds(nk);
                            VarKind::Net { kind, resolution }
                        }
                        (None, false) => VarKind::Variable {
                            lifetime: Lifetime::Static,
                        },
                    };
                    let vpi_ts = if self.mode.vpi {
                        m.declared_type()
                            .or_else(|| m.value_type())
                            .map(|t| self.vpi_ts(t))
                    } else {
                        None
                    };
                    let attrs = VarAttrs {
                        vpi_ts,
                        vcd_range: m
                            .declared_type()
                            .or_else(|| m.value_type())
                            .and_then(|t| declared_vcd_range(&t)),
                        vcd_kw: m
                            .declared_type()
                            .or_else(|| m.value_type())
                            .map_or(0, |t| declared_vcd_kw(&t)),
                        bit_var: m
                            .declared_type()
                            .or_else(|| m.value_type())
                            .is_some_and(|t| declared_bit(&t)),
                        vpi_kind: m
                            .declared_type()
                            .or_else(|| m.value_type())
                            .map_or(0, |t| declared_vpi_kind(&t)),
                        vpi_packed: m
                            .declared_type()
                            .or_else(|| m.value_type())
                            .map(|t| declared_packed_dims(&t, self.mode.vpi))
                            .unwrap_or_default(),
                        ..VarAttrs::default()
                    };
                    let def = &mut self.out.defs[did];
                    let v = def.vars.push(Var {
                        name: Symbol::new(&name),
                        ty,
                        kind,
                        init: None,
                        attrs: VarAttrs { proc_tri, ..attrs },
                        loc: SrcLoc::NONE,
                    });
                    if matches!(port, Some(PortDir::Inout | PortDir::Output))
                        && let (_, r @ (Resolution::Tri0 | Resolution::Tri1)) = net_kinds(nk)
                    {
                        self.pull_ports.push((did, v, r));
                    }
                    if let Some(f) = user_nt.and_then(|n| n.net_type_resolution_function()) {
                        user_nets.push((v, f, *m));
                    }
                    let info = &mut self.infos[di];
                    if is_net
                        && port.is_some()
                        && matches!(net_kinds(nk).1, Resolution::Wire)
                    {
                        info.wire_ports.insert(v);
                    }
                    info.var_of.insert(m.id(), v);
                    if let Some(n) = ev_objs {
                        info.ev_base.insert(v, info.ev_next);
                        info.ev_next += n;
                    }
                    // `event e2 = e1;` makes `e2` another name of the same synchronisation
                    // object (LRM 15.5.5): in a declaration it is a static alias.
                    if !is_net
                        && ev_objs.is_none()
                        && m.declared_type()
                            .or_else(|| m.value_type())
                            .is_some_and(|t| t.canonical().is_event())
                        && let Some(src) = m
                            .initializer()
                            .filter(|i| i.kind() == sv_lang_kinds::ExpressionKind::NamedValue)
                            .and_then(|i| i.referenced_symbol())
                        && let Some(&sv) = info.var_of.get(&src.id())
                        && sv != v
                    {
                        info.var_of.insert(m.id(), sv);
                    }
                    info.var_by_name.insert(name.clone(), v);
                    info.var_ty.push(ty);
                    info.var_syms.push(Some(*m));
                    if let Some(g) = alias_group.get(&m.id()).filter(|_| port.is_none()) {
                        alias_var.insert(g.clone(), v);
                    }
                    if m.kind() == YK::Variable
                        && m.variable_flags()
                            .contains(sv_lang::VariableFlags::CHECKER_FREE_VARIABLE)
                    {
                        let konst = m.variable_flags().contains(sv_lang::VariableFlags::CONST);
                        info.free_vars
                            .insert(v, crate::checker::FreeVar { konst, sym: *m });
                    }
                    if port.is_some() {
                        info.ports.push(v);
                        info.port_by_name.insert(m.name().to_string(), v);
                    }
                    if port.is_some()
                        && let Some(i) = port_inits.get(m.name())
                    {
                        info.port_inits.insert(v, *i);
                    }
                    if let Some(i) = out_inits.get(&m.id()) {
                        info.port_inits.insert(v, *i);
                    }
                    if is_net && (m.initializer().is_some() || info.port_inits.contains_key(&v)) {
                        info.items.push(Item::NetInit(*m, v));
                        if !crate::prim::pair_is_default(&m.net_drive_strength()) {
                            self.tristate = true;
                            self.z_decl.push((di, name.clone()));
                        }
                    }
                    // A module path destination: the module's logic works on a hidden variable
                    // and the path processes drive the port variable (`specify.rs`).
                    if port == Some(PortDir::Output)
                        && spec_dests.contains(&m.id())
                        && m.initializer().is_none()
                        && !port_inits.contains_key(m.name())
                        && self.out.types.bits_info(ty).is_some()
                        && ev_objs.is_none()
                    {
                        let net = is_net.then(|| net_kinds(nk));
                        self.spec_hide(di, did, *m, &name, ty, v, net);
                    }
                    // An inout destination: the module's own drivers write a hidden net that the
                    // path processes copy to the port with the path delay (30.4: the delay is on
                    // the driver side, a value driven from outside arrives undelayed).
                    if port == Some(PortDir::Inout)
                        && spec_dests.contains(&m.id())
                        && m.initializer().is_none()
                        && !port_inits.contains_key(m.name())
                        && self.out.types.bits_info(ty).is_some_and(|i| i.four_state)
                        && ev_objs.is_none()
                        && self.mode.z.is_none()
                        && !members.iter().any(|(x, _)| {
                            x.kind() == YK::Instance
                                && x.instance_port_connections().any(|c| {
                                    c.expression()
                                        .is_some_and(|e| crate::prim::mentions(e, &m.id()))
                                })
                        })
                    {
                        self.spec_hide_inout(di, did, *m, &name, ty, v, net_kinds(nk));
                    }
                    // With SDF annotation in the design, a cell's input ports carry an input
                    // port delay (32.4.4): its logic reads a delayed copy.
                    if port == Some(PortDir::Input)
                        && has_specify
                        && m.initializer().is_none()
                        && self.out.types.bits_info(ty).is_some()
                        && ev_objs.is_none()
                        && !matches!(nk, sv_lang::NetKind::Tri0 | sv_lang::NetKind::Tri1)
                        && self.sdf_in_design()
                    {
                        let net = is_net.then(|| net_kinds(nk));
                        self.spec_hide_in(di, did, *m, &name, ty, v, net);
                    }
                }
                YK::Parameter => {
                    // A parameter of `$` (IEEE 1800-2023 6.20.7) has no storage: it only bounds
                    // ranges.
                    if matches!(m.constant_value(), Some(sv_lang::ConstantValue::Unbounded)) {
                        continue;
                    }
                    let Some(ty) = self.type_of(*m, "parameter", false) else {
                        continue;
                    };
                    let Some(t) = m.declared_type().or_else(|| m.value_type()) else {
                        continue;
                    };
                    let Some(value) = m.constant_value().and_then(|c| const_of(&c, &t)) else {
                        continue;
                    };
                    let pts = if self.mode.vpi { Some(self.vpi_ts(t)) } else { None };
                    let def = &mut self.out.defs[did];
                    let v = def.vars.push(Var {
                        name: Symbol::new(&name),
                        ty,
                        kind: VarKind::Param { value },
                        init: None,
                        attrs: VarAttrs {
                            vpi_ts: pts,
                            vpi_local: self.mode.vpi && m.parameter_is_local_param(),
                            ..VarAttrs::default()
                        },
                        loc: SrcLoc::NONE,
                    });
                    let info = &mut self.infos[di];
                    info.var_of.insert(m.id(), v);
                    // A parameter is reachable by name through a virtual interface handle.
                    info.var_by_name.insert(name.clone(), v);
                    info.var_ty.push(ty);
                    info.var_syms.push(None);
                }
                YK::Subroutine => {
                    self.register_dpi_import(m);
                    let info = &mut self.infos[di];
                    let f: FuncId = carc_ir::id(info.func_syms.len());
                    info.funcs.insert(m.id(), f);
                    info.func_syms.push(*m);
                    // Static locals live in the definition, so they keep their value between
                    // calls and take their initialiser once (LRM 6.21, 6.8).
                    for l in static_locals(*m) {
                        if self.infos[di].var_of.contains_key(&l.id()) {
                            continue;
                        }
                        let Some(ty) = self.type_of(l, "variable", false) else {
                            continue;
                        };
                        let lname = format!("{name}.{}", l.name());
                        let def = &mut self.out.defs[did];
                        let v = def.vars.push(Var {
                            name: Symbol::new(&lname),
                            ty,
                            kind: VarKind::Variable {
                                lifetime: Lifetime::Static,
                            },
                            init: None,
                            attrs: VarAttrs::default(),
                            loc: SrcLoc::NONE,
                        });
                        let info = &mut self.infos[di];
                        info.var_of.insert(l.id(), v);
                        info.var_by_name.insert(lname, v);
                        info.var_ty.push(ty);
                        info.var_syms.push(Some(l));
                    }
                }
                YK::ClassType => {
                    self.classes.declare(&mut self.out, *m);
                }
                YK::InterfacePort => self.add_iface_port(di, *m),
                YK::ClockingBlock => self.add_clocking(di, *m, &name),
                YK::ContinuousAssign => {
                    if !crate::prim::pair_is_default(&m.continuous_assign_drive_strength()) {
                        self.tristate = true;
                        self.z_items.push((di, self.infos[di].items.len()));
                    }
                    self.infos[di].items.push(Item::Cont(*m));
                }
                YK::PrimitiveInstance if alias_ok.contains(&m.id()) => {}
                YK::PrimitiveInstance if sw_prims.iter().any(|p| p.id == m.id()) => {}
                YK::PrimitiveInstance => self.add_primitive(di, *m),
                YK::NetAlias if alias_ok.contains(&m.id()) => {}
                YK::ProceduralBlock => {
                    if has_checkers {
                        crate::checker::proc_clocks(*m, &mut self.infos[di].checker_clock);
                    }
                    self.infos[di].items.push(Item::Proc(*m));
                }
                YK::CheckerInstance => {
                    for (i, f) in crate::checker::formals(*m) {
                        if f.kind() == YK::FormalArgument
                            && let Some(init) = m
                                .checker_instance_connections()
                                .nth(i)
                                .and_then(|c| c.output_initial_expr())
                        {
                            out_inits.insert(f.id(), init);
                        }
                    }
                    self.infos[di].items.extend(crate::checker::out_items(*m));
                    if crate::checker::is_procedural(&self.trees, *m) {
                        let ty = self.out.types.bits(64, false, false);
                        let nm = format!("{name}.__Vreach");
                        let v = self.out.defs[did].vars.push(Var {
                            name: Symbol::new(&nm),
                            ty,
                            kind: VarKind::Variable {
                                lifetime: Lifetime::Static,
                            },
                            init: None,
                            attrs: VarAttrs::default(),
                            loc: SrcLoc::NONE,
                        });
                        let info = &mut self.infos[di];
                        info.var_ty.push(ty);
                        info.var_syms.push(None);
                        info.var_by_name.insert(nm, v);
                        info.checker_reach.insert(m.id(), v);
                    }
                }
                YK::Instance
                | YK::Checker
                | YK::AssertionPort
                | YK::Port
                | YK::Modport
                | YK::ModportPort
                | YK::Genvar
                | YK::TypeAlias
                | YK::EmptyMember
                | YK::Attribute
                | YK::TransparentMember
                | YK::TypeParameter
                // A specparam is a constant slang folds into every use (LRM 6.20.5).
                | YK::Specparam
                | YK::SpecifyBlock
                | YK::EnumValue
                | YK::ExplicitImport
                | YK::WildcardImport
                | YK::ForwardingTypedef
                // slang resolves `defparam` itself: the target parameter already carries the value.
                | YK::DefParam
                | YK::GenericClassDef
                // `nettype`: a net of it reads its data type and resolution function from the declaration.
                | YK::NetType
                // Expanded by slang at each use.
                | YK::LetDecl
                // Named sequences and properties are expanded by slang at each use.
                | YK::Property
                | YK::Sequence
                // Named procedural blocks: their variables are allocated when a process uses them.
                | YK::StatementBlock
                | YK::CovergroupType
                | YK::ElabSystemTask => {}
                k => self.note(format!(
                    "Unsupported in carcilator: module item {k:?} '{}'",
                    m.name()
                )),
            }
        }
        let late = std::mem::take(&mut self.clock_late);
        self.infos[di].items.extend(late);
        // A covergroup declared in the instance gets a sampling function (after the subroutines,
        // `Lower::cov_sampler_callee` numbers it the same way): the coverpoint expressions must
        // be evaluated in the declaring instance, whoever calls `sample()` (IEEE 1800-2023 19.3).
        for (m, _) in members {
            if crate::covergroup::inst_sampler(*m) {
                let f: FuncId = carc_ir::id(self.infos[di].func_syms.len());
                self.infos[di].funcs.insert(m.id(), f);
                self.infos[di].func_syms.push(*m);
            }
        }
        for (v, f, net) in user_nets {
            // Every continuous assignment to the net drives a hidden variable of its own; the
            // resolution process combines them (the function sees every driver's value).
            let ty = self.infos[di].var_ty[v.index()];
            let nname = net.name().to_string();
            let mut drivers = Vec::new();
            for idx in 0..self.infos[di].items.len() {
                let drives = match self.infos[di].items[idx] {
                    Item::Cont(a) => a
                        .continuous_assign_assignment()
                        .and_then(|e| e.operands().first().copied())
                        .and_then(|l| l.referenced_symbol())
                        .is_some_and(|s| s.id() == net.id()),
                    Item::NetInit(_, nv) => nv == v,
                    _ => false,
                };
                if !drives {
                    continue;
                }
                let hn = format!("{nname}.__Vdrv{}", drivers.len());
                let hv = self.out.defs[did].vars.push(Var {
                    name: Symbol::new(&hn),
                    ty,
                    kind: VarKind::Variable {
                        lifetime: Lifetime::Static,
                    },
                    init: None,
                    attrs: VarAttrs::default(),
                    loc: SrcLoc::NONE,
                });
                let info = &mut self.infos[di];
                info.var_ty.push(ty);
                info.var_syms.push(None);
                info.var_by_name.insert(hn, hv);
                info.user_drv.insert(idx, (net.id(), hv));
                drivers.push(hv);
            }
            let info = &mut self.infos[di];
            info.user_res.push((v, f, drivers));
            let k = info.user_res.len() - 1;
            info.items.push(Item::UserRes(k));
        }
        self.sw_build(di, did, members, sw_prims);
        self.spec_params(di, did, body);
        self.spec_build(di, did, body);
        // The pool of event objects the dynamic events of this definition refer to.
        if self.infos[di].ev_next > 1 {
            let n = self.infos[di].ev_next;
            let ev = self.out.types.event();
            let ty = self.out.types.unpacked(
                ev,
                carc_ir::Range {
                    left: 0,
                    right: n as i32 - 1,
                },
            );
            let v = self.out.defs[did].vars.push(Var {
                name: Symbol::new("__Vevpool"),
                ty,
                kind: VarKind::Variable {
                    lifetime: Lifetime::Static,
                },
                init: None,
                attrs: VarAttrs::default(),
                loc: SrcLoc::NONE,
            });
            let info = &mut self.infos[di];
            info.ev_pool = Some(v);
            info.var_ty.push(ty);
            info.var_syms.push(None);
        }
        // Funcs need placeholders so FuncIds are valid before the bodies exist; the worker pushes
        // the real ones in the same order.
        let _ = port_order;
    }
}

impl<'d> P1<'d> {
    /// Items (and hidden state) of a gate or UDP instance.
    fn add_primitive(&mut self, di: usize, inst: SSym<'d>) {
        let Some(kw) = crate::prim::keyword(&self.trees, inst) else {
            self.note("Unsupported in carcilator: primitive instance without syntax".into());
            return;
        };
        let mut z_src = false;
        if !crate::prim::pair_is_default(&inst.primitive_instance_drive_strength()) {
            self.tristate = true;
            z_src = true;
        }
        if let Some(g) = crate::prim::gate_of(&kw) {
            if crate::prim::gate_has_z(g) || g == "pullup" || g == "pulldown" {
                self.tristate = true;
                z_src = true;
            }
            if z_src {
                self.z_items.push((di, self.infos[di].items.len()));
            }
            self.infos[di].items.push(Item::Gate(inst, g));
            return;
        }
        let Some(prim) = crate::prim::find_udp(self.design, &kw) else {
            self.note(format!("Unsupported in carcilator: primitive '{kw}'"));
            return;
        };
        if !prim.primitive_is_sequential() {
            if z_src {
                self.z_items.push((di, self.infos[di].items.len()));
            }
            self.infos[di].items.push(Item::Udp(inst, prim));
            return;
        }
        let did: DefId = carc_ir::id(di);
        let n_in = inst
            .primitive_instance_port_connections()
            .count()
            .saturating_sub(1);
        let uid = self.infos[di].items.len();
        let ty = self.out.types.bits(1, false, self.mode.keep4(false));
        let init = prim.primitive_init_val();
        let new_var = |p: &mut Self, nm: String| {
            let v = p.out.defs[did].vars.push(Var {
                name: Symbol::new(&nm),
                ty,
                kind: VarKind::Variable {
                    lifetime: Lifetime::Static,
                },
                init: None,
                attrs: VarAttrs::default(),
                loc: SrcLoc::NONE,
            });
            let info = &mut p.infos[di];
            info.var_ty.push(ty);
            info.var_syms.push(None);
            info.var_by_name.insert(nm, v);
            v
        };
        let q = new_var(self, format!("__Vudp{uid}_q"));
        let prev0 = carc_ir::id::<VarId>(q.index() + 1);
        for i in 0..n_in {
            new_var(self, format!("__Vudp{uid}_prev{i}"));
        }
        if let Some(cv) = init
            && let Some(sv) = cv.as_integer()
        {
            let mut c = svint_bits(sv);
            c.width = 1;
            c.value.truncate(1);
            c.unknown.truncate(1);
            c.normalize();
            self.infos[di].udp_init.push((q, c));
        }
        self.infos[di]
            .items
            .push(Item::UdpState(inst, prim, q, prev0));
        self.infos[di].items.push(Item::UdpOut(inst, q));
    }

    /// Variables and processes of clocking block `cb` (IEEE 1800-2023 14): the event, and per
    /// clockvar its sampled or driven variable and a drive flag.
    fn add_clocking(&mut self, di: usize, cb: SSym<'d>, name: &str) {
        let did: DefId = carc_ir::id(di);
        let ev_ty = self.out.types.event();
        let new_var = |p: &mut Self, nm: String, ty: TypeId, sym: Option<SSym<'d>>| {
            let v = p.out.defs[did].vars.push(Var {
                name: Symbol::new(&nm),
                ty,
                kind: VarKind::Variable {
                    lifetime: Lifetime::Static,
                },
                init: None,
                attrs: VarAttrs::default(),
                loc: SrcLoc::NONE,
            });
            let info = &mut p.infos[di];
            info.var_ty.push(ty);
            info.var_syms.push(sym);
            info.var_by_name.insert(nm, v);
            v
        };
        let event = new_var(self, name.to_string(), ev_ty, None);
        let u32t = self.out.types.bits(32, false, false);
        let evno = new_var(self, format!("{name}.evno"), u32t, None);
        let bit = self.out.types.bits(1, false, false);
        let mut items = Vec::new();
        for m in cb.members() {
            if m.kind() != YK::ClockVar {
                continue;
            }
            let Some(ty) = self.type_of(m, "clockvar", false) else {
                continue;
            };
            let dir = m.clock_var_direction();
            let nm = format!("{name}.{}", m.name());
            let var = new_var(self, nm.clone(), ty, None);
            let out = matches!(dir, sv_lang::ArgumentDirection::Out);
            let inout = matches!(dir, sv_lang::ArgumentDirection::InOut);
            let out_var = inout.then(|| new_var(self, format!("{nm}.drive"), ty, None));
            let driven = (out || inout).then(|| new_var(self, format!("{nm}.driven"), bit, None));
            let delayed = (!out && Self::positive_input_skew(m, cb))
                .then(|| new_var(self, format!("{nm}.delayed"), ty, None));
            self.infos[di].var_of.insert(m.id(), var);
            items.push(ClockItemInfo {
                sym: m,
                dir,
                var,
                out_var,
                driven,
                delayed,
            });
        }
        let ci = self.infos[di].clocking.len();
        for (k, it) in items.iter().enumerate() {
            self.infos[di].clk_item_of.insert(it.sym.id(), (ci, k));
        }
        let n = items.len();
        let default = self.is_default_clocking(cb);
        let global = self.clocking_starts_with(cb, "global");
        self.infos[di].clocking.push(ClockInfo {
            sym: cb,
            event,
            evno,
            items,
            default,
            global,
        });
        self.infos[di].items.push(Item::ClockEvent(ci));
        for k in 0..n {
            let dir = self.infos[di].clocking[ci].items[k].dir;
            if !matches!(dir, sv_lang::ArgumentDirection::Out) {
                if self.infos[di].clocking[ci].items[k].delayed.is_some() {
                    self.clock_late.push(Item::ClockDelay(ci, k));
                }
                self.clock_late.push(Item::ClockItem(ci, k));
            }
            if !matches!(dir, sv_lang::ArgumentDirection::In) {
                self.infos[di].items.push(Item::ClockDrive(ci, k));
            }
        }
    }

    /// Does clockvar `m` of `cb` have an input skew that is a positive delay (14.4)?
    fn positive_input_skew(m: SSym<'d>, cb: SSym<'d>) -> bool {
        let mut sk = m.clock_var_input_skew();
        if !sk.has_value() {
            sk = cb.clocking_block_default_input_skew();
        }
        sk.delay
            .and_then(|d| d.as_timing_control())
            .is_some_and(|tc| {
                tc.kind() == sv_lang_kinds::TimingControlKind::Delay
                    && tc
                        .children()
                        .first()
                        .and_then(|c| c.as_expression())
                        .is_none_or(|e| crate::expr::Lower::const_i64(e) != Some(0))
            })
    }

    /// Whether the clocking block was declared `default clocking`.
    fn is_default_clocking(&self, cb: SSym<'d>) -> bool {
        if self.clocking_starts_with(cb, "default") {
            return true;
        }
        // `default clocking name;` as a separate item of the enclosing scope (14.12).
        for t in &self.trees {
            let Some(mut n) = cb.syntax(t) else { continue };
            while let Some(p) = n.parent() {
                n = p;
            }
            let name = cb.name();
            return n.descendants().any(|d| {
                d.kind() == sv_lang_kinds::SyntaxKind::DefaultClockingReference
                    && d.text()
                        .trim()
                        .trim_end_matches(';')
                        .split_whitespace()
                        .last()
                        .is_some_and(|w| w == name)
            });
        }
        false
    }

    /// Whether the declaration of clocking block `cb` starts with keyword `kw`.
    fn clocking_starts_with(&self, cb: SSym<'d>, kw: &str) -> bool {
        for t in &self.trees {
            let Some(n) = cb.syntax(t) else { continue };
            return n.first_token().is_some_and(|f| f.text() == kw);
        }
        false
    }
}

impl<'d> P1<'d> {
    /// Package and `$unit` variables and subroutines get their ids now so that every worker can
    /// refer to them (`Place::Pkg`, `Callee::Pkg`).
    fn collect_packages(&mut self) {
        // The built-in `std` package (randomize, mailbox, semaphore, process) is not lowered.
        let mut scopes: Vec<SSym<'d>> = self
            .design
            .packages()
            .filter(|p| p.name() != "std")
            .collect();
        scopes.extend(self.design.compilation_units());
        for sc in &scopes {
            for m in sc.members() {
                if m.kind() == YK::ClassType {
                    self.classes.declare(&mut self.out, m);
                }
            }
        }
        for sc in scopes {
            let pid: PkgId = carc_ir::id(self.out.packages.len());
            let mut pkg = Package {
                name: Symbol::new(if sc.name().is_empty() {
                    "$unit"
                } else {
                    sc.name()
                }),
                vars: carc_ir::IndexVec::new(),
                funcs: carc_ir::IndexVec::new(),
                bodies: carc_ir::IndexVec::new(),
                loc: SrcLoc::NONE,
            };
            let mut info = PkgInfo {
                id: pid,
                vars: Vec::new(),
                funcs: Vec::new(),
            };
            for m in sc.members() {
                match m.kind() {
                    YK::Variable => {
                        let ty = m.declared_type().or_else(|| m.value_type()).and_then(|t| {
                            self.classes.declare_type(&mut self.out, &t);
                            lower_type(
                                &mut self.out.types,
                                &t,
                                self.mode.four_state,
                                &self.classes.table,
                            )
                            .ok()
                        });
                        let Some(ty) = ty else {
                            self.pkgs.bad.insert(m.id());
                            continue;
                        };
                        let v = pkg.vars.push(Var {
                            name: Symbol::new(m.name()),
                            ty,
                            kind: VarKind::Variable {
                                lifetime: Lifetime::Static,
                            },
                            init: None,
                            attrs: VarAttrs::default(),
                            loc: SrcLoc::NONE,
                        });
                        self.pkgs.vars.insert(m.id(), (pid, v, ty));
                        info.vars.push((v, m));
                    }
                    YK::Subroutine => {
                        if let Some(t) = m.declared_type() {
                            self.classes.declare_type(&mut self.out, &t);
                        }
                        self.classes.declare_scope(&mut self.out, m);
                        self.register_dpi_import(&m);
                        let f: FuncId = carc_ir::id(info.funcs.len());
                        self.pkgs.funcs.insert(m.id(), (pid, f));
                        info.funcs.push(m);
                        for l in static_locals(m) {
                            let ty = l.declared_type().or_else(|| l.value_type()).and_then(|t| {
                                lower_type(
                                    &mut self.out.types,
                                    &t,
                                    self.mode.four_state,
                                    &self.classes.table,
                                )
                                .ok()
                            });
                            let Some(ty) = ty else { continue };
                            let v = pkg.vars.push(Var {
                                name: Symbol::new(&format!("{}.{}", m.name(), l.name())),
                                ty,
                                kind: VarKind::Variable {
                                    lifetime: Lifetime::Static,
                                },
                                init: None,
                                attrs: VarAttrs::default(),
                                loc: SrcLoc::NONE,
                            });
                            self.pkgs.vars.insert(l.id(), (pid, v, ty));
                            info.vars.push((v, l));
                        }
                    }
                    _ => {}
                }
            }
            if info.vars.is_empty() && info.funcs.is_empty() {
                continue;
            }
            self.out.packages.push(pkg);
            self.pkg_infos.push(info);
        }
    }

    /// An interface port becomes one alias variable per variable of the interface instance it is
    /// connected to (`isub.value`); `PortBinding::Alias` ties each to the real storage.
    fn add_iface_port(&mut self, di: usize, port: SSym<'d>) {
        let (inst, _modport) = port.interface_port_connection();
        let Some(inst) = inst else {
            self.note(format!(
                "Unsupported in carcilator: unconnected interface port '{}'",
                port.name()
            ));
            return;
        };
        let targets = iface_targets(inst);
        if targets.is_empty() {
            self.note(format!(
                "Unsupported in carcilator: interface port '{}' connected to an unsupported interface array",
                port.name()
            ));
            return;
        }
        let did: DefId = carc_ir::id(di);
        let mut info = IfacePortInfo {
            name: port.name().to_string(),
            members: Vec::new(),
        };
        for (key, el) in targets {
            let Some(ibody) = el.instance_body() else {
                continue;
            };
            let mut members = Vec::new();
            flatten(ibody, "", &mut members);
            for (m, prefix) in members {
                if !matches!(m.kind(), YK::Variable | YK::Net) {
                    continue;
                }
                let mname = format!("{prefix}{}", m.name());
                let aname = format!("{}{key}.{mname}", port.name());
                self.z_cand.insert((di, aname.clone()));
                // a plain variable the processes drive with Z is a four-state net at the
                // interface; its aliases share the type (`zset`)
                let keep4 = m.kind() == YK::Net
                    || self
                        .mode
                        .z
                        .is_some_and(|z| z.nets.contains(&(di, aname.clone())));
                let Some(ty) = self.type_of(m, "interface variable", keep4) else {
                    continue;
                };
                let def = &mut self.out.defs[did];
                let v = def.vars.push(Var {
                    name: Symbol::new(&aname),
                    ty,
                    kind: VarKind::Port {
                        dir: PortDir::Inout,
                    },
                    init: None,
                    attrs: VarAttrs::default(),
                    loc: SrcLoc::NONE,
                });
                let i = &mut self.infos[di];
                i.iface_var_of.insert(m.id(), v);
                i.var_ty.push(ty);
                i.var_syms.push(None);
                info.members.push((v, key.clone(), mname));
            }
        }
        self.infos[di].ifaces.push(info);
    }

    /// The user-defined nettype of net `m` (LRM 6.6.7).
    /// slang has no `Net -> NetType` accessor: the nettype is the declaration's first word, found
    /// in the enclosing scopes.
    fn user_nettype_of(&self, m: &SSym<'d>) -> Option<SSym<'d>> {
        for t in &self.trees {
            let Some(n) = m.syntax(t) else { continue };
            let decl = n.parent()?;
            let word = decl.first_token()?.text().to_string();
            if !word.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') {
                return None;
            }
            let mut scope = m.parent();
            while let Some(sc) = scope {
                if let Some(nt) = sc.find(&word)
                    && nt.kind() == YK::NetType
                {
                    return Some(nt);
                }
                scope = sc.parent();
            }
            return None;
        }
        None
    }

    /// The net-type keyword of a net declaration (`wire` when it is implicit or not found).
    /// slang's `Net::netType` has no safe accessor yet, so read the declaration's keyword.
    fn net_keyword(&self, m: &SSym<'_>) -> sv_lang::NetKind {
        net_keyword_of(&self.trees, m)
    }
}

/// The net type keyword of the declaration of `m` (slang reports `Unknown` for a net symbol).
pub(crate) fn net_keyword_of(trees: &[sv_lang::SyntaxTree], m: &SSym<'_>) -> sv_lang::NetKind {
    use sv_lang::NetKind as N;
    for t in trees {
        let Some(n) = m.syntax(t) else { continue };
        let Some(decl) = n.parent() else {
            continue;
        };
        let Some(first) = decl.first_token() else {
            continue;
        };
        // A port declaration starts with its direction; the net type follows it.
        let mut word = first.text().to_string();
        if matches!(word.as_str(), "input" | "output" | "inout") {
            let mut seen = 0;
            word.clear();
            decl.visit_with_tokens(|c| {
                if let sv_lang::Child::Token(t) = c {
                    seen += 1;
                    if seen == 2 {
                        word = t.text().to_string();
                        return sv_lang::Walk::Break;
                    }
                }
                sv_lang::Walk::Continue
            });
        }
        return match word.as_str() {
            "tri" => N::Tri,
            "tri0" => N::Tri0,
            "tri1" => N::Tri1,
            "trireg" => N::TriReg,
            "wand" => N::WAnd,
            "triand" => N::TriAnd,
            "wor" => N::WOr,
            "trior" => N::TriOr,
            "supply0" => N::Supply0,
            "supply1" => N::Supply1,
            "uwire" => N::UWire,
            _ => N::Wire,
        };
    }
    N::Wire
}

/// Elaborate the whole design.
pub(crate) fn elaborate(design: &sv_lang::Design, opts: ElabOptions) -> (Design, Vec<Msg>) {
    let mode = Mode {
        four_state: opts.four_state,
        x_ones: opts.x_assign_ones,
        x_unique: opts.x_assign_unique,
        no_timing: opts.no_timing,
        no_assert: opts.no_assert,
        no_stop_fail: opts.no_stop_fail,
        inline_rust: opts.inline_rust,
        vpi: opts.vpi,
        model_prefix: opts.model_prefix,
        trace: opts.trace,
        dump_lrm: opts.dump_lrm && !opts.trace,
        lrm_sysio: opts.lrm_sysio,
        lrm_strict: opts.lrm_strict,
        legacy_star_init: opts.legacy_star_init,
        neg_tchk: opts.neg_tchk,
        pulse_r: opts.pulse_r,
        pulse_e: opts.pulse_e,
        pulse_ondetect: opts.pulse_ondetect,
        pulse_showcancelled: opts.pulse_showcancelled,
        lrm_assertions: opts.lrm_assertions,
        coverage: opts.coverage,
        coverage_user: opts.coverage_user || opts.coverage,
        cover_actions: opts.cover_actions || opts.coverage_user || opts.coverage,
        no_static_sva: opts.no_static_sva,
        legacy_packed_inout: opts.legacy_packed_inout,
        cov_max_bins: opts.coverage_max_bins,
        cov_merge: opts.coverage_merge_instances,
        code_cov: opts.code_cov,
        time_override: opts.time_override,
        nets4: false,
        z: None,
        sva_deny: None,
        sva_off: opts.vpi,
    };
    let (d, mut msgs, tristate, seeds, sites) = elaborate_in(design, opts, mode);
    let _ = tristate;
    let tri_msgs = crate::tricheck::check(design, opts.lrm_strength);
    if tristate && !mode.four_state {
        // Z must survive net resolution: elaborate again with four-state types for the nets that
        // can carry Z (`zset`), found on the IR of this pass.
        let z: &'static crate::zset::ZSet = Box::leak(Box::new(crate::zset::compute(&d, &seeds)));
        if std::env::var_os("CARC_ZSET_DEBUG").is_some() {
            eprintln!(
                "zset: {} of {} nets four-state, {} source/driver processes",
                z.nets.len(),
                seeds.cand.len(),
                z.procs.len()
            );
        }
        let m = Mode {
            nets4: true,
            z: Some(z),
            ..mode
        };
        let (d, mut m2, _, _, sites) = elaborate_in(design, opts, m);
        m2.extend(tri_msgs.iter().cloned());
        return sva_whole_design_check(design, opts, m, d, m2, sites, &tri_msgs);
    }
    msgs.extend(tri_msgs.iter().cloned());
    sva_whole_design_check(design, opts, mode, d, msgs, sites, &tri_msgs)
}

/// The static concurrent assertions (`assertion.rs`, `docs/spikes/v9-svast2.md`) read the
/// variables themselves at the clock edge, which is the Preponed value (16.5.1) only if no writer
/// can change them earlier in the time step. That depends on every instance's writers, so it is
/// decided here, on the elaborated design (`carc_analyze::svastatic`); the assertions it refuses are
/// elaborated again with the shadow lowering.
fn sva_whole_design_check(
    design: &sv_lang::Design,
    opts: ElabOptions,
    mode: Mode,
    d: Design,
    msgs: Vec<Msg>,
    sites: Vec<carc_analyze::svastatic::StaticSite>,
    tri_msgs: &[Msg],
) -> (Design, Vec<Msg>) {
    // CARC_SVA_UNSAFE_NO_CHECK: the check is skipped (the reducers of `svastatic.rs` prove they
    // turn red without it).
    if sites.is_empty()
        || msgs.iter().any(|m| m.diag.is_none())
        || std::env::var_os("CARC_SVA_UNSAFE_NO_CHECK").is_some()
    {
        return (d, msgs);
    }
    let ao = carc_analyze::AnalysisOptions {
        arcs: false,
        ..Default::default()
    };
    let a = carc_analyze::analyze_design(&d, ao);
    // Never silently wrong: if the analysis itself fails, every static assertion keeps the shadows.
    let bad = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        carc_analyze::svastatic::unsound_sites(&d, &a, &sites)
    }))
    .unwrap_or_else(|_| {
        eprintln!("sva: the whole-design check failed internally; every static assertion keeps the Preponed shadows");
        let mut all = Vec::new();
        for s in &sites {
            for (iid, inst) in d.insts.iter_enumerated() {
                if inst.def == s.def {
                    all.push((iid, s.item));
                }
            }
        }
        all
    });
    drop(a);
    if std::env::var_os("CARC_SVA_DEBUG").is_some() {
        eprintln!(
            "sva: {} static assertions, {} refused by the whole-design check",
            sites.len(),
            bad.len()
        );
    }
    if bad.is_empty() {
        return (d, msgs);
    }
    drop(d);
    let m = if mode.z.is_some() {
        // The Z sets are keyed by the definition numbers of the pass that computed them, which a
        // split of definitions would change: no static assertion at all.
        Mode {
            sva_off: true,
            ..mode
        }
    } else {
        let mut deny: HashMap<usize, Vec<usize>> = HashMap::new();
        for (inst, item) in bad {
            deny.entry(inst.index()).or_default().push(item);
        }
        for v in deny.values_mut() {
            v.sort_unstable();
            v.dedup();
        }
        Mode {
            sva_deny: Some(Box::leak(Box::new(deny))),
            ..mode
        }
    };
    let (d2, mut m2, ..) = elaborate_in(design, opts, m);
    m2.extend(tri_msgs.iter().cloned());
    (d2, m2)
}

/// One elaboration in `mode`; the flag is true when the design has tri-state constructs, and the
/// seeds are the Z sources of this pass (`zset`).
fn elaborate_in(
    design: &sv_lang::Design,
    opts: ElabOptions,
    mode: Mode,
) -> (
    Design,
    Vec<Msg>,
    bool,
    crate::zset::ZSeeds,
    Vec<carc_analyze::svastatic::StaticSite>,
) {
    let mut p = P1 {
        mode,
        tristate: false,
        z_decl: Vec::new(),
        z_items: Vec::new(),
        clock_late: Vec::new(),
        z_cand: Default::default(),
        z_var_cand: Default::default(),
        pull_ports: Vec::new(),
        pkgs: PkgTable::default(),
        pkg_infos: Vec::new(),
        classes: ClassSet::default(),
        hier_block_vars: hier_block_vars(design),
        vpi_memo: HashMap::new(),
        vpi_ifc_pending: Vec::new(),
        sdf_used: None,
        design,
        out: Design {
            lrm_pattern: opts.lrm_sysio,
            ..Design::new()
        },
        infos: Vec::new(),
        buckets: HashMap::new(),
        msgs: Vec::new(),
        prec: 0,
        trees: design.syntax_trees(),
        inst_syms: Vec::new(),
    };
    let _ = p.design;
    p.collect_packages();
    let tops: Vec<SSym<'_>> = design.top_instances().collect();
    for t in tops {
        let nm = t.name().to_string();
        if let Some(i) = p.visit(t, nm, None) {
            p.out.tops.push(i);
        }
    }
    p.collect_dpi_exports();
    p.vpi_resolve_ifc();
    // Global precision: the finest of the definitions (default 1ps).
    let prec = p
        .out
        .defs
        .iter()
        .map(|d| d.time_precision.0)
        .min()
        .unwrap_or(TimeUnit::PS.0);
    let unit = p
        .out
        .defs
        .iter()
        .map(|d| d.time_unit.0)
        .min()
        .unwrap_or(TimeUnit::PS.0);
    p.out.timescale.precision = TimeUnit(prec);
    p.out.timescale.unit = TimeUnit(unit);
    let _ = p.prec;

    let tree = InstTree {
        parent: p
            .out
            .insts
            .iter()
            .map(|i| i.parent.map(|x| x.index()))
            .collect(),
        children: p
            .out
            .insts
            .iter()
            .map(|i| i.children.iter().map(|c| c.index()).collect())
            .collect(),
        def: p.out.insts.iter().map(|i| i.def.index()).collect(),
        by_sym: p
            .inst_syms
            .iter()
            .enumerate()
            .map(|(i, s)| (s.id(), i))
            .collect(),
        by_defname: {
            let mut m: HashMap<String, Vec<usize>> = HashMap::new();
            for (i, s) in p.inst_syms.iter().enumerate() {
                if let Some(d) = s.instance_definition() {
                    m.entry(d.name().to_string()).or_default().push(i);
                }
            }
            m
        },
        name: p.inst_syms.iter().map(|s| s.name().to_string()).collect(),
    };
    {
        let used = p
            .classes
            .table
            .used
            .load(std::sync::atomic::Ordering::Relaxed);
        let four = mode.four_state;
        p.classes.define(&mut p.out, four, p.design);
        p.classes
            .table
            .used
            .store(used, std::sync::atomic::Ordering::Relaxed);
    }
    let seed_len = p.out.types.len();
    let infos = std::mem::take(&mut p.infos);
    let defs: Vec<Definition> = p.out.defs.iter().cloned().collect();
    let seed_types = p.out.types.clone();
    let pkgs = std::mem::take(&mut p.pkgs);
    let pkg_infos = std::mem::take(&mut p.pkg_infos);
    let classes = std::mem::take(&mut p.classes);
    let work = |(i, def): (usize, Definition)| -> DefOut {
        build_def(
            design,
            &infos,
            &tree,
            &pkgs,
            &classes.table,
            &classes.infos,
            i,
            def,
            seed_types.clone(),
            mode,
        )
    };
    let outs: Vec<DefOut> = if opts.parallel {
        defs.into_iter()
            .enumerate()
            .collect::<Vec<_>>()
            .into_par_iter()
            .map(work)
            .collect()
    } else {
        defs.into_iter().enumerate().map(work).collect()
    };

    // Phase 3: merge in definition order.
    let mut msgs = p.msgs;
    let mut saw_z = p.tristate;
    let mut names: BTreeMap<u32, String> = BTreeMap::new();
    let mut conns: Vec<Vec<Vec<PortBinding>>> = Vec::new();
    let mut pkg_calls: Vec<(PkgId, FuncId)> = Vec::new();
    let mut newdefs = carc_ir::IndexVec::new();
    let mut sva: Vec<carc_analyze::svastatic::StaticSite> = Vec::new();
    let mut zseeds = crate::zset::ZSeeds {
        decl: std::mem::take(&mut p.z_decl),
        procs: std::mem::take(&mut p.z_items),
        cand: std::mem::take(&mut p.z_cand),
        var_cand: std::mem::take(&mut p.z_var_cand),
        ptv_raw: Vec::new(),
    };
    for (di, o) in outs.into_iter().enumerate() {
        sva.extend(o.sva_sites.iter().map(|(item, procs, dis)| {
            carc_analyze::svastatic::StaticSite {
                def: carc_ir::id(di),
                item: *item,
                procs: procs.clone(),
                dis: *dis,
            }
        }));
        zseeds.procs.extend(o.z_lit.iter().map(|i| (di, *i)));
        zseeds
            .ptv_raw
            .extend(o.ptv.iter().map(|(h, v)| (di, h.clone(), *v)));
        let map = merge_types(&mut p.out.types, &o.types, seed_len);
        let mut def = o.def;
        remap_def(&mut def, &map, seed_len);
        newdefs.push(def);
        saw_z |= o.saw_z;
        for (obj, frag) in o.vpi_trees {
            // The assertion's generate prefix is that of the item that lists it.
            let prefix = p
                .out
                .vpi
                .items
                .iter()
                .find(|it| it.obj == obj && it.iter == vpimeta::VPI_ASSERTION)
                .map(|it| it.scope.clone())
                .unwrap_or_default();
            frag.merge(&mut p.out.vpi.objs, obj, &prefix);
        }
        msgs.extend(o.msgs);
        names.extend(o.names);
        conns.push(o.conns);
        pkg_calls.extend(o.pkg_calls);
    }
    p.out.defs = newdefs;
    // Packages (small, so serial); a package function's diagnostics count only when a
    // definition reaches it.
    if !infos.is_empty() {
        let mut outs: Vec<PkgOut> = Vec::new();
        for pi in &pkg_infos {
            outs.push(build_pkg(
                design,
                &infos,
                &tree,
                &pkgs,
                &classes.table,
                pi,
                p.out.packages[pi.id].clone(),
                seed_types.clone(),
                mode,
            ));
        }
        let mut used: HashSet<(PkgId, FuncId)> = HashSet::new();
        let mut work: Vec<(PkgId, FuncId)> = pkg_calls;
        while let Some(k) = work.pop() {
            if used.insert(k)
                && let Some(pos) = pkg_infos.iter().position(|x| x.id == k.0)
            {
                work.extend(outs[pos].func_msgs[k.1.index()].1.iter().copied());
            }
        }
        for (pi, mut o) in pkg_infos.iter().zip(outs) {
            let map = merge_types(&mut p.out.types, &o.types, seed_len);
            remap_pkg(&mut o.pkg, &map, seed_len);
            p.out.packages[pi.id] = o.pkg;
            saw_z |= o.saw_z;
            msgs.extend(o.msgs);
            names.extend(o.names);
            for (fi, (m, _)) in o.func_msgs.into_iter().enumerate() {
                if used.contains(&(pi.id, carc_ir::id(fi))) {
                    msgs.extend(m);
                }
            }
        }
    }
    // Classes (serial, like packages). Their diagnostics count only when non-class code uses a
    // class type.
    if !infos.is_empty() {
        let class_used = classes
            .table
            .used
            .load(std::sync::atomic::Ordering::Relaxed);
        msgs.extend(classes.msgs.iter().filter(|_| class_used).map(|m| Msg {
            file: m.file.clone(),
            line: m.line,
            col: m.col,
            text: m.text.clone(),
            diag: None,
        }));
        for ci in &classes.infos {
            let mut o = build_class(
                design,
                &infos,
                &tree,
                &pkgs,
                &classes.table,
                ci,
                p.out.classes[ci.id].clone(),
                seed_types.clone(),
                mode,
            );
            let map = merge_types(&mut p.out.types, &o.types, seed_len);
            remap_bodies(&mut o.class.funcs, &mut o.class.bodies, &map, seed_len);
            p.out.classes[ci.id] = o.class;
            saw_z |= o.saw_z;
            names.extend(o.names);
            if class_used {
                msgs.extend(o.msgs);
            }
        }
    }
    let np = p.out.insts.len();
    for pi in 0..np {
        let pid: carc_ir::InstId = carc_ir::id(pi);
        let pdef = p.out.insts[pid].def.index();
        let kids = p.out.insts[pid].children.clone();
        for (ci, c) in kids.into_iter().enumerate() {
            if let Some(b) = conns[pdef].get(ci) {
                p.out.insts[c].ports = b.clone();
            }
        }
    }
    for t in p.out.tops.clone() {
        let di = p.out.insts[t].def.index();
        p.out.insts[t].ports = infos[di]
            .ports
            .iter()
            .map(|&v| PortBinding::Unconnected { port: v })
            .collect();
    }
    pull_through_aliases(&mut p.out, &p.pull_ports);
    let nfiles = names.keys().next_back().map_or(0, |k| *k as usize + 1);
    let mut files = vec![String::new(); nfiles];
    for (k, v) in names {
        files[k as usize] = v;
    }
    p.out.files.files = files;
    p.out.assert_scoped = p.out.scan_assert_scoped();
    (p.out, msgs, saw_z, zseeds, sva)
}

/// A `tri0`/`tri1` net declared on a child's `inout` port pulls the net the port shares storage
/// with (IEEE 1800-2023 6.6.2 net collapse; Verilator merges the nets and keeps the pull type).
/// The alias chain is followed up to the root variable, and every plain wire on it takes the pull.
fn pull_through_aliases(d: &mut Design, pulls: &[(DefId, carc_ir::VarId, carc_ir::Resolution)]) {
    use carc_ir::{HierRoot, Resolution, VarKind};
    let walk = |d: &Design, from: carc_ir::InstId, path: &carc_ir::HierPath| {
        let mut cur = match path.root {
            HierRoot::Up(n) => {
                let mut c = from;
                for _ in 0..n {
                    c = d.insts[c].parent?;
                }
                c
            }
            HierRoot::Top(n) => *d.tops.get(n as usize)?,
        };
        for s in &path.steps {
            cur = *d.insts[cur].children.get(*s as usize)?;
        }
        Some(cur)
    };
    let mut set: Vec<(carc_ir::InstId, carc_ir::VarId, Resolution)> = Vec::new();
    for (iid, inst) in d.insts.iter_enumerated() {
        for pb in &inst.ports {
            let (PortBinding::Alias { port, .. } | PortBinding::Connect { port, .. }) = pb else {
                continue;
            };
            let Some(&(_, _, resolution)) = pulls
                .iter()
                .find(|(pd, pv, _)| *pd == inst.def && pv == port)
            else {
                continue;
            };
            // An output port's connection writes the parent's net: that net takes the pull.
            if let PortBinding::Connect { conn, .. } = pb {
                let parent = inst.parent.unwrap_or(iid);
                for v in &d.defs[d.insts[parent].def].bodies[*conn].values {
                    if let Op::Write {
                        place: carc_ir::Place::Var(tv),
                        ..
                    } = &v.op
                    {
                        set.push((parent, *tv, resolution));
                    }
                }
                continue;
            }
            let (mut ci, mut cv) = (iid, *port);
            // Climb at most the hierarchy depth.
            for _ in 0..64 {
                let Some(PortBinding::Alias { target, .. }) = d.insts[ci]
                    .ports
                    .iter()
                    .find(|b| matches!(b, PortBinding::Alias { port, .. } if *port == cv))
                else {
                    break;
                };
                let parent = d.insts[ci].parent.unwrap_or(ci);
                let Some(ti) = walk(d, parent, &target.path) else {
                    break;
                };
                (ci, cv) = (ti, target.var);
                set.push((ci, cv, resolution));
            }
        }
    }
    for (i, v, r) in set {
        let def = d.insts[i].def;
        if let VarKind::Net { resolution, .. } = &mut d.defs[def].vars[v].kind
            && *resolution == Resolution::Wire
        {
            *resolution = r;
        }
    }
}

fn remap_def(def: &mut Definition, map: &[TypeId], seed: usize) {
    remap_bodies(&mut def.funcs, &mut def.bodies, map, seed);
    // Helper variables made while lowering (sampled values, assertion state) may use types
    // first interned in this definition's table.
    for v in def.vars.iter_mut() {
        if v.ty.index() >= seed {
            v.ty = map[v.ty.index() - seed];
        }
    }
}

fn remap_pkg(pkg: &mut Package, map: &[TypeId], seed: usize) {
    remap_bodies(&mut pkg.funcs, &mut pkg.bodies, map, seed);
}

fn remap_bodies(
    funcs: &mut carc_ir::IndexVec<FuncId, Func>,
    bodies: &mut carc_ir::IndexVec<carc_ir::BodyId, Body>,
    map: &[TypeId],
    seed: usize,
) {
    let fix = |t: TypeId| -> TypeId {
        if t.index() < seed {
            t
        } else {
            map[t.index() - seed]
        }
    };
    for f in funcs.iter_mut() {
        f.ret = fix(f.ret);
    }
    for b in bodies.iter_mut() {
        for v in b.values.iter_mut() {
            v.ty = fix(v.ty);
            if let Op::New { ty, .. } = &mut v.op {
                *ty = fix(*ty);
            }
        }
        for l in b.locals.iter_mut() {
            l.ty = fix(l.ty);
        }
    }
}

/// A function's diagnostics plus the package functions it calls.
type FuncMsgs = (Vec<Msg>, Vec<(PkgId, FuncId)>);

/// Phase 2 for one definition.
#[allow(clippy::too_many_arguments)]
fn build_def<'d>(
    design: &'d sv_lang::Design,
    infos: &[DefInfo<'d>],
    tree: &InstTree,
    pkgs: &PkgTable,
    classes: &ClassTable,
    class_infos: &[crate::class::ClassInfo<'d>],
    me: usize,
    mut def: Definition,
    mut types: TypeTable,
    mode: Mode,
) -> DefOut {
    let info = &infos[me];
    let mut cx = Cx {
        design,
        all: infos,
        tree,
        pkgs,
        classes,
        class_infos,
        me,
        msgs: Vec::new(),
        locs: Locs::new(design),
        mode,
        saw_z: false,
        cov_refs: Default::default(),
        pkg_calls: Vec::new(),
        waits: Vec::new(),
        eos: Vec::new(),
        vpi_trees: Vec::new(),
        cyc_drives: Vec::new(),
        dis_clears: Vec::new(),
        async_aborts: Vec::new(),
        hoisted: Vec::new(),
        sva_p2: Vec::new(),
        sva_pend: None,
        sva_phase2: None,
        blk_written: None,
        item_idx: 0,
        sva_cur_static: false,
        sva_cur_dis: None,
        sva_chains: Vec::new(),
        deferred: Vec::new(),
        deferred_labels: Default::default(),
        cyc_applied: Default::default(),
        cyc_seq: None,
        seq_events: Vec::new(),
        drv_redirect: None,
        seq_flags: Vec::new(),
        allow_clones: true,
        clone_reqs: Vec::new(),
        ext_disables: None,
        clone_ids: std::collections::HashMap::new(),
        scope_ids: std::collections::HashMap::new(),
        ext_disabled: None,
        force_sites: Vec::new(),
        expr_events: Vec::new(),
        force_act: Default::default(),
        force_epoch: Default::default(),
        vif_pts: std::collections::HashMap::new(),
        samp: Default::default(),
        drive: None,
        in_class: false,
        item_z: false,
        proc_item: false,
        checker_reach: None,
        arm: None,
        arm_flush: None,
        checker_inst: None,
        defdis_cache: Default::default(),
        ptv: Vec::new(),
        cov: mode
            .code_cov
            .any()
            .then(|| crate::codecov::CovGen::new(mode.code_cov, me, info.body.name())),
    };
    cx.samp.enabled = true;
    cx.samp.base = def.vars.len();
    // Functions first (ids were assigned in phase 1).
    for &fs in &info.func_syms {
        let (func, body) = if fs.kind() == YK::CovergroupType {
            crate::covergroup::lower_inst_sample(&mut cx, &mut types, fs)
        } else {
            lower_func(&mut cx, &mut types, fs, None)
        };
        let bid = def.bodies.push(body);
        let mut func = func;
        func.body = bid;
        def.funcs.push(func);
    }
    fix_recursive(&mut def.funcs, &def.bodies, None);
    // Declaration initializers.
    for (vi, vs) in info.var_syms.iter().enumerate() {
        let Some(vs) = vs else { continue };
        if vs.kind() == YK::Net
            && matches!(
                def.vars[carc_ir::id::<VarId>(vi)].kind,
                VarKind::Net { .. } | VarKind::Port { .. }
            )
        {
            // A net initialised by a constant already holds it when the variable initialisers
            // run: Verilator folds the constant into its readers (t_tri_select_eqcase,
            // `wire [3:0] a = 4'b11z1; logic b = 1'bz === a[1];`). The driving process follows.
            let vid = carc_ir::id::<VarId>(vi);
            let item = info
                .items
                .iter()
                .position(|it| matches!(it, Item::NetInit(_, v) if *v == vid));
            let Some(idx) = item else { continue };
            let Some(init) = vs.initializer().filter(|i| i.constant_value().is_some()) else {
                continue;
            };
            if vs.net_delay().is_some() || !crate::prim::pair_is_default(&vs.net_drive_strength()) {
                continue;
            }
            let ty = info.var_ty[vi];
            let saw_z = cx.saw_z;
            cx.item_z = mode.z.is_none_or(|z| z.procs.contains(&(me, idx)));
            let b = BodyBuilder::new(&mut types);
            let mut lw = Lower::new(&mut cx, b);
            lw.expr4 = lw.cx.expr4_item();
            let v = lw.expr(init);
            lw.expr4 = false;
            let v = lw.fit(v, ty);
            lw.b.ret(Some(v));
            let body = lw.b.finish();
            cx.item_z = false;
            cx.saw_z = saw_z;
            def.vars[vid].init = Some(def.bodies.push(body));
            continue;
        }
        let Some(init) = vs
            .initializer()
            .or_else(|| info.port_inits.get(&carc_ir::id::<VarId>(vi)).copied())
        else {
            let ty = info.var_ty[vi];
            // A free checker variable without an initialiser starts random (17.7.2).
            if info.free_vars.contains_key(&carc_ir::id::<VarId>(vi))
                && let Some(body) = crate::checker::random_init(&mut cx, &mut types, ty)
            {
                def.vars[carc_ir::id::<VarId>(vi)].init = Some(def.bodies.push(body));
                continue;
            }
            // An unpacked struct whose members have default values (7.2.2: `bit [3:0] lo = c;`)
            // starts with them.
            if let Some(body) = struct_member_defaults(&mut cx, &mut types, *vs, ty) {
                def.vars[carc_ir::id::<VarId>(vi)].init = Some(def.bodies.push(body));
            }
            continue;
        };
        let ty = info.var_ty[vi];
        cx.item_z = mode.z.is_none_or(|z| z.inits.contains(&(me, vi)));
        let b = BodyBuilder::new(&mut types);
        let mut lw = Lower::new(&mut cx, b);
        lw.expr4 = lw.cx.expr4_item();
        let v = if info.ev_base.contains_key(&carc_ir::id::<VarId>(vi)) {
            // a dynamic event starts as a reference to the object of `init` (or `null`)
            let mut x = init;
            while x.kind() == sv_lang_kinds::ExpressionKind::Conversion {
                match x.operands().first().copied().or_else(|| x.operand()) {
                    Some(y) => x = y,
                    None => break,
                }
            }
            let obj = lw.ev_value(x).unwrap_or_else(|| lw.expr(init));
            let one = lw.b.uint(32, 1);
            lw.b.bin(carc_ir::BinOp::Add, obj, one)
        } else {
            lw.expr(init)
        };
        lw.expr4 = false;
        let v = lw.fit(v, ty);
        // Line coverage counts a module variable's initialiser as an `initial` block.
        if vs.parent().is_some_and(|p| p.id() == info.body.id())
            && let Some(g) = lw.cx.cov.as_mut()
        {
            g.var_init(lw.cx.design, init.source_range());
            lw.cov_site(crate::codecov::SiteKind::VarInit, init.source_range(), 0);
        }
        lw.b.ret(Some(v));
        let body = lw.b.finish();
        cx.item_z = false;
        let bid = def.bodies.push(body);
        def.vars[carc_ir::id::<VarId>(vi)].init = Some(bid);
    }
    // Processes.
    let mut z_lit = Vec::new();
    // Static concurrent assertions: item and the processes of the family (`svastatic`).
    let mut sva_sites: Vec<(usize, Vec<carc_ir::ProcId>, Option<VarId>)> = Vec::new();
    for (idx, it) in info.items.iter().enumerate() {
        cx.item_z = mode.z.is_none_or(|z| z.procs.contains(&(me, idx)));
        cx.proc_item = matches!(it, Item::Proc(_));
        let saw_before = std::mem::replace(&mut cx.saw_z, false);
        cx.drv_redirect = info.user_drv.get(&idx).cloned();
        cx.item_idx = idx;
        cx.sva_cur_static = false;
        cx.sva_cur_dis = None;
        let (kind, mut sens, mut body) = lower_item(&mut cx, &mut types, it);
        cx.drv_redirect = None;
        if std::mem::take(&mut cx.sva_cur_static) {
            sva_sites.push((
                idx,
                vec![carc_ir::id::<carc_ir::ProcId>(def.procs.len())],
                cx.sva_cur_dis.take(),
            ));
        }
        if kind == ProcKind::Always
            && matches!(sens, Sensitivity::Implicit)
            && !cx.mode.legacy_star_init
            && let Some(ev) = star_change_event(&def, &types, &body)
        {
            // LRM 9.2.2.2.2: unlike `always_comb`, `always @*` does not run at time 0; it is
            // `always @(everything it reads)`.
            sens = Sensitivity::Explicit(ev);
            body.no_time0 = true;
        } else if kind == ProcKind::Always
            && matches!(sens, Sensitivity::Implicit)
            && cx.mode.lrm_strict
            && star_without_callee_reads(&def, &mut body)
        {
            sens = Sensitivity::None;
        }
        if matches!(
            it,
            Item::Cont(_)
                | Item::NetInit(..)
                | Item::Gate(..)
                | Item::Udp(..)
                | Item::UdpOut(..)
                | Item::CheckerOut(..)
        ) && !cx.info().net_ext.is_empty()
        {
            switch::redirect_writes(&mut body, &cx.info().net_ext);
        }
        if cx.saw_z
            && matches!(
                it,
                Item::Cont(_) | Item::NetInit(..) | Item::Gate(..) | Item::Udp(..)
            )
        {
            z_lit.push(idx);
        }
        cx.saw_z |= saw_before;
        cx.item_z = false;
        cx.proc_item = false;
        let bid = def.bodies.push(body);
        if let Some(d) = cx.drive.take() {
            def.drives.push((carc_ir::id(def.procs.len()), d));
        }
        def.procs.push(Process {
            kind,
            sens,
            body: bid,
            loc: SrcLoc::NONE,
        });
        for (ev, body2) in std::mem::take(&mut cx.sva_p2) {
            let bid2 = def.bodies.push(body2);
            def.procs.push(Process {
                kind: ProcKind::Reactive,
                sens: Sensitivity::Explicit(ev),
                body: bid2,
                loc: SrcLoc::NONE,
            });
        }
    }
    lower_seq_events(&mut cx, &mut types, &mut def);
    // Expressions used as events: a process that keeps a hidden variable equal to each.
    for (v, e) in std::mem::take(&mut cx.expr_events) {
        let b = BodyBuilder::new(&mut types);
        let mut lw = Lower::new(&mut cx, b);
        lw.lower_expr_event(v, e);
        let body = lw.b.finish();
        let bid = def.bodies.push(body);
        def.procs.push(Process {
            kind: ProcKind::AlwaysComb,
            sens: Sensitivity::Implicit,
            body: bid,
            loc: SrcLoc::NONE,
        });
    }
    // Deferred assertions: reports mature in the Reactive region (`final`: Postponed).
    for site in std::mem::take(&mut cx.deferred) {
        let b = BodyBuilder::new(&mut types);
        let mut lw = Lower::new(&mut cx, b);
        let (kind, sens) = if site.is_final {
            (ProcKind::Postponed, Sensitivity::None)
        } else {
            let ev = carc_ir::EventExpr {
                terms: vec![carc_ir::EventTerm {
                    edge: carc_ir::Edge::Change,
                    place: carc_ir::Place::Var(site.gen_var),
                    iff: None,
                }],
            };
            (ProcKind::Reactive, Sensitivity::Explicit(ev))
        };
        lw.lower_deferred_report(site);
        let body = lw.b.finish();
        let bid = def.bodies.push(body);
        def.procs.push(Process {
            kind,
            sens,
            body: bid,
            loc: SrcLoc::NONE,
        });
    }
    // `expect` statements continue after the Observed region (16.17): a Reactive process per
    // statement answers the expecting process's request.
    for (req, ack) in std::mem::take(&mut cx.samp.expect_hops) {
        let b = BodyBuilder::new(&mut types);
        let mut lw = Lower::new(&mut cx, b);
        let bt: carc_ir::TypeId = lw.b.types().bits(1, false, false);
        let cur = lw.b.read(carc_ir::Place::Var(ack), bt);
        let nxt = lw.b.un(carc_ir::UnOp::Not, cur);
        lw.b.write(carc_ir::Place::Var(ack), nxt, carc_ir::WriteKind::Blocking);
        lw.b.ret(None);
        let body = lw.b.finish();
        let bid = def.bodies.push(body);
        let ev = carc_ir::EventExpr {
            terms: vec![carc_ir::EventTerm {
                edge: carc_ir::Edge::Change,
                place: carc_ir::Place::Var(req),
                iff: None,
            }],
        };
        def.procs.push(Process {
            kind: ProcKind::Reactive,
            sens: Sensitivity::Explicit(ev),
            body: bid,
            loc: SrcLoc::NONE,
        });
    }
    // `force`/`assign` sites that keep following their expression (force.rs).
    for site in std::mem::take(&mut cx.force_sites) {
        let b = BodyBuilder::new(&mut types);
        let mut lw = Lower::new(&mut cx, b);
        lw.lower_force_site(site);
        let body = lw.b.finish();
        let bid = def.bodies.push(body);
        def.procs.push(Process {
            kind: ProcKind::Always,
            sens: Sensitivity::Implicit,
            body: bid,
            loc: SrcLoc::NONE,
        });
    }
    // `disable iff` of concurrent assertions: clear the attempts when the condition holds, at
    // any time.
    for dc in std::mem::take(&mut cx.dis_clears) {
        let b = BodyBuilder::new(&mut types);
        let mut lw = Lower::new(&mut cx, b);
        lw.lower_disable_clear(dc);
        let body = lw.b.finish();
        let bid = def.bodies.push(body);
        def.procs.push(Process {
            kind: ProcKind::Always,
            sens: Sensitivity::Implicit,
            body: bid,
            loc: SrcLoc::NONE,
        });
    }
    // Concurrent assertions in procedural code that has no clock (an `initial` block, an
    // `always` with delays): a clocked process of their own starts one attempt at the first tick
    // after the statement was reached (16.14.6).
    for h in std::mem::take(&mut cx.hoisted) {
        cx.arm = Some(h.arm);
        cx.arm_flush = h.flush;
        cx.checker_reach = None;
        let b = BodyBuilder::new(&mut types);
        let mut lw = Lower::new(&mut cx, b);
        lw.expr4 = lw.cx.expr4_item();
        lw.clock = Some(h.clock.clone());
        lw.concurrent_assert(h.stmt);
        lw.b.ret(None);
        let body = lw.b.finish();
        cx.arm = None;
        cx.arm_flush = None;
        let bid = def.bodies.push(body);
        def.procs.push(Process {
            kind: if cx.lrm_assertions() {
                ProcKind::Reactive
            } else {
                ProcKind::Always
            },
            sens: Sensitivity::Explicit(h.clock),
            body: bid,
            loc: SrcLoc::NONE,
        });
    }
    // Asynchronous `accept_on` / `reject_on`: a process per condition drops the live attempts.
    for ab in std::mem::take(&mut cx.async_aborts) {
        let b = BodyBuilder::new(&mut types);
        let mut lw = Lower::new(&mut cx, b);
        lw.lower_async_abort(ab);
        let body = lw.b.finish();
        let bid = def.bodies.push(body);
        def.procs.push(Process {
            kind: ProcKind::Always,
            sens: Sensitivity::Implicit,
            body: bid,
            loc: SrcLoc::NONE,
        });
    }
    // Cycle-delayed clocking drives: a process per site applies the ones that mature at each
    // clocking event.
    for cd in std::mem::take(&mut cx.cyc_drives) {
        let b = BodyBuilder::new(&mut types);
        let mut lw = Lower::new(&mut cx, b);
        let sens = lw.lower_cycle_drive(cd);
        let body = lw.b.finish();
        let bid = def.bodies.push(body);
        def.procs.push(Process {
            kind: ProcKind::Reactive,
            sens: sens.map_or(Sensitivity::None, Sensitivity::Explicit),
            body: bid,
            loc: SrcLoc::NONE,
        });
    }
    // Strong properties report the attempts still open at the end of the simulation.
    for eos in std::mem::take(&mut cx.eos) {
        let b = BodyBuilder::new(&mut types);
        let mut lw = Lower::new(&mut cx, b);
        lw.lower_eos_final(eos);
        let body = lw.b.finish();
        let bid = def.bodies.push(body);
        def.procs.push(Process {
            kind: ProcKind::Final,
            sens: Sensitivity::None,
            body: bid,
            loc: SrcLoc::NONE,
        });
    }
    // Initial value of the state of sequential UDPs.
    for (v, c) in &info.udp_init {
        let ty = info.var_ty[v.index()];
        let b = BodyBuilder::new(&mut types);
        let mut lw = Lower::new(&mut cx, b);
        let k = lw.b.konst(ty, carc_ir::Const::Bits(c.clone()));
        lw.b.ret(Some(k));
        let body = lw.b.finish();
        let bid = def.bodies.push(body);
        def.vars[*v].init = Some(bid);
    }
    // Port connections for each child.
    let mut conns = Vec::new();
    for (ci, child) in info.children.iter().enumerate() {
        conns.push(lower_conns(&mut cx, &mut types, &mut def, ci, child));
    }
    // Subroutine clones for by-reference arguments; a clone may request more.
    let mut ci = 0;
    while ci < cx.clone_reqs.len() {
        let req = cx.clone_reqs[ci].clone();
        // a class method: its class as the method context (`this` is the leading parameter)
        let stub = req
            .sym
            .parent()
            .filter(|p| p.kind() == YK::ClassType)
            .and_then(|p| {
                let (&id, &ty) = (cx.classes.id.get(&p.id())?, cx.classes.ty.get(&p.id())?);
                Some(crate::class::ClassInfo {
                    id,
                    sym: p,
                    ty,
                    props: Vec::new(),
                    statics: Vec::new(),
                    methods: Vec::new(),
                    covergroups: Vec::new(),
                    rand_fn: None,
                })
            });
        let mcx = stub.as_ref().map(|info| crate::class::MethodCx {
            info,
            is_ctor: false,
        });
        let (mut func, body) =
            lower_func_ex(&mut cx, &mut types, req.sym, mcx.as_ref(), Some(&req));
        func.body = def.bodies.push(body);
        let id = def.funcs.push(func);
        debug_assert_eq!(id, req.id);
        ci += 1;
    }
    // `wait (seq.triggered)` conditions are lowered here and may make helper variables and
    // sequence events, so this comes before the helper variables are added to the definition.
    finish_waits(
        &mut cx,
        &mut types,
        &mut def.bodies,
        def.procs.as_mut_slice(),
    );
    lower_seq_events(&mut cx, &mut types, &mut def);
    crate::sampled::finish_samples(&mut cx, &mut types, &mut def);
    for (owner, p) in std::mem::take(&mut cx.sva_chains) {
        if let Some(s) = sva_sites.iter_mut().find(|s| s.0 == owner) {
            s.1.push(p);
        }
    }
    crate::codecov::finish(&mut cx, &mut types, &mut def, me, tree);
    let ptv = std::mem::take(&mut cx.ptv);
    DefOut {
        vpi_trees: std::mem::take(&mut cx.vpi_trees),
        sva_sites,
        def,
        types,
        conns,
        names: std::mem::take(&mut cx.locs.names),
        saw_z: cx.saw_z,
        z_lit,
        ptv,
        pkg_calls: std::mem::take(&mut cx.pkg_calls),
        msgs: cx.msgs,
    }
}

/// The initialiser body of a variable of an unpacked struct type with default member values:
/// the struct with each such member set, the others at their type's default.
fn struct_member_defaults<'d>(
    cx: &mut Cx<'_, 'd>,
    types: &mut TypeTable,
    vs: SSym<'d>,
    ty: carc_ir::TypeId,
) -> Option<carc_ir::Body> {
    let st = vs.declared_type().or_else(|| vs.value_type())?.canonical();
    let fields: Vec<SSym<'d>> = st.fields().collect();
    if !fields.iter().any(|f| f.initializer().is_some()) {
        return None;
    }
    let carc_ir::Type::Struct { fields: ir_fields } = types.get(ty).clone() else {
        return None;
    };
    if ir_fields.len() != fields.len() {
        return None;
    }
    let b = BodyBuilder::new(types);
    let mut lw = Lower::new(cx, b);
    let tmp = lw.b.local("$sinit", ty);
    for (i, f) in fields.iter().enumerate() {
        let Some(init) = f.initializer() else {
            continue;
        };
        let v = lw.expr(init);
        let v = lw.fit(v, ir_fields[i].1);
        let p = Place::Field(Box::new(Place::Local(tmp)), i as u32);
        lw.b.write(p, v, WriteKind::Blocking);
    }
    let v = lw.b.read(Place::Local(tmp), ty);
    lw.b.ret(Some(v));
    Some(lw.b.finish())
}

/// Build the condition bodies of the `wait (cond)` statements lowered into `bodies` and point
/// their terminators at them. A condition body has no access to the waiting thread's locals, so
/// a condition naming one is reported.
pub(crate) fn finish_waits<'d>(
    cx: &mut Cx<'_, 'd>,
    types: &mut TypeTable,
    bodies: &mut carc_ir::IndexVec<carc_ir::BodyId, carc_ir::Body>,
    procs: &mut [carc_ir::Process],
) {
    use crate::expr::WAIT_BODY_BASE;
    let pending = std::mem::take(&mut cx.waits);
    if pending.is_empty() {
        return;
    }
    let mut ids = Vec::new();
    for cond in pending {
        let b = BodyBuilder::new(types);
        let mut lw = Lower::new(cx, b);
        let v = lw.expr(cond);
        let v = lw.cond_bit(v);
        lw.b.ret(Some(v));
        let body = lw.b.finish();
        if !body.locals.is_empty() {
            cx.unsup(cond.source_range(), "wait on a local variable");
        }
        ids.push(bodies.push(body));
    }
    // the `iff` guards of the leading event controls of `always` blocks
    for p in procs.iter_mut() {
        if let Sensitivity::Explicit(e) = &mut p.sens {
            for t in &mut e.terms {
                if let Some(b) = &mut t.iff
                    && b.index() >= WAIT_BODY_BASE
                {
                    *b = ids[b.index() - WAIT_BODY_BASE];
                }
            }
        }
    }
    for body in bodies.iter_mut() {
        for blk in body.blocks.iter_mut() {
            if let carc_ir::Terminator::WaitCond { cond_body, .. } = &mut blk.term {
                let k = cond_body.index();
                if k >= WAIT_BODY_BASE {
                    *cond_body = ids[k - WAIT_BODY_BASE];
                }
            }
            // the `iff` guards of event controls are bodies of the same kind
            if let carc_ir::Terminator::Wait { event, .. } = &mut blk.term {
                for t in &mut event.terms {
                    if let Some(b) = &mut t.iff
                        && b.index() >= WAIT_BODY_BASE
                    {
                        *b = ids[b.index() - WAIT_BODY_BASE];
                    }
                }
            }
        }
    }
}

/// Sequence events: a process that matches the sequence at its clock and triggers the event.
fn lower_seq_events<'d>(cx: &mut Cx<'_, 'd>, types: &mut TypeTable, def: &mut Definition) {
    for (ev, e) in std::mem::take(&mut cx.seq_events) {
        let b = BodyBuilder::new(types);
        let mut lw = Lower::new(cx, b);
        let sens = lw.lower_seq_event(ev, e);
        let body = lw.b.finish();
        let bid = def.bodies.push(body);
        def.procs.push(Process {
            kind: ProcKind::Always,
            sens: sens.map_or(Sensitivity::None, Sensitivity::Explicit),
            body: bid,
            loc: SrcLoc::NONE,
        });
    }
}

/// Verilator gives the arguments of a recursive subroutine that cannot suspend one copy per
/// call (the LRM's static storage would share them between the recursion levels).
fn fix_recursive(
    funcs: &mut carc_ir::IndexVec<FuncId, Func>,
    bodies: &carc_ir::IndexVec<carc_ir::BodyId, Body>,
    pkg: Option<PkgId>,
) {
    for fi in 0..funcs.len() {
        let f = &funcs[carc_ir::id::<FuncId>(fi)];
        if f.lifetime != Lifetime::Static {
            continue;
        }
        let body = &bodies[f.body];
        let recursive = body.values.iter().any(|v| match &v.op {
            Op::Call {
                callee: carc_ir::Callee::Func(g),
                ..
            } => pkg.is_none() && g.index() == fi,
            Op::Call {
                callee: carc_ir::Callee::Pkg(p, g),
                ..
            } => Some(*p) == pkg && g.index() == fi,
            _ => false,
        });
        if recursive && !body.may_suspend() {
            funcs[carc_ir::id::<FuncId>(fi)].lifetime = Lifetime::Automatic;
        }
    }
}

/// Phase 2 for one package: functions, tasks and variable initialisers.
#[allow(clippy::too_many_arguments)]
fn build_pkg<'d>(
    design: &'d sv_lang::Design,
    infos: &[DefInfo<'d>],
    tree: &InstTree,
    pkgs: &PkgTable,
    classes: &ClassTable,
    pi: &PkgInfo<'d>,
    mut pkg: Package,
    mut types: TypeTable,
    mode: Mode,
) -> PkgOut {
    let mut cx = Cx {
        design,
        all: infos,
        tree,
        pkgs,
        classes,
        class_infos: &[],
        // Only used for definition-scope lookups, which never match a package symbol.
        me: 0,
        msgs: Vec::new(),
        locs: Locs::new(design),
        mode,
        saw_z: false,
        cov_refs: Default::default(),
        pkg_calls: Vec::new(),
        scope_ids: std::collections::HashMap::new(),
        ext_disabled: None,
        force_sites: Vec::new(),
        expr_events: Vec::new(),
        force_act: Default::default(),
        force_epoch: Default::default(),
        vif_pts: std::collections::HashMap::new(),
        waits: Vec::new(),
        eos: Vec::new(),
        vpi_trees: Vec::new(),
        cyc_drives: Vec::new(),
        dis_clears: Vec::new(),
        async_aborts: Vec::new(),
        hoisted: Vec::new(),
        sva_p2: Vec::new(),
        sva_pend: None,
        sva_phase2: None,
        blk_written: None,
        item_idx: 0,
        sva_cur_static: false,
        sva_cur_dis: None,
        sva_chains: Vec::new(),
        deferred: Vec::new(),
        deferred_labels: Default::default(),
        cyc_applied: Default::default(),
        cyc_seq: None,
        seq_events: Vec::new(),
        drv_redirect: None,
        seq_flags: Vec::new(),
        allow_clones: false,
        clone_reqs: Vec::new(),
        ext_disables: None,
        clone_ids: std::collections::HashMap::new(),
        samp: Default::default(),
        drive: None,
        in_class: false,
        item_z: false,
        proc_item: false,
        checker_reach: None,
        arm: None,
        arm_flush: None,
        checker_inst: None,
        defdis_cache: Default::default(),
        ptv: Vec::new(),
        cov: None,
    };
    let mut func_msgs = Vec::new();
    for &fs in &pi.funcs {
        let (m0, c0) = (
            std::mem::take(&mut cx.msgs),
            std::mem::take(&mut cx.pkg_calls),
        );
        let (mut func, body) = lower_func(&mut cx, &mut types, fs, None);
        func.body = pkg.bodies.push(body);
        pkg.funcs.push(func);
        func_msgs.push((
            std::mem::replace(&mut cx.msgs, m0),
            std::mem::replace(&mut cx.pkg_calls, c0),
        ));
    }
    fix_recursive(&mut pkg.funcs, &pkg.bodies, Some(pi.id));
    for &(v, vs) in &pi.vars {
        let Some(init) = vs.initializer() else {
            continue;
        };
        let ty = pkg.vars[v].ty;
        let b = BodyBuilder::new(&mut types);
        let mut lw = Lower::new(&mut cx, b);
        let val = lw.expr(init);
        let val = lw.fit(val, ty);
        lw.b.ret(Some(val));
        let body = lw.b.finish();
        pkg.vars[v].init = Some(pkg.bodies.push(body));
    }
    finish_waits(&mut cx, &mut types, &mut pkg.bodies, &mut []);
    PkgOut {
        pkg,
        types,
        func_msgs,
        names: std::mem::take(&mut cx.locs.names),
        saw_z: cx.saw_z,
        msgs: cx.msgs,
    }
}

pub(crate) fn lower_func<'d>(
    cx: &mut Cx<'_, 'd>,
    types: &mut TypeTable,
    sym: SSym<'d>,
    mcx: Option<&MethodCx<'_, 'd>>,
) -> (Func, Body) {
    lower_func_ex(cx, types, sym, mcx, None)
}

/// `lower_func`, or with `clone` the copy of the subroutine that takes the places bound to its
/// `ref` formals (`Cx::allow_clones`) as leading parameters.
pub(crate) fn lower_func_ex<'d>(
    cx: &mut Cx<'_, 'd>,
    types: &mut TypeTable,
    sym: SSym<'d>,
    mcx: Option<&MethodCx<'_, 'd>>,
    clone: Option<&crate::expr::CloneReq<'d>>,
) -> (Func, Body) {
    let span_loc = SrcLoc::NONE;
    let kind = match sym.subroutine_kind() {
        Some(sv_lang::SubroutineKind::Task) => FuncKind::Task,
        _ => FuncKind::Function,
    };
    let lifetime = match sym.subroutine_default_lifetime() {
        Some(sv_lang::VariableLifetime::Automatic) => Lifetime::Automatic,
        _ => Lifetime::Static,
    };
    let ret_t = sym.subroutine_return_type();
    let ret_ty = match ret_t
        .as_ref()
        .map(|t| lower_type(types, t, cx.mode.four_state, cx.classes))
    {
        Some(Ok(t)) => t,
        Some(Err(m)) => {
            cx.msgs.push(Msg {
                file: String::new(),
                line: 0,
                col: 0,
                text: format!(
                    "Unsupported in carcilator: return type of '{}': {m}",
                    sym.name()
                ),
                diag: None,
            });
            types.void()
        }
        None => types.void(),
    };
    let void_ty = types.void();
    let b = BodyBuilder::new(types);
    let mut lw = Lower::new(cx, b);
    lw.func_sym = Some(sym.id());
    lw.func_symbol = Some(sym);
    // `%m` in a subroutine names it: `top.u.f` in a module, the declaration path for a package
    // function or class method (`p.f`, `$unit.C.m`), which no instance prefixes.
    match sym.parent().map(|p| p.kind()) {
        Some(YK::Package | YK::ClassType | YK::CompilationUnit) => {
            let path = sym.hierarchical_path().replace("::", ".");
            // A class or function declared in the compilation unit is `$unit.C` (a package is
            // never in it).
            let in_unit = sym
                .parent()
                .is_some_and(|c| c.kind() == YK::CompilationUnit)
                || (sym.parent().is_some_and(|c| c.kind() == YK::ClassType)
                    && sym.parent().and_then(|c| c.parent()).map(|u| u.kind())
                        == Some(YK::CompilationUnit));
            let path = if sym
                .parent()
                .is_some_and(|c| c.kind() == YK::CompilationUnit)
            {
                sym.name().to_string()
            } else {
                path
            };
            let prefix = lw.cx.mode.model_prefix;
            lw.m_base = Some(if in_unit {
                format!("{prefix}$unit.{path}")
            } else {
                format!("{prefix}{path}")
            });
        }
        _ => lw.m_path.push(sym.name().to_string()),
    }
    if let Some(m) = mcx {
        lw.cur_class = Some(m.info.id);
        lw.cur_class_sym = Some(m.info.sym);
        if let Some(tv) = sym.subroutine_this_var() {
            let l = lw.b.param("this", m.info.ty, ArgDir::Input);
            lw.this = Some((l, m.info.ty));
            lw.locals.insert(tv.id(), (l, m.info.ty));
        }
    }
    let mut hole_locals = Vec::new();
    if let Some(cr) = clone {
        for (k, ty) in cr.hole_tys.iter().enumerate() {
            hole_locals.push((lw.b.param(&format!("$ref{k}"), *ty, ArgDir::Input), *ty));
        }
    }
    let mut bound: Vec<(SymbolId, TypeId)> = Vec::new();
    for a in sym.subroutine_arguments() {
        let Some(t) = a.declared_type().or_else(|| a.value_type()) else {
            continue;
        };
        let ty = match lw.lty(&t) {
            Ok(t) => t,
            Err(m) => {
                lw.cx.msgs.push(Msg {
                    file: String::new(),
                    line: 0,
                    col: 0,
                    text: format!("Unsupported in carcilator: argument '{}': {m}", a.name()),
                    diag: None,
                });
                continue;
            }
        };
        if clone.is_some_and(|cr| cr.binds.iter().any(|(s, _)| *s == a.id())) {
            bound.push((a.id(), ty));
            continue;
        }
        let dir = match a.formal_argument_direction() {
            sv_lang::ArgumentDirection::In => ArgDir::Input,
            sv_lang::ArgumentDirection::Out => ArgDir::Output,
            sv_lang::ArgumentDirection::InOut => ArgDir::Inout,
            sv_lang::ArgumentDirection::Ref => ArgDir::Ref,
        };
        let l = lw.b.param(a.name(), ty, dir);
        lw.locals.insert(a.id(), (l, ty));
    }
    if let Some(cr) = clone {
        // The places the caller named: their address values arrive as the leading parameters.
        let holes: Vec<carc_ir::ValueId> = hole_locals
            .iter()
            .map(|(l, ty)| lw.b.read(Place::Local(*l), *ty))
            .collect();
        for (formal, tmpl) in &cr.binds {
            let mut p = tmpl.clone();
            p.values_mut(&mut |v| *v = holes[v.index()]);
            if let Some((_, ty)) = bound.iter().find(|(s, _)| s == formal) {
                lw.ref_alias.insert(formal.clone(), (p, *ty));
            }
        }
    }
    let has_ret = ret_ty != void_ty;
    if has_ret {
        let l = lw.b.local(sym.name(), ret_ty);
        lw.ret = Some((l, ret_ty));
        if let Some(rv) = sym.subroutine_return_val_var() {
            lw.locals.insert(rv.id(), (l, ret_ty));
        }
    }
    let exit = lw.b.new_block();
    lw.exit_blk = Some(exit);
    if let Some(m) = mcx.filter(|m| m.is_ctor) {
        if sym.body().is_some_and(starts_with_super_new) {
            lw.pending_inits = Some(m.info.props.clone());
        } else {
            lw.ctor_prologue(m.info);
        }
    }
    // Locals declared in the subroutine's own scope take their initialisers on each call.
    lw.block_inits(sym);
    if mcx.is_none() && clone.is_none() {
        lw.cov_block_events(sym, true);
    }
    if let Some(st) = sym.body() {
        if mcx.is_none()
            && let Some(g) = lw.cx.cov.as_mut()
        {
            let d = lw.cx.design;
            let p = g.pos_of(d, sym);
            g.procedure(d, p, st, crate::codecov::SiteKind::FuncEnd);
        }
        lw.stmt(st);
        if !lw.terminated {
            lw.cov_site(crate::codecov::SiteKind::FuncEnd, st.source_range(), 0);
        }
    }
    if !lw.terminated {
        lw.b.jump(exit);
    }
    lw.b.switch_to(exit);
    if mcx.is_none() && clone.is_none() {
        lw.cov_block_events(sym, false);
    }
    if let Some((l, t)) = lw.ret {
        let v = lw.b.read(Place::Local(l), t);
        lw.b.ret(Some(v));
    } else {
        lw.b.ret(None);
    }
    let body = lw.b.finish();
    (
        Func {
            name: Symbol::new(sym.name()),
            kind,
            ret: ret_ty,
            lifetime,
            body: carc_ir::id(0),
            loc: span_loc,
        },
        body,
    )
}

fn lower_item<'d>(
    cx: &mut Cx<'_, 'd>,
    types: &mut TypeTable,
    it: &Item<'d>,
) -> (ProcKind, Sensitivity, Body) {
    match *it {
        Item::Cont(s) => {
            let b = BodyBuilder::new(types);
            let mut lw = Lower::new(cx, b);
            let ds = s.continuous_assign_drive_strength();
            if !crate::prim::pair_is_default(&ds) {
                lw.cx.drive = Some(crate::prim::drive_of(&ds));
            }
            if let Some((sid, hv)) = lw.cx.drv_redirect.clone() {
                // a driver of a user-nettype net with a resolution function writes its own variable
                let hty = lw.cx.info().var_ty[hv.index()];
                lw.ref_alias.insert(sid, (Place::Var(hv), hty));
            }
            if let Some(a) = s.continuous_assign_assignment() {
                if let Some(g) = lw.cx.cov.as_mut()
                    && let Some(rhs) = a.operands().get(1).copied()
                {
                    g.cont_assign(lw.cx.design, rhs);
                }
                lw.cont_assign(a, s.continuous_assign_delay());
            }
            lw.b.ret(None);
            (ProcKind::ContAssign, Sensitivity::Implicit, lw.b.finish())
        }
        Item::NetInit(s, v) => {
            let b = BodyBuilder::new(types);
            let mut lw = Lower::new(cx, b);
            let ds = s.net_drive_strength();
            if !crate::prim::pair_is_default(&ds) {
                lw.cx.drive = Some(crate::prim::drive_of(&ds));
            }
            let port_init = lw.cx.info().port_inits.get(&v).copied();
            if let Some(init) = s.initializer().or(port_init) {
                if let Some(d) = s.net_delay() {
                    lw.net_delay = lw.delay_amount_of(d, init.source_range());
                    lw.net_delays = lw.delay_list_of(d);
                }
                let ty = lw.cx.info().var_ty[v.index()];
                lw.expr4 = lw.cx.expr4_item();
                let val = lw.expr(init);
                lw.expr4 = false;
                let val = lw.fit(val, ty);
                let delay = match lw.net_delays.clone() {
                    Some(list) => Some(lw.select_delay(&list, &Place::Var(v), ty, val)),
                    None => lw.net_delay,
                };
                let kind = match delay {
                    Some(delay) => WriteKind::NonBlocking { delay: Some(delay) },
                    None => WriteKind::Blocking,
                };
                let target = lw.cx.drv_redirect.as_ref().map_or(v, |(_, h)| *h);
                lw.b.write(Place::Var(target), val, kind);
            }
            lw.b.ret(None);
            (ProcKind::ContAssign, Sensitivity::Implicit, lw.b.finish())
        }
        Item::UserRes(k) => {
            let (net, f, drivers) = cx.info().user_res[k].clone();
            let mut lw = Lower::new(cx, BodyBuilder::new(types));
            lw.lower_user_res(net, f, &drivers);
            lw.b.ret(None);
            (ProcKind::ContAssign, Sensitivity::Implicit, lw.b.finish())
        }
        Item::Proc(s) => lower_proc(cx, types, s),
        Item::CheckerOut(i, k, f) => crate::checker::lower_checker_out(cx, types, i, k, f),
        Item::ClockEvent(ci) => crate::clocking::lower_clock_event(cx, types, ci),
        Item::ClockItem(ci, k) => crate::clocking::lower_clock_input(cx, types, ci, k),
        Item::ClockDrive(ci, k) => crate::clocking::lower_clock_drive(cx, types, ci, k),
        Item::ClockDelay(ci, k) => crate::clocking::lower_clock_delay(cx, types, ci, k),
        Item::Gate(i, g) => {
            let mut lw = Lower::new(cx, BodyBuilder::new(types));
            lw.lower_gate(i, g);
            lw.b.ret(None);
            (ProcKind::ContAssign, Sensitivity::Implicit, lw.b.finish())
        }
        Item::SwNet(gi, mi) => {
            let mut lw = Lower::new(cx, BodyBuilder::new(types));
            lw.lower_sw_net(gi, mi);
            lw.b.ret(None);
            (ProcKind::ContAssign, Sensitivity::Implicit, lw.b.finish())
        }
        Item::Udp(i, p) => {
            let mut lw = Lower::new(cx, BodyBuilder::new(types));
            lw.lower_udp_comb(i, p);
            lw.b.ret(None);
            (ProcKind::ContAssign, Sensitivity::Implicit, lw.b.finish())
        }
        Item::UdpState(i, p, q, prev0) => {
            let mut lw = Lower::new(cx, BodyBuilder::new(types));
            lw.lower_udp_state(i, p, q, prev0);
            lw.b.ret(None);
            (ProcKind::AlwaysComb, Sensitivity::Implicit, lw.b.finish())
        }
        Item::PathSched(k) => crate::specify::lower_path_sched(cx, types, k),
        Item::PathLand(k) => crate::specify::lower_path_land(cx, types, k),
        Item::TimingCheck(k) => crate::specify::lower_timing_check(cx, types, k),
        Item::TcCopy(k, j) => crate::specify::lower_tc_copy(cx, types, k, j),
        Item::PathPass(i) => crate::specify::lower_path_pass(cx, types, i),
        Item::TcDelay(i) => crate::specify::lower_tc_delay(cx, types, i),
        Item::UdpOut(i, q) => {
            let mut lw = Lower::new(cx, BodyBuilder::new(types));
            lw.lower_udp_out(i, q);
            lw.b.ret(None);
            (ProcKind::ContAssign, Sensitivity::Implicit, lw.b.finish())
        }
    }
}

impl<'d> Lower<'_, '_, 'd, '_> {
    /// The resolution process of a user-nettype net: `net = f('{drivers})` (LRM 6.6.7). It runs
    /// at time zero even when nothing drives the net (6.7.3).
    fn lower_user_res(&mut self, net: VarId, f: SSym<'d>, drivers: &[VarId]) {
        let ty = self.cx.info().var_ty[net.index()];
        let fid = if let Some(&fid) = self.cx.info().funcs.get(&f.id()) {
            carc_ir::Callee::Func(fid)
        } else if let Some(&(p, fid)) = self.cx.pkgs.funcs.get(&f.id()) {
            carc_ir::Callee::Pkg(p, fid)
        } else {
            self.unsup(
                Default::default(),
                &format!("resolution function '{}' of this nettype", f.name()),
            );
            return;
        };
        let places: Vec<Place> = drivers.iter().map(|d| Place::Var(*d)).collect();
        self.user_res_at(ty, Place::Var(net), &places, fid);
    }

    /// Resolve the net `target` of type `ty` from its drivers `drv`; an array of nets resolves
    /// each element on its own (LRM 6.6.7: every element is a net of the nettype).
    fn user_res_at(&mut self, ty: TypeId, target: Place, drv: &[Place], fid: carc_ir::Callee) {
        if let carc_ir::Type::Unpacked { elem, range } = self.b.types().get(ty).clone() {
            let (lo, hi) = (range.left.min(range.right), range.left.max(range.right));
            let ix = if range.left <= range.right {
                (lo..=hi).collect::<Vec<_>>()
            } else {
                (lo..=hi).rev().collect()
            };
            for i in ix {
                let iv = self.b.sint(32, i64::from(i));
                let t = Place::Index(Box::new(target.clone()), iv);
                let d: Vec<Place> = drv
                    .iter()
                    .map(|p| Place::Index(Box::new(p.clone()), iv))
                    .collect();
                self.user_res_at(elem, t, &d, fid.clone());
            }
            return;
        }
        let dty = self.b.types().intern(carc_ir::Type::Dynamic { elem: ty });
        let void = self.b.types().void();
        let arr = self.b.local("$drivers", dty);
        for d in drv {
            let v = self.b.read(d.clone(), ty);
            self.b.emit(
                void,
                Op::Agg {
                    op: carc_ir::AggOp::PushBack,
                    target: Place::Local(arr),
                    args: vec![v],
                    with: None,
                },
            );
        }
        let a = self.b.read(Place::Local(arr), dty);
        let r = self.b.emit(
            ty,
            Op::Call {
                callee: fid,
                args: vec![carc_ir::Arg::Val(a)],
            },
        );
        self.b.write(target, r, WriteKind::Blocking);
    }
}

/// The event of `always @*` (LRM 9.4.2.2, 9.2.2.2.2) written out: a change of every variable the
/// body reads (a called function's own reads are not part of it; the call's arguments are), except
/// one it assigns before anything reads it. `None` when the body suspends, reads nothing, or reads
/// a place that is no event term (a class member) or an unpacked array: the process then keeps the implicit
/// sensitivity (and its run at time 0).
fn star_change_event(
    def: &Definition,
    types: &TypeTable,
    body: &Body,
) -> Option<carc_ir::EventExpr> {
    use carc_ir::{Edge, EventExpr, EventTerm};
    if body.may_suspend() {
        return None;
    }
    let skip = body.written_first_vars();
    let mut places: Vec<Place> = Vec::new();
    for v in body.values.iter() {
        if let Op::Read(p) | Op::Triggered(p) = &v.op {
            match p.root() {
                Some(Place::Var(x)) if skip.contains(x) => {}
                // an unpacked array keeps the implicit event: the engines watch its elements one by
                // one there (a change event on the whole array loops under static writers)
                Some(Place::Var(x))
                    if matches!(types.get(def.vars[*x].ty), carc_ir::Type::Unpacked { .. }) =>
                {
                    return None;
                }
                Some(r @ (Place::Var(_) | Place::Hier(..) | Place::Pkg(..))) => {
                    if !places.contains(r) {
                        places.push(r.clone());
                    }
                }
                Some(Place::Local(_)) => {}
                _ => return None,
            }
        }
    }
    if places.is_empty() {
        return None;
    }
    let key = |p: &Place| match p {
        Place::Var(v) => (0, 0, v.index()),
        Place::Hier(_, v) => (1, 0, v.index()),
        Place::Pkg(k, v) => (2, k.index(), v.index()),
        _ => (3, 0, 0),
    };
    places.sort_by_key(key);
    Some(EventExpr {
        terms: places
            .into_iter()
            .map(|place| EventTerm {
                edge: Edge::Change,
                place,
                iff: None,
            })
            .collect(),
    })
}

/// LRM 9.4.2.2: `always @*` is sensitive to what its own statements read, not to what a function
/// it calls reads (only the call's arguments count). Where a called function reads state outside
/// itself, the process becomes a loop that runs the body and then waits for a change of the
/// variables the body itself reads; time zero still runs it once, as for every `@*` here. `true`:
/// the body was rewritten (the caller drops the implicit sensitivity). Bodies without such a call
/// stay as they are.
fn star_without_callee_reads(def: &Definition, body: &mut Body) -> bool {
    use carc_ir::{Callee, Edge, EventExpr, EventTerm, Terminator};
    if body.may_suspend() {
        return false;
    }
    // does a function read module state (transitively)?
    fn reads_state(def: &Definition, f: FuncId, seen: &mut Vec<FuncId>) -> bool {
        if seen.contains(&f) {
            return false;
        }
        seen.push(f);
        let b = &def.bodies[def.funcs[f].body];
        b.values.iter().any(|v| match &v.op {
            Op::Read(p) | Op::Triggered(p) => !matches!(p.root(), Some(Place::Local(_)) | None),
            Op::Call {
                callee: Callee::Func(g),
                ..
            } => reads_state(def, *g, seen),
            _ => false,
        })
    }
    let mut impure = false;
    for v in body.values.iter() {
        if let Op::Call { callee, .. } = &v.op {
            match callee {
                Callee::Func(f) => impure |= reads_state(def, *f, &mut Vec::new()),
                // a call this rewrite cannot see into: leave the process alone
                _ => return false,
            }
        }
    }
    if !impure {
        return false;
    }
    let skip = body.written_first_vars();
    let mut vars: Vec<VarId> = Vec::new();
    for v in body.values.iter() {
        if let Op::Read(p) | Op::Triggered(p) = &v.op {
            match p.root() {
                Some(Place::Var(x)) => {
                    if !skip.contains(x) && !vars.contains(x) {
                        vars.push(*x);
                    }
                }
                Some(Place::Local(_)) => {}
                _ => return false,
            }
        }
    }
    if vars.is_empty() {
        return false;
    }
    vars.sort_by_key(|v| v.index());
    let event = EventExpr {
        terms: vars
            .into_iter()
            .map(|v| EventTerm {
                edge: Edge::Change,
                place: Place::Var(v),
                iff: None,
            })
            .collect(),
    };
    let entry = body.entry;
    for blk in body.blocks.iter_mut() {
        if matches!(blk.term, Terminator::Return(None)) {
            blk.term = Terminator::Wait {
                event: event.clone(),
                resume: entry,
            };
        }
    }
    true
}

fn lower_proc<'d>(
    cx: &mut Cx<'_, 'd>,
    types: &mut TypeTable,
    s: SSym<'d>,
) -> (ProcKind, Sensitivity, Body) {
    use sv_lang::ProceduralBlockKind as P;
    let pk = s.procedural_block_procedure_kind();
    let mut kind = match pk {
        P::Initial => ProcKind::Initial,
        P::Final => ProcKind::Final,
        P::Always => ProcKind::Always,
        P::AlwaysComb => ProcKind::AlwaysComb,
        P::AlwaysLatch => ProcKind::AlwaysLatch,
        P::AlwaysFF => ProcKind::AlwaysFF,
    };
    cx.checker_reach = None;
    cx.arm = None;
    cx.checker_inst = crate::checker::enclosing_instance(s);
    let b = BodyBuilder::new(types);
    let mut lw = Lower::new(cx, b);
    // A procedural block that reads or writes a net or variable holding Z keeps its expressions
    // four-state (`zset`).
    lw.expr4 = lw.cx.expr4_item();
    let Some(mut st) = s.body() else {
        lw.b.ret(None);
        return (kind, Sensitivity::None, lw.b.finish());
    };
    let whole = st;
    if let Some(g) = lw.cx.cov.as_mut() {
        let d = lw.cx.design;
        let p = g.pos_of(d, s);
        g.procedure(d, p, whole, crate::codecov::SiteKind::ProcEnd);
    }
    let mut sens = match kind {
        ProcKind::AlwaysComb | ProcKind::AlwaysLatch => Sensitivity::Implicit,
        _ => Sensitivity::None,
    };
    lw.allow_event_guard = true;
    if matches!(
        kind,
        ProcKind::Always | ProcKind::AlwaysFF | ProcKind::AlwaysLatch
    ) && let s_tc = st.timing_control()
        && let Some((ev, inner)) = lw.leading_event(st)
    {
        if let Sensitivity::Explicit(e) = &ev
            && (!lw.cx.lrm_assertions() || event_control_infers_clock(&s_tc))
        {
            lw.clock = Some(e.clone());
        }
        sens = ev;
        st = inner;
    }
    // A labelled `L: assert property` arrives as a named sequential block around the assertion.
    let mut asrt = st;
    loop {
        // slang wraps a statement it could not fully bind (an action block with an immediate
        // assertion, say) as `Invalid`; the real statement is its child.
        if asrt.kind() == sv_lang_kinds::StatementKind::Invalid
            && let Some(c) = asrt.invalid_child()
        {
            asrt = c;
            continue;
        }
        let wrapper = match asrt.kind() {
            sv_lang_kinds::StatementKind::Block => {
                asrt.block_kind() == Some(sv_lang::StatementBlockKind::Sequential)
            }
            sv_lang_kinds::StatementKind::List => true,
            _ => false,
        };
        let inner = asrt.statements();
        match (wrapper, inner.as_slice()) {
            (true, [one]) => asrt = *one,
            _ => break,
        }
    }
    // A static assertion of a procedurally instantiated checker starts attempts only in the time
    // steps that reach the instantiation (17.3).
    if asrt.kind() == sv_lang_kinds::StatementKind::ConcurrentAssertion {
        lw.cx.checker_reach = crate::checker::reach_of(&lw.cx.info().checker_reach, s);
    }
    if asrt.kind() == sv_lang_kinds::StatementKind::ConcurrentAssertion
        && let Some(ev) = lw.assertion_clock(asrt)
    {
        lw.clock = Some(ev.clone());
        sens = Sensitivity::Explicit(lw.assertion_union_clock(asrt, &ev, true).unwrap_or(ev));
        // IEEE 1800-2023 16.14.1: the action blocks run in the Reactive region, with current values.
        if kind == ProcKind::Always && lw.cx.lrm_assertions() {
            kind = ProcKind::Reactive;
            lw.sva_site = true;
        }
    } else if asrt.kind() == sv_lang_kinds::StatementKind::ConcurrentAssertion
        && lw.clock.is_none()
        && let Some(ci) = lw.default_clocking()
        && let Some(ev) = lw.clocking_event(ci)
    {
        // IEEE 1800-2023 16.14.6: the default clocking is the inferred clock.
        lw.clock = Some(ev.clone());
        sens = Sensitivity::Explicit(lw.assertion_union_clock(asrt, &ev, false).unwrap_or(ev));
        if kind == ProcKind::Always && lw.cx.lrm_assertions() {
            kind = ProcKind::Reactive;
            lw.sva_site = true;
        }
    }
    // A module-level deferred immediate assertion (`assert #0 (c);`) arrives as an `always`
    // with no timing control; it is evaluated like `always_comb` (IEEE 1800-2023 16.4).
    if kind == ProcKind::Always
        && matches!(sens, Sensitivity::None)
        && asrt.kind() == sv_lang_kinds::StatementKind::ImmediateAssertion
    {
        kind = ProcKind::AlwaysComb;
        sens = Sensitivity::Implicit;
    }
    lw.allow_event_guard = false;
    // `@(posedge clk iff en)`: the body runs only when the guard holds as the event fires. An
    // assertion reads the guard as the preponed (sampled) value.
    if let Some(g) = lw.event_guard.take() {
        lw.no_static_sva = true;
        let at_event = asrt.kind() != sv_lang_kinds::StatementKind::ConcurrentAssertion
            && std::env::var_os("CARC_NO_IFF_AT_EVENT").is_none()
            && matches!(sens, Sensitivity::Explicit(_));
        if let (true, Sensitivity::Explicit(e)) = (at_event, &mut sens) {
            // LRM 9.4.2.3: the guard is evaluated when the signal has its event, not when the body
            // runs: the terms carry a guard body that the kernel evaluates at the update
            let k = lw.cx.waits.len();
            lw.cx.waits.push(g);
            let id = carc_ir::id(crate::expr::WAIT_BODY_BASE + k);
            for t in &mut e.terms {
                t.iff = Some(id);
            }
        } else {
            let c = if asrt.kind() == sv_lang_kinds::StatementKind::ConcurrentAssertion {
                lw.sampled_bit(g)
            } else {
                let v = lw.expr(g);
                lw.cond_bit(v)
            };
            let (run, skip) = (lw.b.new_block(), lw.b.new_block());
            lw.b.branch(c, run, skip);
            lw.b.switch_to(skip);
            lw.b.ret(None);
            lw.b.switch_to(run);
        }
    }
    lw.start_epoch(st);
    // IEEE 1800-2023 17.5: in a checker's `always_ff` every expression but those of the event
    // control reads sampled values.
    if kind == ProcKind::AlwaysFF && lw.cx.checker_inst.is_some() && lw.cx.samp.enabled {
        lw.sampled = true;
    }
    lw.stmt(st);
    if !lw.terminated {
        lw.cov_site(crate::codecov::SiteKind::ProcEnd, whole.source_range(), 0);
        lw.b.ret(None);
    }
    // An assertion that built nothing is an empty clocked process, which the static schedule drops.
    if lw.sva_dropped && kind == ProcKind::Reactive {
        kind = ProcKind::Always;
    }
    let body = lw.b.finish();
    // A concurrent assertion lowered as a static clocked unit (`assertion.rs`): the unit is an
    // ordinary clocked process, and the fail action runs in a Reactive process of its own, woken
    // by the unit when an attempt fails (16.14.1).
    if let Some(p) = lw.cx.sva_pend.take() {
        let clock = lw.clock.clone();
        let wake = p.wake;
        let dis_var = p.dis.as_ref().map(|d| d.var);
        let mut lw2 = Lower::new(cx, BodyBuilder::new(types));
        lw2.expr4 = lw2.cx.expr4_item();
        lw2.clock = clock;
        lw2.cx.sva_phase2 = Some(p);
        lw2.start_epoch(st);
        lw2.stmt(st);
        if lw2.cx.sva_phase2.is_some() {
            // Never silently: the unit would run and no failure would be reported.
            lw2.unsup(
                st.source_range(),
                "internal: the reporting process of a static assertion was not built",
            );
        }
        if !lw2.terminated {
            lw2.b.ret(None);
        }
        let body2 = lw2.b.finish();
        cx.sva_phase2 = None;
        let mut terms = vec![carc_ir::EventTerm {
            edge: carc_ir::Edge::Change,
            place: Place::Var(wake),
            iff: None,
        }];
        // `disable iff`: the condition rising also wakes it, to clear the attempts (16.12.14)
        if let Some(dv) = dis_var {
            terms.push(carc_ir::EventTerm {
                edge: carc_ir::Edge::Pos,
                place: Place::Var(dv),
                iff: None,
            });
        }
        let ev = carc_ir::EventExpr { terms };
        cx.sva_p2.push((ev, body2));
        kind = ProcKind::Always;
    }
    (kind, sens, body)
}

/// The alias variable of `info`'s own interface port that stands for member `member` of the
/// interface instance `inst` (element `key`), when `info`'s body is connected to it.
fn own_iface_alias(info: &DefInfo<'_>, inst: SymbolId, key: &str, member: &str) -> Option<VarId> {
    let ports = info
        .body
        .members()
        .filter(|m| m.kind() == YK::InterfacePort);
    for (port, ifc) in ports.zip(&info.ifaces) {
        let conn = port.interface_port_connection().0?;
        if !iface_targets(conn)
            .iter()
            .any(|(k, i)| k == key && i.id() == inst)
        {
            continue;
        }
        if let Some((v, _, _)) = ifc.members.iter().find(|(_, k, m)| k == key && m == member) {
            return Some(*v);
        }
    }
    None
}

/// The target of a port connection: the left operand of the assignment slang wraps an inout or
/// output connection in.
pub(crate) fn lvalue_of(e: sv_lang::Expression<'_>) -> sv_lang::Expression<'_> {
    if e.kind() == sv_lang_kinds::ExpressionKind::Assignment {
        e.operands().first().copied().unwrap_or(e)
    } else {
        e
    }
}

fn lower_conns<'d>(
    cx: &mut Cx<'_, 'd>,
    types: &mut TypeTable,
    def: &mut Definition,
    ci: usize,
    child: &ChildInfo<'d>,
) -> Vec<PortBinding> {
    let cinfo = &cx.all[child.def];
    let mut out = Vec::new();
    // Ports in the child's port order; connections are matched by port name.
    let mut by_name: HashMap<String, Option<sv_lang::Expression<'d>>> = HashMap::new();
    for pc in child.sym.instance_port_connections() {
        // A variable on an inout port is an error to slang (`InOutVarPortConn`, accepted by
        // Verilator, t_tri_struct): the bound expression is wrapped in an `Invalid` node.
        let e = pc.expression().map(|e| {
            if e.kind() == sv_lang_kinds::ExpressionKind::Invalid {
                e.invalid_child().unwrap_or(e)
            } else {
                e
            }
        });
        by_name.insert(pc.port().name().to_string(), e);
    }
    let cdef_vars: Vec<(VarId, String)> = cinfo
        .port_by_name
        .iter()
        .map(|(n, v)| (*v, n.clone()))
        .collect();
    let mut ordered = cdef_vars;
    ordered.sort_by_key(|(v, _)| v.index());
    for (port, name) in ordered {
        // `.i()` (explicitly open) leaves the port unconnected and the default value unused (23.2.2.4).
        let Some(e) = by_name.get(&name).copied().and_then(|e| e) else {
            // `unconnected_drive pull0/pull1 (in force where the child was declared) drives an
            // unconnected input to 0 / all ones (IEEE 1800-2023 22.8; slang records it on the
            // definition).
            let pull = child
                .sym
                .instance_definition()
                .and_then(|d| d.definition_unconnected_drive())
                .filter(|d| *d != sv_lang::UnconnectedDrive::None);
            let is_input = cinfo.body.members().any(|m| {
                m.kind() == YK::Port
                    && m.name() == name
                    && m.port_direction() == sv_lang::ArgumentDirection::In
            });
            if let (Some(pull), true) = (pull, is_input) {
                let pty = cinfo.var_ty[port.index()];
                let b = BodyBuilder::new(types);
                let mut lw = Lower::new(cx, b);
                let ones = pull == sv_lang::UnconnectedDrive::Pull1;
                let c = lw.b.uint(64, if ones { u64::MAX } else { 0 });
                let v = lw.fit(c, pty);
                lw.b.write(
                    Place::Hier(HierPath::child(ci as u32), port),
                    v,
                    WriteKind::Blocking,
                );
                lw.b.ret(None);
                let body = lw.b.finish();
                let conn = def.bodies.push(body);
                out.push(PortBinding::Connect { port, conn });
                continue;
            }
            // An unconnected input of net kind carries 'z (23.3.3.3); a variable keeps its initial value.
            let net_in = cinfo.body.members().any(|m| {
                m.kind() == YK::Port
                    && m.name() == name
                    && m.port_direction() == sv_lang::ArgumentDirection::In
                    && m.port_internal_symbol()
                        .is_some_and(|i| i.kind() == YK::Net)
            });
            let z_info = cinfo
                .var_ty
                .get(port.index())
                .and_then(|t| types.bits_info(*t).filter(|i| i.four_state));
            if net_in && z_info.is_some() {
                let pty = cinfo.var_ty[port.index()];
                let w = z_info.map_or(1, |i| i.width);
                let b = BodyBuilder::new(types);
                let mut lw = Lower::new(cx, b);
                let z = lw.b.lit(&format!("{w}'b{}", "z".repeat(w as usize)));
                let z = lw.fit(z, pty);
                lw.b.write(
                    Place::Hier(HierPath::child(ci as u32), port),
                    z,
                    WriteKind::Blocking,
                );
                lw.b.ret(None);
                let body = lw.b.finish();
                let conn = def.bodies.push(body);
                out.push(PortBinding::Connect { port, conn });
                continue;
            }
            out.push(PortBinding::Unconnected { port });
            continue;
        };
        let pty = cinfo.var_ty[port.index()];
        let dir = cx.all[child.def]
            .body
            .members()
            .find(|m| m.kind() == YK::Port && m.name() == name)
            .map(|m| m.port_direction());
        let b = BodyBuilder::new(types);
        let mut lw = Lower::new(cx, b);
        let hp = Place::Hier(HierPath::child(ci as u32), port);
        match dir {
            Some(sv_lang::ArgumentDirection::In) => {
                // A four-state (Z-carrying) port takes the connection four-state, so a Z
                // reaches a `tri0`/`tri1` input and pulls it.
                lw.expr4 =
                    lw.cx.mode.nets4 && lw.b.types().bits_info(pty).is_some_and(|i| i.four_state);
                let v = lw.expr(e);
                lw.expr4 = false;
                let v = lw.fit(v, pty);
                lw.b.write(hp, v, WriteKind::Blocking);
            }
            Some(sv_lang::ArgumentDirection::Out)
                if lw.collapses_output_net(cinfo, port, e, pty, def) =>
            {
                // The output net and the parent's net are one net: the child's drivers join the
                // parent's own, at their own strengths (IEEE 1800-2023 23.3.3.1).
                let target = lw
                    .alias_target(e, pty)
                    .unwrap_or_else(|| unreachable!("checked by collapses_output_net"));
                out.push(PortBinding::Alias { port, target });
                continue;
            }
            Some(sv_lang::ArgumentDirection::Out) => {
                let target = if e.kind() == sv_lang_kinds::ExpressionKind::Assignment {
                    e.operands().first().copied().unwrap_or(e)
                } else {
                    e
                };
                if let Some((p, lty)) = lw.place(target) {
                    let v = lw.b.read(hp, pty);
                    let v = lw.fit(v, lty);
                    lw.b.write(p, v, WriteKind::Blocking);
                }
            }
            Some(sv_lang::ArgumentDirection::InOut)
                if lw.cx.mode.legacy_packed_inout
                    && lvalue_of(e)
                        .expr_type()
                        .map(|t| t.canonical())
                        .is_some_and(|t| t.is_struct() && !t.is_unpacked_struct()) =>
            {
                // Verilator drops the connection of an `inout` port of packed struct type: the
                // child's drivers never reach the parent and the parent's never reach the child
                // (issue #4925; t_tri_struct_packed expects the resulting `$stop`).
                out.push(PortBinding::Unconnected { port });
                continue;
            }
            Some(sv_lang::ArgumentDirection::InOut | sv_lang::ArgumentDirection::Ref)
                if lw.alias_target(e, pty).is_some() =>
            {
                // The child's port shares the parent's storage.
                let target = lw.alias_target(e, pty).unwrap_or_else(|| unreachable!());
                out.push(PortBinding::Alias { port, target });
                continue;
            }
            Some(sv_lang::ArgumentDirection::InOut)
                if {
                    let t = lvalue_of(e);
                    t.kind() == sv_lang_kinds::ExpressionKind::Concatenation
                        && lw.place(t).is_some()
                } =>
            {
                // An inout port tied to a concatenation of net bits (t_tri_various `Test6`): the
                // child's drivers reach the parent's nets like an output's. Verilator splits the
                // port per bit; the reverse direction is not modelled (a child that reads the
                // port sees only what it drives itself).
                let Some((p, lty)) = lw.place(lvalue_of(e)) else {
                    unreachable!()
                };
                let v = lw.b.read(hp, pty);
                let v = lw.fit(v, lty);
                lw.b.write(p, v, WriteKind::Blocking);
            }
            _ => {
                lw.unsup(e.source_range(), "inout, ref or interface port connection");
                out.push(PortBinding::Unconnected { port });
                continue;
            }
        }
        lw.b.ret(None);
        let body = lw.b.finish();
        let conn = def.bodies.push(body);
        out.push(PortBinding::Connect { port, conn });
    }
    // Interface ports: each alias variable aliases the connected interface's variable.
    for ifc in &cinfo.ifaces {
        let targets: HashMap<String, (SymbolId, usize)> = child
            .sym
            .instance_port_connections()
            .find(|pc| pc.port().name() == ifc.name)
            .and_then(|pc| pc.iface_conn().0)
            .map(iface_targets)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(k, x)| Some((k, (x.id(), cx.tree.by_sym.get(&x.id()).copied()?))))
            .collect();
        for (port, key, member) in &ifc.members {
            let target = targets.get(key).and_then(|(xid, t)| {
                let t = *t;
                // A shared definition is lowered once, from its first instance. An interface
                // that lives outside this instance (reached through one of its own interface
                // ports) must bind to this definition's alias variable, which each instance ties
                // to its own interface; a route to the first instance's interface would be
                // wrong for every other instance.
                if !cx.tree.chain(t).contains(&cx.info().rep_inst)
                    && let Some(v) = own_iface_alias(cx.info(), xid.clone(), key, member)
                {
                    let path = carc_ir::HierPath {
                        root: carc_ir::HierRoot::Up(0),
                        steps: Vec::new(),
                    };
                    return Some(carc_ir::HierPlace {
                        path,
                        var: v,
                        sel: None,
                    });
                }
                let v = *cx.all[cx.tree.def[t]].var_by_name.get(member)?;
                let path = cx.tree.rel_path(cx.info().rep_inst, t)?;
                Some(carc_ir::HierPlace {
                    path,
                    var: v,
                    sel: None,
                })
            });
            out.push(match target {
                Some(target) => PortBinding::Alias {
                    port: *port,
                    target,
                },
                None => PortBinding::Unconnected { port: *port },
            });
        }
    }
    out.sort_by_key(|b| match b {
        PortBinding::Connect { port, .. }
        | PortBinding::Alias { port, .. }
        | PortBinding::Unconnected { port } => port.index(),
    });
    out
}

/// `[left:right]` of a one-dimensional packed array declaration (`VarAttrs::vcd_range`).
fn declared_vcd_range(t: &sv_lang::Type) -> Option<(i32, i32)> {
    if !t.is_packed_array() || t.element_type()?.is_packed_array() {
        return None;
    }
    let r = t.fixed_range();
    Some((r.left, r.right))
}

/// 1 for a `time` declaration, 2 for `realtime` (`VarAttrs::vcd_kw`), else 0.
fn declared_vcd_kw(t: &sv_lang::Type) -> u8 {
    if t.is_floating() && t.floating_kind() == sv_lang::FloatKind::RealTime {
        2
    } else if t.is_predefined_integer()
        && t.predefined_integer_kind() == sv_lang::PredefinedIntegerKind::Time
    {
        1
    } else {
        0
    }
}

/// The VPI object class of a variable declared with type `t` (`VarAttrs::vpi_kind`).
fn declared_vpi_kind(t: &sv_lang::Type) -> u8 {
    use sv_lang::PredefinedIntegerKind as P;
    if t.is_enum() {
        8
    } else if t.is_struct() && !t.is_unpacked_struct() {
        10
    } else if t.is_union() && !t.is_unpacked_union() {
        11
    } else if t.is_packed_array()
        && let Some(leaf) = packed_array_leaf(t)
        && ((leaf.is_struct() && !leaf.is_unpacked_struct())
            || (leaf.is_union() && !leaf.is_unpacked_union()))
    {
        // A packed array of packed structs (12) or unions (13): `vpiPackedArrayVar` (37.18).
        if leaf.is_struct() { 12 } else { 13 }
    } else if t.is_predefined_integer() {
        match t.predefined_integer_kind() {
            P::Int => 2,
            P::Integer => 3,
            P::Byte => 4,
            P::ShortInt => 5,
            P::LongInt => 6,
            P::Time => 7,
        }
    } else if declared_bit(t) {
        1
    } else {
        0
    }
}

/// The packed array dimensions of `t` when its element is a packed struct or union
/// (`VarAttrs::vpi_packed`), outermost first; empty otherwise.
fn declared_packed_dims(t: &sv_lang::Type, vpi: bool) -> Vec<(i32, i32)> {
    // Under `--vpi` a one-dimensional vector keeps its declared bounds too: `logic [0:3]` has
    // `vpiLeftRange` 0 (37.18), which the IR's plain bit-vector type does not remember.
    let plain = vpi && t.is_packed_array() && t.element_type().is_some_and(|e| e.is_scalar());
    if !plain && !matches!(declared_vpi_kind(t), 12 | 13) {
        return Vec::new();
    }
    let mut dims = Vec::new();
    let mut t = *t;
    while t.is_packed_array() {
        let r = t.fixed_range();
        dims.push((r.left, r.right));
        match t.element_type() {
            Some(e) => t = e,
            None => break,
        }
    }
    dims
}

/// The element type under all packed array dimensions of `t`.
fn packed_array_leaf<'a>(t: &sv_lang::Type<'a>) -> Option<sv_lang::Type<'a>> {
    let mut t = *t;
    while t.is_packed_array() {
        t = t.element_type()?;
    }
    Some(t)
}

/// Is `t` (through packed array dimensions) the `bit` scalar? Only that keyword makes a VPI
/// `vpiBitVar` (`V3EmitCSyms.cpp:327`); `logic`, `reg`, `int`, `byte` are `vpiReg`.
fn declared_bit(t: &sv_lang::Type) -> bool {
    let mut t = *t;
    while t.is_packed_array() {
        match t.element_type() {
            Some(e) => t = e,
            None => return false,
        }
    }
    t.is_scalar() && t.scalar_kind() == sv_lang::ScalarKind::Bit
}

/// Whether the event control of an `always` procedure provides an inferred clock for the procedural
/// concurrent assertions in its body (IEEE 1800-2023 16.14.6, rule c.1): at least one of its event
/// expressions is an event variable, a clocking block, or has an edge identifier. `@(a or b)` on
/// plain variables gives no clock (the default clocking applies instead).
fn event_control_infers_clock(tc: &Option<sv_lang::TimingControl<'_>>) -> bool {
    fn leaf(tc: sv_lang::TimingControl<'_>) -> bool {
        match tc.kind() {
            sv_lang_kinds::TimingControlKind::EventList => tc
                .children()
                .into_iter()
                .filter_map(|c| c.as_timing_control())
                .any(leaf),
            sv_lang_kinds::TimingControlKind::SignalEvent => {
                if tc.edge() != sv_lang::EdgeKind::None {
                    return true;
                }
                let e = tc.children().first().and_then(|c| c.as_expression());
                match e.and_then(|e| e.expr_type()) {
                    // a plain integral variable or net has no event of its own: not a clock
                    Some(t) => !t.canonical().is_integral() || t.canonical().is_event(),
                    None => true,
                }
            }
            _ => true,
        }
    }
    tc.is_none_or(leaf)
}
