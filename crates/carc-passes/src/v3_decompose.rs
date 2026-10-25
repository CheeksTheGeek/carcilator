// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3Decompose.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! Replaces variables of aggregate type (unpacked array, unpacked struct, multidimensional
//! packed array, or packed struct) with one variable per element or member, called a
//! component. The pass has three steps (see the header of V3Decompose.cpp):
//!  - Record walks the netlist and records the accesses to aggregate variables as a tree of
//!    'places' (an original variable, or one of its components, recursively),
//!  - Decision decides which places are split, creating the component variables,
//!  - Rewrite replaces references to split places and expands the assignments involving them.
//!
//! The C++ `Place` tree of `unique_ptr`s is an arena (`Vec<Place>`, indexed by `PlaceId`),
//! and node user data is held in hash maps keyed by node.
//!
//! The caller gates the pass on `fDecompose()` (Verilator.cpp:398). The options
//! `fDecomposePacked()` / `fDecomposeUnpacked()` are read here for the type checks.
//!
//! Deviations: `FileLine::modifyWarnOff(SPLITVAR)` is emulated with a per-fileline set, the
//! `cloneTreePure` purity assertion is not checked, `VMemberMap::findMember` is a linear
//! search of the struct members.

use std::collections::{HashMap, HashSet};

use carc_ast::V3Number as Number;
use carc_ast::{Ast, DTypeTable, NodeId, NodeKind, VAccess, VVarType, Visitor};
use carc_util::{Code, FileLineId, Severity};

use crate::Ctx;
use crate::v3_bitblast::{cannot_split_kind_reason, encode_number, propagate_split_attr_from};
use crate::v3_shared_tmps::SharedTmps;
use crate::v3_simulate::is_pure;

type PlaceId = usize;

/// A component (element or member) of an aggregate type
#[derive(Clone, Copy)]
struct Component {
    dtypep: NodeId,          // Type of the component
    memberp: Option<NodeId>, // The member, if a struct
    decl_idx: i32,           // The declared index of the element, if an array
    lsb: i32,                // LSB in the whole value, if packed
    msb: i32,                // MSB in the whole value, if packed
}

/// A copy between two Places, built from assignments. For unpacked Places, it is always a
/// whole copy. For packed Places, it might be a partial range copy. Only used during the
/// Decision step to track which Places want to be split.
#[derive(Clone, Copy)]
struct PlaceCopy {
    otherp: PlaceId, // The Place at the other end
    // Following only for packed places
    lsb: i32,       // The first bit covered of this end
    other_lsb: i32, // The first bit covered of the other end
    width: i32,     // The number of bits covered at each end
}

/// A 'place' represents an original variable that might be split, or one of its components,
/// recursively.
struct Place {
    parentp: Option<PlaceId>, // The Place this is a component of, None if original
    rootp: PlaceId,           // The original variable (root of the tree), points to itself
    dtypep: NodeId,           // The data type of the variable or component
    vscp: Option<NodeId>,     // The AstVarScope, None for components of an unsplit Place
    childrenp: Vec<Option<PlaceId>>, // The component Places created so far, by index
    copies: Vec<PlaceCopy>,   // The copies covering it, until split
    splittable: bool,         // Can be split (there is no reason not to)
    wants_split: bool,        // Should be split (if possible, do split)
    split: bool,              // Place was split
    queued: bool,             // On the worklist
}

/// A component selected by a select chain, e.g. one step in 's.a[1][2].b[3]'
#[derive(Clone, Copy)]
struct Select {
    exprp: NodeId,   // The select
    placep: PlaceId, // The component
    lsb: i32,        // The first bit selected from the component, for packed
}

/// An assignment to expand if a side is split
#[derive(Clone, Copy)]
struct Assignment {
    assp: NodeId,
    l_placep: Option<PlaceId>, // The Place the LHS addresses exactly, if any
    r_placep: Option<PlaceId>, // The Place the RHS addresses exactly, if any
}

struct Decompose<'a> {
    ctx: &'a mut Ctx,
    dt: DTypeTable,

    // State shared by the steps (DecomposeBase::State)
    dtype_components: HashMap<NodeId, Vec<Component>>, // AstNodeDType::user4
    places: Vec<Place>,
    vscp_places: HashMap<NodeId, PlaceId>, // AstVarScope::user4
    rootps: Vec<PlaceId>,                  // The original Places, in creation order
    chains: Vec<Vec<Select>>,              // Select chains addressing components
    assignments: Vec<Assignment>,          // Assignments to expand if a side is split

    // Record
    var_user1: HashMap<NodeId, i32>, // AstVar::user1: bit 0 eligible, bit 1 evaluated
    struct_annotated: HashSet<NodeId>, // AstStructDType::user1
    member_index: HashMap<NodeId, usize>, // AstMemberDType::user1
    node_place: HashMap<NodeId, PlaceId>, // AstNodeExpr::user1p
    assignp: Option<NodeId>,         // The visited assignment iff splittable
    split_warn_off: HashSet<FileLineId>, // FileLine::modifyWarnOff(SPLITVAR)

    // Decision
    worklist: Vec<PlaceId>,
    split_varps: HashMap<NodeId, Vec<NodeId>>, // The component AstVars of the AstVars
    stat_split_unpacked_orig: f64,
    stat_split_packed_orig: f64,
    stat_split_unpacked_comp: f64,
    stat_split_packed_comp: f64,

    // Rewrite
    tmps: SharedTmps,                     // Temporaries of hoisted terms
    scope_combo: HashMap<NodeId, NodeId>, // AstScope::user1p
    stat_hoisted: f64,
    stat_sliced: f64,
    stat_rhs_reads_lhs: f64,
    stat_lhs_reads_lhs: f64,
}

// ---------------------------------------------------------------------------------------
// DecomposeBase

impl Decompose<'_> {
    /// Splittable unpacked type: unpacked struct, unpacked array
    fn is_unpacked(ast: &Ast, dtypep: NodeId) -> bool {
        let dtypep = ast.skip_refp(dtypep);
        match ast.kind(dtypep) {
            NodeKind::UnpackArrayDType => true,
            NodeKind::StructDType => !ast.struct_d_type_data(dtypep).packed,
            _ => false,
        }
    }

    /// Splittable packed type: packed struct, packed array of width > 1 elements (that is: a
    /// multi-dimensional array). Specifically excludes e.g. `logic [31:0]`.
    fn is_packed(ast: &Ast, dtypep: NodeId) -> bool {
        let dtypep = ast.skip_refp(dtypep);
        match ast.kind(dtypep) {
            NodeKind::PackArrayDType => {
                ast.width(ast.skip_refp(ast.sub_dtypep(dtypep).expect("PackArrayDType subDTypep")))
                    > 1
            }
            NodeKind::StructDType => ast.struct_d_type_data(dtypep).packed,
            _ => false,
        }
    }

    /// Is the type an aggregate that can be split, as enabled by the options
    fn is_splittable_type(&self, ast: &Ast, dtypep: NodeId) -> bool {
        if Self::is_packed(ast, dtypep) {
            return self.ctx.opts.fopt("decompose-packed");
        }
        if Self::is_unpacked(ast, dtypep) {
            // Not splittable if has member default values
            let sp = ast.skip_refp(dtypep);
            if ast.kind(sp) == NodeKind::StructDType {
                let mut mp = ast.op1p(sp);
                while let Some(m) = mp {
                    if ast.op3p(m).is_some() {
                        return false;
                    }
                    mp = ast.next(m);
                }
            }
            return self.ctx.opts.fopt("decompose-unpacked");
        }
        false
    }

    /// Type of the expression. For a VarRef, this returns the type of the variable, which
    /// might differ from the type of the VarRef itself after earlier optimizations.
    fn dtype_of(ast: &Ast, nodep: NodeId) -> NodeId {
        if ast.kind(nodep) == NodeKind::VarRef {
            let varp = ast.var_ref_data(nodep).varp.expect("VarRef without Var");
            return ast.dtype(varp).expect("Var without dtype");
        }
        ast.dtype(nodep).expect("Expression without dtype")
    }

    /// Components of an aggregate type. Indexed in storage order, that is:
    /// - For packed arrays, component 0 is in the LSBs
    /// - For packed structs, component 0 is the last declared member, in the LSBs
    /// - For unpacked arrays, component 0 is in storage slot 0 at runtime (element at lo())
    /// - For unpacked structs, component 0 is the last declared member, to match packed
    fn dtype_components(&mut self, ast: &Ast, dtypep: NodeId) -> Vec<Component> {
        let dtypep = ast.skip_refp(dtypep);
        assert!(
            Self::is_unpacked(ast, dtypep) || Self::is_packed(ast, dtypep),
            "dtypeComponents of non-aggregate type"
        );
        // Cached via user4
        if let Some(c) = self.dtype_components.get(&dtypep) {
            if !c.is_empty() {
                return c.clone();
            }
        }
        let mut comps = Vec::new();
        if matches!(
            ast.kind(dtypep),
            NodeKind::PackArrayDType | NodeKind::UnpackArrayDType
        ) {
            let packed = Self::is_packed(ast, dtypep);
            let range = ast.array_decl_range(dtypep);
            let rev = packed && range.ascending(); // Only for naming components
            let subp = ast.sub_dtypep(dtypep).expect("Array subDTypep");
            for i in 0..range.elements() {
                let lsb = if packed {
                    i * ast.width(ast.skip_refp(subp))
                } else {
                    0
                };
                let msb = if packed {
                    lsb + ast.width(ast.skip_refp(subp)) - 1
                } else {
                    0
                };
                // The *declared* index of the element in slot i, only used for the name
                let decl_idx = if rev { range.hi() - i } else { range.lo() + i };
                comps.push(Component {
                    dtypep: subp,
                    memberp: None,
                    decl_idx,
                    lsb,
                    msb,
                });
            }
        } else {
            let packed = Self::is_packed(ast, dtypep);
            let mut mp = ast.op1p(dtypep);
            while let Some(m) = mp {
                let lsb = if packed {
                    ast.member_d_type_data(m).lsb
                } else {
                    0
                };
                let msb = if packed {
                    lsb + ast.width(ast.skip_refp(ast.sub_dtypep(m).expect("member subDTypep"))) - 1
                } else {
                    0
                };
                comps.push(Component {
                    dtypep: ast.sub_dtypep(m).expect("MemberDType subDTypep"),
                    memberp: Some(m),
                    decl_idx: 0,
                    lsb,
                    msb,
                });
                mp = ast.next(m);
            }
            // Last member is first
            comps.reverse();
        }
        self.dtype_components.insert(dtypep, comps.clone());
        comps
    }

    /// Index of the component of a packed type containing bit `bit`
    fn component_index(&mut self, ast: &Ast, dtypep: NodeId, bit: i32) -> usize {
        assert!(
            Self::is_packed(ast, dtypep),
            "componentIndex of non-packed type"
        );
        let comps = self.dtype_components(ast, dtypep);
        // The first component ending above the bit (std::lower_bound)
        comps.partition_point(|c| bit > c.msb)
    }

    /// The Place for component `idx` of `placep`, created if needed
    fn component_of(&mut self, ast: &Ast, placep: PlaceId, idx: usize) -> PlaceId {
        let comps = self.dtype_components(ast, self.places[placep].dtypep);
        if self.places[placep].childrenp.is_empty() {
            self.places[placep].childrenp.resize(comps.len(), None);
        }
        if let Some(c) = self.places[placep].childrenp[idx] {
            return c;
        }
        let rootp = self.places[placep].rootp;
        let root_vscp = self.places[rootp]
            .vscp
            .expect("Root Place without VarScope");
        let root_varp = ast
            .var_scope_data(root_vscp)
            .varp
            .expect("VarScope without Var");
        let dtypep = comps[idx].dtypep;
        let child = Place {
            parentp: Some(placep),
            rootp,
            dtypep,
            vscp: None,
            childrenp: Vec::new(),
            copies: Vec::new(),
            splittable: self.is_splittable_type(ast, dtypep),
            wants_split: ast.var_data(root_varp).attr_split_var,
            split: false,
            queued: false,
        };
        self.places.push(child);
        let id = self.places.len() - 1;
        self.places[placep].childrenp[idx] = Some(id);
        id
    }

    /// Is `nodep` cheap to clone
    fn is_cheap(ast: &Ast, nodep: NodeId) -> bool {
        match ast.kind(nodep) {
            // Constants are cheap
            NodeKind::Const => true,
            // So are resets
            NodeKind::CReset => true,
            // Variable references are cheap for the most part
            NodeKind::VarRef => {
                let varp = ast.var_ref_data(nodep).varp.expect("VarRef without Var");
                let d = ast.var_data(varp);
                // Not a forced variable (not cheap, but also trips several bugs in V3Force)
                if d.is_forceable || d.is_forced_by_code {
                    return false;
                }
                // Not a SystemC variable, which can only be accessed whole, not selected from.
                // Otherwise the path rooted here is cheap
                !d.sc
            }
            // Bit selects only with a constant LSB
            NodeKind::Sel => {
                let lsbp = ast.op2p(nodep).expect("Sel lsbp");
                ast.kind(lsbp) == NodeKind::Const
                    && Self::is_cheap(ast, ast.op1p(nodep).expect("Sel fromp"))
            }
            // Other selects with cheap indices are cheap
            NodeKind::ArraySel => {
                Self::is_cheap(ast, ast.op2p(nodep).expect("ArraySel bitp"))
                    && Self::is_cheap(ast, ast.op1p(nodep).expect("ArraySel fromp"))
            }
            NodeKind::StructSel => Self::is_cheap(ast, ast.op1p(nodep).expect("StructSel fromp")),
            // A zero extension of a cheap expression, e.g. of a narrow index
            NodeKind::Extend => Self::is_cheap(ast, ast.op1p(nodep).expect("Extend lhsp")),
            // Other expressions are not cheap
            _ => false,
        }
    }
}

// ---------------------------------------------------------------------------------------
// DecomposeRecord: record the facts about the places, without changing the tree

impl Decompose<'_> {
    /// Warn that splitting requested via split_var cannot be done, because of `reason`
    fn warn_no_split(&mut self, ast: &Ast, varp: NodeId, wherep: NodeId, reason: &str) {
        // Only warn if user requested splitting
        if !ast.var_data(varp).attr_split_var {
            return;
        }
        // A packed variable might still be split by V3BitBlast, which warns if not
        if Self::is_packed(ast, ast.dtype(varp).expect("Var without dtype")) {
            return;
        }
        let fl = ast.fileline(wherep);
        if !self.split_warn_off.contains(&fl) {
            let name = ast.var_data(varp).name.replace("__DOT__", ".");
            let name = format!("'{}'", name.replace("__PVT__", ""));
            self.ctx.diag.emit(
                Severity::Warning,
                Some(Code::SPLITVAR),
                fl,
                &format!("{name} marked split_var but will not be split because {reason}"),
            );
        }
        self.split_warn_off.insert(fl); // Warn only once
    }

    /// Is the variable eligible for splitting by its type and properties. Note this might be
    /// overridden by a visit to an unsupported construct, so it is not completely determined
    /// until the whole netlist is visited.
    fn is_eligible(&mut self, ast: &Ast, varp: NodeId) -> bool {
        // Compute and cache eligibility on first encounter
        if self.var_user1.get(&varp).copied().unwrap_or(0) == 0 {
            let eligible = (|| {
                // Check data type
                if !self.is_splittable_type(ast, ast.dtype(varp).expect("Var without dtype")) {
                    return false;
                }
                // Check properties
                let reason = cannot_split_kind_reason(ast, self.ctx.opts.flag("public"), varp);
                // Warn that it cannot be split if user explicitly requested splitting
                if let Some(r) = reason {
                    self.warn_no_split(ast, varp, varp, r);
                }
                // Eligible if no refusal reason returned
                reason.is_none()
            })();
            self.var_user1.insert(varp, 2 | i32::from(eligible));
        }
        // Return the cached result
        self.var_user1[&varp] & 1 != 0
    }

    /// The root Place for the referenced VarScope, None if not eligible
    fn place_of(&mut self, ast: &Ast, refp: NodeId) -> Option<PlaceId> {
        let vscp = ast
            .var_ref_data(refp)
            .var_scopep
            .expect("VarRef without VarScope");
        let varp = ast.var_scope_data(vscp).varp.expect("VarScope without Var");
        if !self.is_eligible(ast, varp) {
            return None;
        }
        if let Some(&p) = self.vscp_places.get(&vscp) {
            return Some(p);
        }
        let id = self.places.len();
        self.places.push(Place {
            parentp: None,
            rootp: id,
            dtypep: ast.dtype(varp).expect("Var without dtype"),
            vscp: Some(vscp),
            childrenp: Vec::new(),
            copies: Vec::new(),
            splittable: true,
            wants_split: ast.var_data(varp).attr_split_var,
            split: false,
            queued: false,
        });
        self.vscp_places.insert(vscp, id);
        self.rootps.push(id);
        Some(id)
    }

    /// Block the Place from splitting, due to the construct in `wherep` which prevents it
    fn block(&mut self, ast: &Ast, placep: PlaceId, wherep: NodeId) {
        self.places[placep].splittable = false;
        // Warn on the variable only, a component is split as far as possible, as requested
        if self.places[placep].parentp.is_none() {
            let vscp = self.places[placep]
                .vscp
                .expect("Root Place without VarScope");
            let varp = ast.var_scope_data(vscp).varp.expect("VarScope without Var");
            self.warn_no_split(ast, varp, wherep, "it is referenced in an unsupported way");
        }
    }

    /// Resolve the select chain ending at `exprp` to the Place it addresses exactly. Returns
    /// None if it does not address an eligible one exactly. A Place a component of which is
    /// selected wants to be split, one used by a select that cannot be followed is blocked.
    /// Iterates expressions not part of the select chain. The components selected are
    /// appended to `chain`.
    fn resolve_chain(
        &mut self,
        ast: &mut Ast,
        exprp: NodeId,
        chain: &mut Vec<Select>,
    ) -> Option<PlaceId> {
        match ast.kind(exprp) {
            // Array selects correspond one to one with a component select
            NodeKind::ArraySel => {
                let fromp_e = ast.op1p(exprp).expect("ArraySel fromp");
                let bitp = ast.op2p(exprp).expect("ArraySel bitp");
                if let Some(fromp) = self.resolve_chain(ast, fromp_e, chain) {
                    let fdt = self.places[fromp].dtypep;
                    assert!(
                        Self::is_unpacked(ast, fdt),
                        "ArraySel of non-unpacked Place"
                    );
                    // Index must be constant and in bounds
                    if ast.kind(bitp) == NodeKind::Const {
                        let idx = ast.const_data(bitp).num.to_uquad();
                        if idx < self.dtype_components(ast, fdt).len() as u64 {
                            let childp = self.component_of(ast, fromp, idx as usize);
                            self.places[fromp].wants_split = true;
                            chain.push(Select {
                                exprp,
                                placep: childp,
                                lsb: 0,
                            });
                            return Some(childp);
                        }
                    }
                    // Otherwise block splitting of the Place
                    self.block(ast, fromp, fromp_e);
                }
                // Must visit the non-constant index
                ast.accept(self, bitp);
                None
            }
            // Struct selects correspond one to one with a component select
            NodeKind::StructSel => {
                let fromp_e = ast.op1p(exprp).expect("StructSel fromp");
                if let Some(fromp) = self.resolve_chain(ast, fromp_e, chain) {
                    let fdt = self.places[fromp].dtypep;
                    if !Self::is_unpacked(ast, fdt) {
                        return None;
                    }
                    let structp = ast.skip_refp(fdt);
                    // Annotate member indices of the struct on first encounter
                    if self.struct_annotated.insert(structp) {
                        let comps = self.dtype_components(ast, structp);
                        for (i, c) in comps.iter().enumerate() {
                            self.member_index.insert(c.memberp.expect("member"), i);
                        }
                    }
                    let name = ast.struct_sel_data(exprp).name.clone();
                    let memberp = {
                        let mut mp = ast.op1p(structp);
                        loop {
                            let m = mp.unwrap_or_else(|| panic!("Struct member not found: {name}"));
                            if ast.member_d_type_data(m).name == name {
                                break m;
                            }
                            mp = ast.next(m);
                        }
                    };
                    let idx = self.member_index[&memberp];
                    let childp = self.component_of(ast, fromp, idx);
                    self.places[fromp].wants_split = true;
                    chain.push(Select {
                        exprp,
                        placep: childp,
                        lsb: 0,
                    });
                    return Some(childp);
                }
                None
            }
            // A packed Sel corresponds to one or more component selects, depends on source
            // dimensions. E.g. Sel(VarRef(a), 3) on 'logic [3:0][2:0][1:0]' a corresponds to
            // a[0][1][1], and will contribute 2 chain entries (the fastest varying dimension is
            // not splittable)
            NodeKind::Sel => {
                let fromp_e = ast.op1p(exprp).expect("Sel fromp");
                let lsbp_e = ast.op2p(exprp).expect("Sel lsbp");
                let Some(mut placep) = self.resolve_chain(ast, fromp_e, chain) else {
                    ast.accept(self, lsbp_e);
                    return None;
                };
                // Not followed with a variable LSB, or if out of range, so the Place is used
                // whole
                let width_const = ast.sel_data(exprp).width_const;
                if ast.kind(lsbp_e) != NodeKind::Const
                    || ast.const_data(lsbp_e).num.to_sint() + width_const
                        > ast.width(ast.skip_refp(self.places[placep].dtypep))
                {
                    self.block(ast, placep, fromp_e);
                    ast.accept(self, lsbp_e);
                    return None;
                }
                // Descend into the Place containing the bits, until exact
                let mut lsb = ast.const_data(lsbp_e).num.to_sint();
                let mut msb = lsb + width_const - 1;
                while lsb != 0 || msb != ast.width(ast.skip_refp(self.places[placep].dtypep)) - 1 {
                    // Within a component of a type not split
                    let pdt = self.places[placep].dtypep;
                    if !Self::is_packed(ast, pdt) {
                        return None;
                    }
                    let idx = self.component_index(ast, pdt, lsb);
                    // Crossing components prevents splitting
                    if idx != self.component_index(ast, pdt, msb) {
                        self.block(ast, placep, fromp_e);
                        return None;
                    }
                    self.places[placep].wants_split = true;
                    let comp = self.dtype_components(ast, pdt)[idx];
                    lsb -= comp.lsb;
                    msb -= comp.lsb;
                    placep = self.component_of(ast, placep, idx);
                    chain.push(Select { exprp, placep, lsb });
                }
                Some(placep)
            }
            // Base case
            NodeKind::VarRef => self.place_of(ast, exprp),
            // Not a select chain
            _ => {
                ast.accept(self, exprp);
                None
            }
        }
    }

    /// `nodep` references the Place `placep` whole
    fn referenced_whole(&mut self, ast: &Ast, nodep: NodeId, placep: PlaceId) {
        // If the reference is one of the sides of a splittable assignment, it can stay
        if let Some(a) = self.assignp {
            if (Some(nodep) == ast.op2p(a) || Some(nodep) == ast.op1p(a))
                && self.is_splittable_type(ast, self.places[placep].dtypep)
            {
                // Mark it for visitAssignment
                self.node_place.insert(nodep, placep);
                return;
            }
        }
        // Otherwise must block splitting of this Place
        self.block(ast, placep, nodep);
    }

    /// Visit a select expression
    fn visit_select(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Resolve the select chain to the Place it addresses exactly, and also capture it
        let mut chain = Vec::new();
        let placep = self.resolve_chain(ast, nodep, &mut chain);
        // If the select addresses a Place, it references it whole, mark it as such
        if let Some(p) = placep {
            self.referenced_whole(ast, nodep, p);
        }
        // Record the chain for the rewriting phase
        if !chain.is_empty() {
            self.chains.push(chain);
        }
    }

    /// Do unpacked arrays of the types, at any depth, have ranges of opposite directions.
    /// Assigning them pairs elements in reverse order (IEEE 1800-2023 7.6), not supported.
    fn has_reversed_range(ast: &Ast, a_dtypep: NodeId, b_dtypep: NodeId) -> bool {
        let a = ast.skip_refp(a_dtypep);
        let b = ast.skip_refp(b_dtypep);
        if ast.kind(a) != NodeKind::UnpackArrayDType || ast.kind(b) != NodeKind::UnpackArrayDType {
            return false;
        }
        if ast.array_decl_range(a).ascending() != ast.array_decl_range(b).ascending() {
            return true;
        }
        Self::has_reversed_range(
            ast,
            ast.sub_dtypep(a).expect("subDTypep"),
            ast.sub_dtypep(b).expect("subDTypep"),
        )
    }

    /// Assignment visitor, shared by the assignment types that can be split
    fn visit_assignment(&mut self, ast: &mut Ast, nodep: NodeId) {
        let saved = self.assignp;
        let lhsp = ast.op2p(nodep).expect("Assign lhsp");
        let rhsp = ast.op1p(nodep).expect("Assign rhsp");
        // Not with timing control, or arrays of opposite directions, but always needs visiting
        let reversed =
            Self::has_reversed_range(ast, Self::dtype_of(ast, lhsp), Self::dtype_of(ast, rhsp));
        self.assignp = if ast.op3p(nodep).is_some() || reversed {
            None
        } else {
            Some(nodep)
        };
        ast.iterate_children(self, nodep);
        let assignp = self.assignp;
        self.assignp = saved;
        if assignp.is_none() {
            return;
        }

        // Note overlapping LHS/RHS handled in Rewrite

        let lhsp = ast.op2p(nodep).expect("Assign lhsp");
        let rhsp = ast.op1p(nodep).expect("Assign rhsp");
        let l_placep = self.node_place.get(&lhsp).copied();
        let r_placep = self.node_place.get(&rhsp).copied();

        // Is it a splittable assignment
        let splittable = (|| {
            // Assignment between two Places is splittable
            if l_placep.is_some() && r_placep.is_some() {
                return true;
            }
            // If the LHS is a Place, the RHS must be a splittable expression
            if let Some(l) = l_placep {
                // Packed values are always splittable, potentially through hoisting
                if Self::is_packed(ast, self.places[l].dtypep) {
                    return true;
                }
                // Otherwise each component is assigned a select of the RHS, so it must be cheap
                return Self::is_cheap(ast, rhsp);
            }
            // If the RHS is a Place, the assignment must be expandable component-wise
            if let Some(r) = r_placep {
                // If packed, the LHS is assigned once, as LHS = { components of RHS }
                if Self::is_packed(ast, self.places[r].dtypep) {
                    return true;
                }
                // Otherwise each component is assigned to a select of the LHS, so it must be
                // cheap
                return Self::is_cheap(ast, lhsp);
            }
            // Otherwise not splittable
            false
        })();

        // If not splittable, the sides use their Places whole, so they are blocked
        if !splittable {
            if let Some(r) = r_placep {
                self.block(ast, r, rhsp);
            }
            if let Some(l) = l_placep {
                self.block(ast, l, lhsp);
            }
            return;
        }

        // If both sides are places, record the whole copies for the Decision phase
        if let (Some(l), Some(r)) = (l_placep, r_placep) {
            let width = ast.width(ast.skip_refp(self.places[l].dtypep)); // Unused when unpacked
            self.places[l].copies.push(PlaceCopy {
                otherp: r,
                lsb: 0,
                other_lsb: 0,
                width,
            });
            self.places[r].copies.push(PlaceCopy {
                otherp: l,
                lsb: 0,
                other_lsb: 0,
                width,
            });
        }
        // Record for the rewriting phase
        self.assignments.push(Assignment {
            assp: nodep,
            l_placep,
            r_placep,
        });
    }
}

impl Visitor for Decompose<'_> {
    // VISITORS
    fn visit_node_d_type(&mut self, _ast: &mut Ast, _nodep: NodeId) {} // No references in types
    // VISITORS - Selects that can cause splitting
    fn visit_array_sel(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.visit_select(ast, nodep);
    }
    fn visit_struct_sel(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.visit_select(ast, nodep);
    }
    fn visit_sel(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.visit_select(ast, nodep);
    }
    // VISITORS - Assignments recordable as Copy
    fn visit_assign(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.visit_assignment(ast, nodep);
    }
    fn visit_assign_w(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.visit_assignment(ast, nodep);
    }
    fn visit_assign_dly(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.visit_assignment(ast, nodep);
    }
    // VISITORS - References to Places
    fn visit_var_ref(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Reference not handled explicitly in splittable constructs is to the whole of the
        // Place it references, mark as such.
        if let Some(p) = self.place_of(ast, nodep) {
            self.referenced_whole(ast, nodep, p);
        }
    }
    fn visit_member_sel(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        let Some(varp) = ast.member_sel_data(nodep).varp else {
            return;
        };
        if !self.is_eligible(ast, varp) {
            return;
        }
        self.var_user1.insert(varp, 2); // Mark not eligible
        self.warn_no_split(ast, varp, nodep, "it is accessed indirectly");
    }
}

// ---------------------------------------------------------------------------------------
// DecomposeDecision: which places are split, creating their components

impl Decompose<'_> {
    /// Can the Place be split, as far as known
    fn can_split(&self, placep: PlaceId) -> bool {
        let p = &self.places[placep];
        // Not if not splittable
        if !p.splittable {
            return false;
        }
        // Not if already split
        if p.split {
            return false;
        }
        // Original variable or its parent was already split
        p.parentp.is_none_or(|pp| self.places[pp].split)
    }

    /// Put the Place on the worklist, if it wants to be and can be split
    fn enqueue(&mut self, placep: PlaceId) {
        if self.places[placep].queued || !self.places[placep].wants_split || !self.can_split(placep)
        {
            return;
        }
        self.places[placep].queued = true;
        self.worklist.push(placep);
    }

    /// Create the component AstVarScopes of the split Place, and set them on its components.
    /// The component AstVars are shared by all scopes of the AstVar, created when first split.
    fn create_components(&mut self, ast: &mut Ast, placep: PlaceId) {
        let vscp = self.places[placep].vscp.expect("Place without VarScope");
        let varp = ast.var_scope_data(vscp).varp.expect("VarScope without Var");
        // Create the component AstVars on first encounter
        if self.split_varps.get(&varp).is_none_or(Vec::is_empty) {
            let vdt = ast.dtype(varp).expect("Var without dtype");
            let packed = Self::is_packed(ast, vdt);
            if self.places[placep].parentp.is_some() {
                if packed {
                    self.stat_split_packed_comp += 1.0;
                } else {
                    self.stat_split_unpacked_comp += 1.0;
                }
            } else if packed {
                self.stat_split_packed_orig += 1.0;
            } else {
                self.stat_split_unpacked_orig += 1.0;
            }
            let flp = ast.fileline(varp);
            let var_type: VVarType = ast.var_data(varp).var_type;
            let name = ast.var_data(varp).name.clone();
            let mut varps = Vec::new();
            for comp in self.dtype_components(ast, vdt) {
                let suffix = match comp.memberp {
                    Some(m) => format!("__DOT__{}", ast.member_d_type_data(m).name),
                    None => format!("__BRA__{}__KET__", encode_number(i64::from(comp.decl_idx))),
                };
                let newp = ast.new_var(flp, var_type, &format!("{name}{suffix}"), comp.dtypep);
                propagate_split_attr_from(ast, newp, varp);
                varps.push(newp);
                ast.add_here_this_as_next(varp, newp);
            }
            self.split_varps.insert(varp, varps);
        }
        // Create the component AstVarScopes
        let scopep = ast
            .var_scope_data(vscp)
            .scopep
            .expect("VarScope without Scope");
        let flp = ast.fileline(vscp);
        let varps = self.split_varps[&varp].clone();
        for (i, &cvarp) in varps.iter().enumerate() {
            let newp = ast.new_var_scope(flp, scopep, cvarp);
            let c = self.component_of(ast, placep, i);
            self.places[c].vscp = Some(newp);
            ast.add_here_this_as_next(vscp, newp);
        }
    }

    /// Add the copy to the unsplit Place at its end
    fn add_copy(&mut self, ast: &Ast, placep: PlaceId, copy: PlaceCopy) {
        assert!(!self.places[placep].split, "Copy added to a split Place");
        // If a Place is not splittable, only the other end matters, no need to attach
        if !self.places[placep].splittable {
            return;
        }
        // Add the copy to the Place
        self.places[placep].copies.push(copy);
        // Covering only a portion of a packed Place makes it want to be split, so the copy
        // becomes copies within its components, aligning both ends
        let dtypep = self.places[placep].dtypep;
        if !Self::is_packed(ast, dtypep) {
            return;
        }
        if copy.lsb != 0 || copy.width != ast.width(ast.skip_refp(dtypep)) {
            self.places[placep].wants_split = true;
            self.enqueue(placep);
        }
    }

    /// A new copy between `width` bits of Place `ap` from `a_lsb`, and of `bp` from `b_lsb`,
    /// or between the whole of them if unpacked
    fn new_copy(
        &mut self,
        ast: &Ast,
        ap: PlaceId,
        a_lsb: i32,
        bp: PlaceId,
        b_lsb: i32,
        width: i32,
    ) {
        assert!(ap != bp, "Copy within a Place");
        self.add_copy(
            ast,
            ap,
            PlaceCopy {
                otherp: bp,
                lsb: a_lsb,
                other_lsb: b_lsb,
                width,
            },
        );
        self.add_copy(
            ast,
            bp,
            PlaceCopy {
                otherp: ap,
                lsb: b_lsb,
                other_lsb: a_lsb,
                width,
            },
        );
    }

    /// Split the copy of split Place `placep` into copies between its components, and for
    /// packed, the corresponding bits of the other end, or for unpacked, the components of the
    /// other end, which then wants to be split too
    fn split_copy(&mut self, ast: &Ast, placep: PlaceId, copy: PlaceCopy) {
        let otherp = copy.otherp;
        let pdt = self.places[placep].dtypep;

        // If packed, split the copy based on the components of this place being split
        if Self::is_packed(ast, pdt) {
            let comps = self.dtype_components(ast, pdt);
            // For each component of this place covered by the copy, add copy with other side
            let lsb = copy.lsb;
            let msb = copy.lsb + copy.width - 1;
            let first = self.component_index(ast, pdt, lsb);
            let mut i = first;
            while i < comps.len() && comps[i].lsb <= msb {
                let comp = comps[i];
                let part_lsb = lsb.max(comp.lsb);
                let part_msb = msb.min(comp.msb);
                let child = self.component_of(ast, placep, i);
                self.new_copy(
                    ast,
                    child,
                    part_lsb - comp.lsb,
                    otherp,
                    copy.other_lsb + part_lsb - lsb,
                    part_msb - part_lsb + 1,
                );
                i += 1;
            }
            return;
        }

        // Unpacked copy of a split place: the other end wants to be split too
        self.places[otherp].wants_split = true;
        self.enqueue(otherp);
        // The sides are the same shape, so pairwise whole copies
        let size = self.dtype_components(ast, pdt).len();
        for i in 0..size {
            let ap = self.component_of(ast, placep, i);
            if !self.places[ap].splittable {
                continue;
            }
            let bp = self.component_of(ast, otherp, i);
            if !self.places[bp].splittable {
                continue;
            }
            let w = ast.width(ast.skip_refp(self.places[ap].dtypep));
            self.new_copy(ast, ap, 0, bp, 0, w);
        }
    }

    /// Split the Place
    fn split_place(&mut self, ast: &mut Ast, placep: PlaceId) {
        assert!(!self.places[placep].split, "Place split twice");
        // It is now split
        self.places[placep].split = true;
        // Create its components
        self.create_components(ast, placep);
        // Enqueue the components that want to be split
        let pdt = self.places[placep].dtypep;
        let size = self.dtype_components(ast, pdt).len();
        for i in 0..size {
            let c = self.component_of(ast, placep, i);
            self.enqueue(c);
        }
        // Split the copies covering it, unless the other end is split, which split it already
        let copies = std::mem::take(&mut self.places[placep].copies);
        for copy in copies {
            if !self.places[copy.otherp].split {
                self.split_copy(ast, placep, copy);
            }
        }
        self.places[placep].copies.clear();
    }

    fn decide(&mut self, ast: &mut Ast) {
        // Enqueue the original variables
        for placep in self.rootps.clone() {
            self.enqueue(placep);
        }
        // Split enqueued places, which might make others splittable, repeat until done
        while let Some(placep) = self.worklist.pop() {
            self.places[placep].queued = false;
            self.split_place(ast, placep);
        }
        let st = &mut self.ctx.diag.stats;
        st.add(
            "Optimizations, Decompose, unpacked variables split",
            self.stat_split_unpacked_orig,
        );
        st.add(
            "Optimizations, Decompose, packed variables split",
            self.stat_split_packed_orig,
        );
        st.add(
            "Optimizations, Decompose, unpacked components split further",
            self.stat_split_unpacked_comp,
        );
        st.add(
            "Optimizations, Decompose, packed components split further",
            self.stat_split_packed_comp,
        );
    }
}

// ---------------------------------------------------------------------------------------
// DecomposeRewrite: replacing the references to the split places

impl Decompose<'_> {
    /// Reference to the AstVarScope of the Place
    fn new_ref(&self, ast: &mut Ast, flp: FileLineId, placep: PlaceId, access: VAccess) -> NodeId {
        let vscp = self.places[placep].vscp.expect("Place without AstVarScope");
        ast.new_var_ref_vscp(flp, vscp, access)
    }

    /// Replace the longest prefix of the select chain addressing a component of a split Place
    /// with a reference to the component
    fn rewrite_chain(&mut self, ast: &mut Ast, chain: &[Select]) {
        // The last component selected of a split Place, so all before it are too
        let mut selectp: Option<Select> = None;
        for select in chain {
            let parent = self.places[select.placep].parentp.expect("component");
            if self.places[parent].split {
                selectp = Some(*select);
            }
        }
        let Some(selectp) = selectp else { return };
        let exprp = selectp.exprp;
        // The access of the variable reference at the root of the chain, under the first select
        let access = {
            let mut rootp = chain[0].exprp;
            loop {
                match ast.kind(rootp) {
                    NodeKind::ArraySel | NodeKind::StructSel | NodeKind::Sel => {
                        rootp = ast.op1p(rootp).expect("select fromp");
                    }
                    _ => break ast.var_ref_data(rootp).access,
                }
            }
        };
        let flp = ast.fileline(exprp);
        let mut newp = self.new_ref(ast, flp, selectp.placep, access);
        if ast.kind(exprp) == NodeKind::Sel {
            let width = ast.sel_data(exprp).width_const;
            if width != ast.width(newp) {
                newp = ast.new_sel_const(&mut self.dt, flp, newp, selectp.lsb, width, 0);
            }
        }
        ast.replace_with(exprp, newp);
        ast.push_deletep(exprp);
    }

    /// Select component `idx` of `fromp`, with the components of aggregate `dtypep`
    fn new_select(&mut self, ast: &mut Ast, fromp: NodeId, dtypep: NodeId, idx: usize) -> NodeId {
        let flp = ast.fileline(fromp);
        let comp = self.dtype_components(ast, dtypep)[idx];
        // If Packed, it's a Sel of the bits
        if Self::is_packed(ast, dtypep) {
            let selp = ast.new_sel_const(
                &mut self.dt,
                flp,
                fromp,
                comp.lsb,
                ast.width(ast.skip_refp(comp.dtypep)),
                0,
            );
            ast.set_dtype(selp, Some(comp.dtypep));
            return selp;
        }
        // If unpacked array, it's an ArraySel
        if ast.kind(ast.skip_refp(dtypep)) == NodeKind::UnpackArrayDType {
            let bitp = ast.new_const_u32(&mut self.dt, flp, idx as u32);
            return ast.new_array_sel(flp, fromp, bitp);
        }
        // Otherwise must be an unpacked struct, so a StructSel
        let selp = ast.new_node(NodeKind::StructSel, flp);
        ast.struct_sel_data_mut(selp).name = ast
            .member_d_type_data(comp.memberp.expect("member"))
            .name
            .clone();
        ast.add_op1p(selp, fromp);
        ast.set_dtype(selp, Some(comp.dtypep));
        selp
    }

    /// Leaf terms of a Concat/Replicate tree, in LSB order, or the expression itself if neither
    fn concat_terms(ast: &Ast, nodep: NodeId) -> Vec<NodeId> {
        let mut termps = Vec::new();
        let mut stack = vec![nodep];
        while let Some(exprp) = stack.pop() {
            match ast.kind(exprp) {
                NodeKind::Concat => {
                    stack.push(ast.op1p(exprp).expect("Concat lhsp"));
                    stack.push(ast.op2p(exprp).expect("Concat rhsp"));
                }
                NodeKind::Replicate => {
                    let countp = ast.op2p(exprp).expect("Replicate countp");
                    assert!(ast.kind(countp) == NodeKind::Const, "Replicate count");
                    let n = ast.const_data(countp).num.to_uint();
                    for _ in 0..n {
                        stack.push(ast.op1p(exprp).expect("Replicate srcp"));
                    }
                }
                _ => termps.push(exprp),
            }
        }
        termps
    }

    /// Can bits of `nodep` be selected without evaluating it more than once, see new_slice
    fn is_sliceable(ast: &Ast, nodep: NodeId) -> bool {
        let op = |n: usize| ast.op(nodep, n).expect("operand");
        match ast.kind(nodep) {
            NodeKind::Sel => ast.kind(op(2)) == NodeKind::Const && Self::is_sliceable(ast, op(1)),
            NodeKind::Concat | NodeKind::And | NodeKind::Or | NodeKind::Xor => {
                Self::is_sliceable(ast, op(1)) && Self::is_sliceable(ast, op(2))
            }
            NodeKind::Cond => {
                Self::is_cheap(ast, op(1))
                    && Self::is_sliceable(ast, op(2))
                    && Self::is_sliceable(ast, op(3))
            }
            NodeKind::Extend | NodeKind::Not | NodeKind::Replicate => {
                Self::is_sliceable(ast, op(1))
            }
            _ => Self::is_cheap(ast, nodep),
        }
    }

    /// Select `width` bits of `nodep` from `lsb`, pushing the select into the operands where
    /// the operation allows
    fn new_slice(&mut self, ast: &mut Ast, nodep: NodeId, lsb: i32, width: i32) -> NodeId {
        let flp = ast.fileline(nodep);
        let op = |ast: &Ast, n: usize| ast.op(nodep, n).expect("operand");
        match ast.kind(nodep) {
            // A constant, as a new constant of the bits
            NodeKind::Const => {
                let mut num = Number::new(width);
                num.op_sel(
                    &ast.const_data(nodep).num,
                    (lsb + width - 1) as u32,
                    lsb as u32,
                );
                return ast.new_const_num(&mut self.dt, flp, num);
            }
            // A constant bit select, from the bits of what it selects from
            NodeKind::Sel => {
                let lsbp = op(ast, 2);
                if ast.kind(lsbp) == NodeKind::Const {
                    let base = ast.const_data(lsbp).num.to_sint();
                    let fromp = op(ast, 1);
                    return self.new_slice(ast, fromp, base + lsb, width);
                }
            }
            // A concatenation, from the RHS for the low bits, and the LHS for the high bits
            NodeKind::Concat => {
                let (lhsp, rhsp) = (op(ast, 1), op(ast, 2));
                let r_width = ast.width(rhsp);
                let msb = lsb + width - 1;
                if msb < r_width {
                    return self.new_slice(ast, rhsp, lsb, width);
                }
                if lsb >= r_width {
                    return self.new_slice(ast, lhsp, lsb - r_width, width);
                }
                let l = self.new_slice(ast, lhsp, 0, msb - r_width + 1);
                let r = self.new_slice(ast, rhsp, lsb, r_width - lsb);
                return ast.new_concat(&mut self.dt, flp, l, r);
            }
            NodeKind::Cond => {
                let (c, t, e) = (op(ast, 1), op(ast, 2), op(ast, 3));
                let cc = ast.clone_tree(c, false);
                let tn = self.new_slice(ast, t, lsb, width);
                let en = self.new_slice(ast, e, lsb, width);
                let id = ast.new_node(NodeKind::Cond, flp);
                ast.add_op1p(id, cc);
                ast.add_op2p(id, tn);
                ast.add_op3p(id, en);
                ast.dtype_from(id, tn);
                return id;
            }
            k @ (NodeKind::And | NodeKind::Or | NodeKind::Xor) => {
                let (l, r) = (op(ast, 1), op(ast, 2));
                let ln = self.new_slice(ast, l, lsb, width);
                let rn = self.new_slice(ast, r, lsb, width);
                return ast.new_biop_from_lhs(k, flp, ln, rn);
            }
            // A zero extension, from the operand for its bits, and zeros above
            NodeKind::Extend => {
                let lhsp = op(ast, 1);
                let src_width = ast.width(lhsp);
                let msb = lsb + width - 1;
                if msb < src_width {
                    return self.new_slice(ast, lhsp, lsb, width);
                }
                if lsb >= src_width {
                    return ast.new_const_widthed(&mut self.dt, flp, width, 0);
                }
                let z = ast.new_const_widthed(&mut self.dt, flp, msb - src_width + 1, 0);
                let s = self.new_slice(ast, lhsp, lsb, src_width - lsb);
                return ast.new_concat(&mut self.dt, flp, z, s);
            }
            NodeKind::Not => {
                let l = op(ast, 1);
                let ln = self.new_slice(ast, l, lsb, width);
                return ast.new_not(flp, ln);
            }
            // A replication, from the portions of the copies overlapping the bits
            NodeKind::Replicate => {
                let srcp = op(ast, 1);
                let src_width = ast.width(srcp);
                let msb = lsb + width - 1;
                let mut resultp: Option<NodeId> = None;
                let mut copy_lsb = lsb / src_width * src_width;
                while copy_lsb <= msb {
                    let part_lsb = lsb.max(copy_lsb) - copy_lsb;
                    let part_msb = msb.min(copy_lsb + src_width - 1) - copy_lsb;
                    let bitsp = self.new_slice(ast, srcp, part_lsb, part_msb - part_lsb + 1);
                    // Higher bits go to the left
                    resultp = Some(match resultp {
                        Some(r) => ast.new_concat(&mut self.dt, flp, bitsp, r),
                        None => bitsp,
                    });
                    copy_lsb += src_width;
                }
                return resultp.expect("Replicate slice");
            }
            _ => {}
        }
        let clonep = ast.clone_tree(nodep, false);
        if lsb == 0 && width == ast.width(nodep) {
            return clonep;
        }
        ast.new_sel_const(&mut self.dt, flp, clonep, lsb, width, 0)
    }

    /// Values of the components of `nodep`, with the components of `dtypep`: for a reset
    /// cloned from it, for packed assembled from the portions of its terms, otherwise selected
    /// from it
    fn new_assign_rhsps(&mut self, ast: &mut Ast, nodep: NodeId, dtypep: NodeId) -> Vec<NodeId> {
        let comps = self.dtype_components(ast, dtypep);
        let mut valueps = Vec::with_capacity(comps.len());

        // If CReset, it is duplicated for each component
        if ast.kind(nodep) == NodeKind::CReset {
            for comp in &comps {
                let newp = ast.clone_tree(nodep, false);
                ast.set_dtype(newp, Some(comp.dtypep));
                valueps.push(newp);
            }
            return valueps;
        }

        // If packed, assemble each component from the portions of the terms overlapping it.
        // This avoids quadratic cloning then folding if the RHS is a concatenation.
        if Self::is_packed(ast, dtypep) {
            let mut slots: Vec<Option<NodeId>> = vec![None; comps.len()];
            let mut lsb = 0;
            for termp in Self::concat_terms(ast, nodep) {
                let msb = lsb + ast.width(termp) - 1;
                let first = self.component_index(ast, dtypep, lsb);
                let mut i = first;
                while i < comps.len() && comps[i].lsb <= msb {
                    let comp = comps[i];
                    let part_lsb = lsb.max(comp.lsb);
                    let part_msb = msb.min(comp.msb);
                    let flp = ast.fileline(termp);
                    let sp = self.new_slice(ast, termp, part_lsb - lsb, part_msb - part_lsb + 1);
                    slots[i] = Some(match slots[i] {
                        Some(prev) => ast.new_concat(&mut self.dt, flp, sp, prev),
                        None => sp,
                    });
                    i += 1;
                }
                lsb = msb + 1;
            }
            return slots
                .into_iter()
                .map(|s| s.expect("component value"))
                .collect();
        }

        // Otherwise unpacked, so select each component
        for i in 0..comps.len() {
            let c = ast.clone_tree(nodep, false);
            valueps.push(self.new_select(ast, c, dtypep, i));
        }
        valueps
    }

    /// Return the expression holding bits `lsb` to `msb` of the packed Place
    fn new_bits(
        &mut self,
        ast: &mut Ast,
        flp: FileLineId,
        placep: PlaceId,
        lsb: i32,
        msb: i32,
    ) -> NodeId {
        let dtypep = self.places[placep].dtypep;
        // Only splittable packed Places are split
        assert!(
            Self::is_packed(ast, dtypep) || !self.places[placep].split,
            "Bits of non-packed Place"
        );
        // If not split, return the bits selected out of a reference
        if !self.places[placep].split {
            let refp = self.new_ref(ast, flp, placep, VAccess::READ);
            if lsb == 0 && msb == ast.width(ast.skip_refp(dtypep)) - 1 {
                return refp;
            }
            return ast.new_sel_const(&mut self.dt, flp, refp, lsb, msb - lsb + 1, 0);
        }
        // Otherwise, assemble the bits from the components via concatenations
        let comps = self.dtype_components(ast, dtypep);
        let mut resultp: Option<NodeId> = None;
        let first = self.component_index(ast, dtypep, lsb);
        let mut i = first;
        while i < comps.len() && comps[i].lsb <= msb {
            let comp = comps[i];
            let part_lsb = lsb.max(comp.lsb) - comp.lsb;
            let part_msb = msb.min(comp.msb) - comp.lsb;
            let childp = self.places[placep].childrenp[i].expect("component Place");
            let bitsp = self.new_bits(ast, flp, childp, part_lsb, part_msb);
            resultp = Some(match resultp {
                Some(r) => ast.new_concat(&mut self.dt, flp, bitsp, r),
                None => bitsp,
            });
            i += 1;
        }
        resultp.expect("newBits")
    }

    /// `origp->addHereThisAsNext(origp->cloneType(lhsp, rhsp))`
    fn add_new_assign(ast: &mut Ast, origp: NodeId, lhsp: NodeId, rhsp: NodeId) {
        let kind = ast.kind(origp);
        let fl = ast.fileline(origp);
        let newp = ast.new_node_assign(kind, fl, lhsp, rhsp);
        ast.add_here_this_as_next(origp, newp);
    }

    fn child(&self, placep: PlaceId, i: usize) -> PlaceId {
        self.places[placep].childrenp[i].expect("component Place")
    }

    /// Expand the assignment between two split Places
    fn expand_ss(&mut self, ast: &mut Ast, origp: NodeId, l_placep: PlaceId, r_placep: PlaceId) {
        let flp = ast.fileline(origp);
        let comps = self.dtype_components(ast, self.places[l_placep].dtypep);
        if Self::is_packed(ast, self.places[r_placep].dtypep) {
            for (i, comp) in comps.iter().enumerate() {
                let l_child = self.child(l_placep, i);
                let rp = self.new_bits(ast, flp, r_placep, comp.lsb, comp.msb);
                self.expand(ast, origp, Some(l_child), None, None, Some(rp));
            }
        } else {
            for i in 0..comps.len() {
                let l_child = self.child(l_placep, i);
                let r_child = self.child(r_placep, i);
                self.expand(ast, origp, Some(l_child), None, Some(r_child), None);
            }
        }
    }

    /// Expand the assignment between the split `l_placep` and non split `rhsp`
    fn expand_sn(&mut self, ast: &mut Ast, origp: NodeId, l_placep: PlaceId, rhsp: NodeId) {
        let valueps = self.new_assign_rhsps(ast, rhsp, self.places[l_placep].dtypep);
        for (i, v) in valueps.into_iter().enumerate() {
            let l_child = self.child(l_placep, i);
            self.expand(ast, origp, Some(l_child), None, None, Some(v));
        }
        ast.push_deletep(rhsp);
    }

    /// Expand the assignment between the non split `lhsp` and the split `r_placep`
    fn expand_ns(&mut self, ast: &mut Ast, origp: NodeId, lhsp: NodeId, r_placep: PlaceId) {
        let flp = ast.fileline(origp);
        // If RHS is packed, assign the whole value assembled from the components
        let rdt = self.places[r_placep].dtypep;
        if Self::is_packed(ast, rdt) {
            let w = ast.width(ast.skip_refp(rdt));
            let bits = self.new_bits(ast, flp, r_placep, 0, w - 1);
            Self::add_new_assign(ast, origp, lhsp, bits);
            return;
        }
        // Unpacked of the same shape, component-wise
        let dtypep = Self::dtype_of(ast, lhsp);
        // If the LHS reads its own variable, e.g. 'a[a[0].k] = s', assigning a component could
        // change where the others go, so assemble the value in a temporary, and assign it once.
        // Not for NBAs, as the writes commit after all reads.
        let reads_written_var = ast.kind(origp) != NodeKind::AssignDly && {
            let mut user2: HashMap<NodeId, i32> = HashMap::new();
            !ast.forall_var_refs(lhsp, &mut |ast, refp| {
                let vscp = ast.var_ref_data(refp).var_scopep.expect("VarScope");
                let access = ast.var_ref_data(refp).access;
                let u = user2.entry(vscp).or_insert(0);
                if access.is_write_or_rw() {
                    *u |= 1;
                }
                if access.is_read_or_rw() {
                    *u |= 2;
                }
                *u != 3
            })
        };
        if reads_written_var {
            self.stat_lhs_reads_lhs += 1.0;
            let root = self.places[r_placep].rootp;
            let root_vscp = self.places[root].vscp.expect("Root VarScope");
            let scopep = ast.var_scope_data(root_vscp).scopep.expect("Scope");
            let vscp = self.tmps.make(ast, flp, scopep, dtypep, "");
            let wref = ast.new_var_ref_vscp(flp, vscp, VAccess::WRITE);
            self.expand(ast, origp, None, Some(wref), Some(r_placep), None);
            let rref = ast.new_var_ref_vscp(flp, vscp, VAccess::READ);
            Self::add_new_assign(ast, origp, lhsp, rref);
            return;
        }
        let size = self.dtype_components(ast, dtypep).len();
        for i in 0..size {
            let c = ast.clone_tree(lhsp, false);
            let new_lhsp = self.new_select(ast, c, dtypep, i);
            let r_child = self.child(r_placep, i);
            self.expand(ast, origp, None, Some(new_lhsp), Some(r_child), None);
        }
        ast.push_deletep(lhsp);
    }

    /// Expand the assignment to the LHS from the RHS, into assignments of the type of `origp`,
    /// inserted before it. Each side is either a Place, a component of a split one if not
    /// split itself, or an expression, the other being None. Takes ownership of `lhsp` and
    /// `rhsp`.
    fn expand(
        &mut self,
        ast: &mut Ast,
        origp: NodeId,
        mut l_placep: Option<PlaceId>,
        mut lhsp: Option<NodeId>,
        mut r_placep: Option<PlaceId>,
        mut rhsp: Option<NodeId>,
    ) {
        assert!(
            l_placep.is_some() != lhsp.is_some(),
            "Exactly one of lPlacep or lhsp must be non-null"
        );
        assert!(
            r_placep.is_some() != rhsp.is_some(),
            "Exactly one of rPlacep or rhsp must be non-null"
        );
        let flp = ast.fileline(origp);
        // A Place not split is referenced
        if let Some(l) = l_placep {
            if !self.places[l].split {
                lhsp = Some(self.new_ref(ast, flp, l, VAccess::WRITE));
                l_placep = None;
            }
        }
        if let Some(r) = r_placep {
            if !self.places[r].split {
                rhsp = Some(self.new_ref(ast, flp, r, VAccess::READ));
                r_placep = None;
            }
        }
        match (l_placep, r_placep) {
            (Some(l), Some(r)) => self.expand_ss(ast, origp, l, r),
            (Some(l), None) => self.expand_sn(ast, origp, l, rhsp.expect("rhsp")),
            (None, Some(r)) => self.expand_ns(ast, origp, lhsp.expect("lhsp"), r),
            (None, None) => {
                Self::add_new_assign(ast, origp, lhsp.expect("lhsp"), rhsp.expect("rhsp"));
            }
        }
    }

    /// Will bits `lsb` to `msb` of the Place be in different variables after splitting it?
    fn is_split_between(
        &mut self,
        ast: &Ast,
        mut placep: PlaceId,
        mut lsb: i32,
        mut msb: i32,
    ) -> bool {
        while self.places[placep].split {
            let pdt = self.places[placep].dtypep;
            let idx = self.component_index(ast, pdt, lsb);
            if idx != self.component_index(ast, pdt, msb) {
                return true;
            }
            let comp = self.dtype_components(ast, pdt)[idx];
            lsb -= comp.lsb;
            msb -= comp.lsb;
            placep = self.child(placep, idx);
        }
        false
    }

    /// Assign the RHS terms of `origp` that expanding it to the split `l_placep` would
    /// evaluate more than once, or that are impure, to temporaries before `origp`
    fn hoist_terms(&mut self, ast: &mut Ast, origp: NodeId, l_placep: PlaceId) {
        let rhsp = ast.op1p(origp).expect("Assign rhsp");
        let termps = Self::concat_terms(ast, rhsp);
        // A replicated term appears multiple times, so would be evaluated once for each
        let mut user2: HashMap<NodeId, u64> = HashMap::new();
        for &t in &termps {
            *user2.entry(t).or_insert(0) += 1;
        }
        // Hoist the terms, each once, before the assignment
        let root = self.places[l_placep].rootp;
        let root_vscp = self.places[root].vscp.expect("Root VarScope");
        let scopep = ast.var_scope_data(root_vscp).scopep.expect("Scope");
        let mut lsb = 0;
        for termp in termps {
            let t_lsb = lsb;
            let t_msb = lsb + ast.width(termp) - 1;
            lsb = t_msb + 1;

            // Already decided, for a replicated term
            if user2[&termp] == 0 {
                continue;
            }
            // Cheap to select from
            if Self::is_cheap(ast, termp) {
                user2.insert(termp, 0);
                continue;
            }
            // No need to hoist if pure, appears once, and lands in one assignment
            if is_pure(ast, termp)
                && user2[&termp] == 1
                && !self.is_split_between(ast, l_placep, t_lsb, t_msb)
            {
                continue;
            }
            // Bits can be selected without evaluating it more than once
            if Self::is_sliceable(ast, termp) {
                user2.insert(termp, 0);
                self.stat_sliced += 1.0;
                continue;
            }

            // Hoist this term to a temporary assignment before the original
            user2.insert(termp, 0);
            self.stat_hoisted += 1.0;
            let flp = ast.fileline(termp);
            let dt = ast.dtype(termp).expect("term dtype");
            let vscp = self.tmps.make(ast, flp, scopep, dt, "");
            let rref = ast.new_var_ref_vscp(flp, vscp, VAccess::READ);
            ast.replace_with(termp, rref);
            let tmp_refp = ast.new_var_ref_vscp(flp, vscp, VAccess::WRITE);
            let asgn = ast.new_node_assign(NodeKind::Assign, flp, tmp_refp, termp);
            ast.add_here_this_as_next(origp, asgn);
        }
    }

    /// Mark the AstVarScopes of the components of the split `placep`, at any depth
    fn mark_components(&self, placep: PlaceId, marked: &mut HashSet<NodeId>) {
        for &childp in &self.places[placep].childrenp {
            let childp = childp.expect("component Place");
            marked.insert(self.places[childp].vscp.expect("component VarScope"));
            if self.places[childp].split {
                self.mark_components(childp, marked);
            }
        }
    }

    /// Expand the assignment, if a side is split
    fn rewrite_assignment(&mut self, ast: &mut Ast, assignment: Assignment) {
        let l_placep = assignment.l_placep;
        let r_placep = assignment.r_placep;
        let l_split = l_placep.is_some_and(|p| self.places[p].split);
        let r_split = r_placep.is_some_and(|p| self.places[p].split);
        // Nothing to do if neither side is split
        if !l_split && !r_split {
            return;
        }

        let origp = assignment.assp;

        // If the RHS expression reads components of the LHS, e.g. 's = {s.b, s.a}', expanding
        // would read components already written, so assign it to a temporary first. Not for
        // NBAs, as the writes commit after all reads. The LHS reading the RHS is fine, e.g.
        // 'a[s.i] = s', as the expansion only writes the LHS, so the RHS reads the same values
        // in every expanded assignment, unless they overlap, but then the RHS reads the LHS.
        if l_split && !r_split && ast.kind(origp) != NodeKind::AssignDly {
            let l = l_placep.expect("lPlacep");
            let mut marked = HashSet::new();
            self.mark_components(l, &mut marked);
            let rhsp = ast.op1p(origp).expect("Assign rhsp");
            let reads = !ast.forall_var_refs(rhsp, &mut |ast, refp| {
                !marked.contains(&ast.var_ref_data(refp).var_scopep.expect("VarScope"))
            });
            if reads {
                let flp = ast.fileline(rhsp);
                let root = self.places[l].rootp;
                let root_vscp = self.places[root].vscp.expect("Root VarScope");
                let scopep = ast.var_scope_data(root_vscp).scopep.expect("Scope");
                let dt = Self::dtype_of(ast, rhsp);
                let vscp = self.tmps.make(ast, flp, scopep, dt, "");
                let rref = ast.new_var_ref_vscp(flp, vscp, VAccess::READ);
                ast.replace_with(rhsp, rref);
                let tmp_refp = ast.new_var_ref_vscp(flp, vscp, VAccess::WRITE);
                let asgn = ast.new_node_assign(NodeKind::Assign, flp, tmp_refp, rhsp);
                ast.add_here_this_as_next(origp, asgn);
                self.stat_rhs_reads_lhs += 1.0;
            }
        }
        // Hoist the terms of a packed RHS that would be evaluated more than once
        if l_split && !r_split {
            let l = l_placep.expect("lPlacep");
            if Self::is_packed(ast, self.places[l].dtypep) {
                self.hoist_terms(ast, origp, l);
            }
        }
        let lhsp = {
            let l = ast.op2p(origp).expect("Assign lhsp");
            ast.unlink_fr_back_nolink(l)
        };
        let rhsp = {
            let r = ast.op1p(origp).expect("Assign rhsp");
            ast.unlink_fr_back_nolink(r)
        };
        // A side is used if not split, otherwise its components are
        self.expand(
            ast,
            origp,
            if l_split { l_placep } else { None },
            if l_split { None } else { Some(lhsp) },
            if r_split { r_placep } else { None },
            if r_split { None } else { Some(rhsp) },
        );
        if l_split {
            ast.push_deletep(lhsp);
        }
        if r_split {
            ast.push_deletep(rhsp);
        }
        let un = ast.unlink_fr_back_nolink(origp);
        ast.push_deletep(un);
    }

    /// The combinational AstActive of the scope, cached
    fn combo_active(&mut self, ast: &mut Ast, scopep: NodeId) -> NodeId {
        if let Some(&a) = self.scope_combo.get(&scopep) {
            return a;
        }
        let a = ast
            .scope_combo_activep(scopep, true)
            .expect("comboActivep(true)");
        self.scope_combo.insert(scopep, a);
        a
    }

    /// Drive the split Place `placep` from its components, recursively, so the original
    /// variable has its value available.
    fn drive_from_components(&mut self, ast: &mut Ast, placep: PlaceId, activep: NodeId) {
        if !self.places[placep].split {
            return;
        }
        let vscp = self.places[placep].vscp.expect("Place VarScope");
        let flp = ast.fileline(vscp);
        for i in 0..self.places[placep].childrenp.len() {
            let childp = self.child(placep, i);
            self.drive_from_components(ast, childp, activep);
            let cvscp = self.places[childp].vscp.expect("component VarScope");
            let rhsp = ast.new_var_ref_vscp(flp, cvscp, VAccess::READ);
            let lhs_refp = ast.new_var_ref_vscp(flp, vscp, VAccess::WRITE);
            let pdt = self.places[placep].dtypep;
            let lhsp = self.new_select(ast, lhs_refp, pdt, i);
            let asgn = ast.new_node_assign(NodeKind::AssignW, flp, lhsp, rhsp);
            let always = ast.new_always_assignw(asgn);
            ast.add_op2p(activep, always); // addStmtsp
        }
    }

    fn rewrite(&mut self, ast: &mut Ast) {
        // Rewrite the references: the select chains, then expand the assignments, so the
        // clones of their sides are rewritten already
        for chain in std::mem::take(&mut self.chains) {
            self.rewrite_chain(ast, &chain);
        }
        for assignment in std::mem::take(&mut self.assignments) {
            self.rewrite_assignment(ast, assignment);
        }

        // Drive variables that must be kept from their components
        for placep in self.rootps.clone() {
            if !self.places[placep].split {
                continue;
            }
            let vscp = self.places[placep].vscp.expect("Root VarScope");
            let varp = ast.var_scope_data(vscp).varp.expect("Var");
            // Only traced ones at this point
            if !(ast.var_data(varp).trace && ast.var_scope_data(vscp).trace) {
                continue;
            }
            let scopep = ast.var_scope_data(vscp).scopep.expect("Scope");
            let activep = self.combo_active(ast, scopep);
            self.drive_from_components(ast, placep, activep);
        }

        let st = &mut self.ctx.diag.stats;
        st.add("Optimizations, Decompose, terms hoisted", self.stat_hoisted);
        st.add("Optimizations, Decompose, terms sliced", self.stat_sliced);
        st.add(
            "Optimizations, Decompose, RHS reading LHS hoisted",
            self.stat_rhs_reads_lhs,
        );
        st.add(
            "Optimizations, Decompose, LHS reading LHS assembled",
            self.stat_lhs_reads_lhs,
        );
    }
}

/// `V3Decompose::decomposeAll`
pub fn decompose_all(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) {
    let tt = ast
        .netlist_data(netlist)
        .type_tablep
        .expect("Netlist without TypeTable");
    let mut v = Decompose {
        ctx,
        dt: DTypeTable::new(tt),
        dtype_components: HashMap::new(),
        places: Vec::new(),
        vscp_places: HashMap::new(),
        rootps: Vec::new(),
        chains: Vec::new(),
        assignments: Vec::new(),
        var_user1: HashMap::new(),
        struct_annotated: HashSet::new(),
        member_index: HashMap::new(),
        node_place: HashMap::new(),
        assignp: None,
        split_warn_off: HashSet::new(),
        worklist: Vec::new(),
        split_varps: HashMap::new(),
        stat_split_unpacked_orig: 0.0,
        stat_split_packed_orig: 0.0,
        stat_split_unpacked_comp: 0.0,
        stat_split_packed_comp: 0.0,
        tmps: SharedTmps::new("__VdecompHoisted", VVarType::MODULETEMP),
        scope_combo: HashMap::new(),
        stat_hoisted: 0.0,
        stat_sliced: 0.0,
        stat_rhs_reads_lhs: 0.0,
        stat_lhs_reads_lhs: 0.0,
    };
    // Record
    ast.accept(&mut v, netlist);
    // Block the original Places that became ineligible during traversal only
    for placep in v.rootps.clone() {
        let vscp = v.places[placep].vscp.expect("Root VarScope");
        let varp = ast.var_scope_data(vscp).varp.expect("Var");
        if !v.is_eligible(ast, varp) {
            v.places[placep].splittable = false;
        }
    }
    // Decision
    v.decide(ast);
    // Rewrite
    v.rewrite(ast);
    ast.do_deletes(); // ~DecomposeRewrite (VNDeleter)
}
