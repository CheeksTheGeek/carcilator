// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Top level: design, definitions, instances, variables, processes, functions (spec section 2).

use crate::body::{Body, BodyId};
use crate::define_id;
use crate::index::IndexVec;
use crate::ops::EventExpr;
use crate::place::HierPlace;
use crate::types::{
    ClassId, Const, SourceMap, SrcLoc, Symbol, TimeScale, TimeUnit, TypeId, TypeTable,
};

define_id!(
    /// Definition.
    DefId,
    "def"
);
define_id!(
    /// Package.
    PkgId,
    "pkg"
);
define_id!(
    /// Instance.
    InstId,
    "inst"
);
define_id!(
    /// Variable in a definition or package.
    VarId,
    "v"
);
define_id!(
    /// Process in a definition.
    ProcId,
    "p"
);
define_id!(
    /// Function/task in a definition or package.
    FuncId,
    "f"
);
define_id!(
    /// DPI import.
    ImportId,
    "imp"
);

/// The whole elaborated design.
#[derive(Clone, Debug)]
pub struct Design {
    /// Interned types.
    pub types: TypeTable,
    /// Unique elaborated bodies.
    pub defs: IndexVec<DefId, Definition>,
    /// Packages.
    pub packages: IndexVec<PkgId, Package>,
    /// Classes.
    pub classes: IndexVec<ClassId, Class>,
    /// DPI imports.
    pub imports: IndexVec<ImportId, DpiImport>,
    /// The instance hierarchy.
    pub insts: IndexVec<InstId, Instance>,
    /// Roots of the hierarchy.
    pub tops: Vec<InstId>,
    /// Global timescale.
    pub timescale: TimeScale,
    /// File table.
    pub files: SourceMap,
}

impl Default for Design {
    fn default() -> Self {
        Self::new()
    }
}

impl Design {
    /// Empty design.
    pub fn new() -> Self {
        Design {
            types: TypeTable::new(),
            defs: IndexVec::new(),
            packages: IndexVec::new(),
            classes: IndexVec::new(),
            imports: IndexVec::new(),
            insts: IndexVec::new(),
            tops: Vec::new(),
            timescale: TimeScale::default(),
            files: SourceMap::default(),
        }
    }
}

/// A DPI-C import declaration.
#[derive(Clone, PartialEq, Debug)]
pub struct DpiImport {
    /// C name.
    pub name: Symbol,
    /// Argument types.
    pub args: Vec<TypeId>,
    /// Return type.
    pub ret: TypeId,
}

/// A class (minimal: fields and methods; semantics are not implemented by the interpreter yet).
#[derive(Clone, Debug)]
pub struct Class {
    /// Name.
    pub name: Symbol,
    /// Base class.
    pub base: Option<ClassId>,
    /// Fields.
    pub fields: Vec<(Symbol, TypeId)>,
    /// Methods.
    pub funcs: IndexVec<FuncId, Func>,
    /// Method bodies.
    pub bodies: IndexVec<BodyId, Body>,
}

/// A package: variables and subroutines.
#[derive(Clone, Debug)]
pub struct Package {
    /// Name.
    pub name: Symbol,
    /// Variables.
    pub vars: IndexVec<VarId, Var>,
    /// Functions and tasks.
    pub funcs: IndexVec<FuncId, Func>,
    /// Bodies.
    pub bodies: IndexVec<BodyId, Body>,
    /// Location.
    pub loc: SrcLoc,
}

/// Kinds of definition.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum DefKind {
    Module,
    Interface,
    /// Program blocks run their processes in the reactive region.
    Program,
}

/// A unique elaborated body.
#[derive(Clone, Debug)]
pub struct Definition {
    /// Name.
    pub name: Symbol,
    /// Kind.
    pub kind: DefKind,
    /// `timeunit`.
    pub time_unit: TimeUnit,
    /// `timeprecision`.
    pub time_precision: TimeUnit,
    /// Ports, nets, variables, parameters.
    pub vars: IndexVec<VarId, Var>,
    /// Processes.
    pub procs: IndexVec<ProcId, Process>,
    /// Functions and tasks.
    pub funcs: IndexVec<FuncId, Func>,
    /// All bodies.
    pub bodies: IndexVec<BodyId, Body>,
    /// Modports (interfaces only).
    pub modports: Vec<Modport>,
    /// Location.
    pub loc: SrcLoc,
}

impl Definition {
    /// Empty definition.
    pub fn new(name: &str, kind: DefKind) -> Self {
        Definition {
            name: Symbol::new(name),
            kind,
            time_unit: TimeUnit::PS,
            time_precision: TimeUnit::PS,
            vars: IndexVec::new(),
            procs: IndexVec::new(),
            funcs: IndexVec::new(),
            bodies: IndexVec::new(),
            modports: Vec::new(),
            loc: SrcLoc::NONE,
        }
    }
}

/// A modport: named subset of an interface's variables with directions.
#[derive(Clone, PartialEq, Debug)]
pub struct Modport {
    /// Name.
    pub name: Symbol,
    /// Members.
    pub members: Vec<(VarId, PortDir)>,
}

/// Port direction.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum PortDir {
    Input,
    Output,
    Inout,
    Ref,
}

/// Variable lifetime.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Lifetime {
    Static,
    Automatic,
}

/// Net types.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum NetKind {
    Wire,
    Tri,
    Wand,
    Wor,
    Triand,
    Trior,
    Tri0,
    Tri1,
    Supply0,
    Supply1,
    Trireg,
    Uwire,
    /// User-defined nettype.
    User,
}

/// How multiple drivers of a net combine.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Resolution {
    /// `wire`/`tri`/`uwire`: conflicting drivers give X.
    Wire,
    /// `wand`/`triand`: 0 dominates.
    Wand,
    /// `wor`/`trior`: 1 dominates.
    Wor,
    /// Undriven nets read 0.
    Tri0,
    /// Undriven nets read 1.
    Tri1,
    /// Undriven nets keep their last value.
    Trireg,
    /// A user resolution function.
    User(FuncId),
}

/// What kind of storage a `Var` is.
#[derive(Clone, PartialEq, Debug)]
pub enum VarKind {
    /// A port (the storage is a variable; resolution happens on the net it connects to).
    Port { dir: PortDir },
    /// A net with driver resolution.
    Net {
        kind: NetKind,
        resolution: Resolution,
    },
    /// A variable.
    Variable { lifetime: Lifetime },
    /// A parameter, as a constant.
    Param { value: Const },
}

/// Attributes from metacomments / `.vlt`.
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct VarAttrs {
    /// `public`.
    pub public: bool,
    /// Excluded from tracing.
    pub no_trace: bool,
    /// `split_var`.
    pub split_var: bool,
    /// `isolate_assignments`.
    pub isolate: bool,
}

/// A variable.
#[derive(Clone, PartialEq, Debug)]
pub struct Var {
    /// Name.
    pub name: Symbol,
    /// Type.
    pub ty: TypeId,
    /// Kind.
    pub kind: VarKind,
    /// Declaration initializer: a body returning the initial value (time-0 semantics).
    pub init: Option<BodyId>,
    /// Attributes.
    pub attrs: VarAttrs,
    /// Location.
    pub loc: SrcLoc,
}

/// Process kinds.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ProcKind {
    ContAssign,
    Initial,
    Final,
    Always,
    AlwaysComb,
    AlwaysLatch,
    AlwaysFF,
}

/// When a process runs.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Sensitivity {
    /// The body runs each time the explicit event expression fires (after first waiting for it).
    Explicit(EventExpr),
    /// The body runs when anything it reads changes; the read set is computed from the body
    /// (functions included; for `AlwaysComb` variables written in the block are excluded).
    Implicit,
    /// No implicit waiting: `Initial`/`Final` run once; `Always` restarts when the body ends.
    None,
}

/// A process.
#[derive(Clone, PartialEq, Debug)]
pub struct Process {
    /// Kind.
    pub kind: ProcKind,
    /// Sensitivity.
    pub sens: Sensitivity,
    /// The body.
    pub body: BodyId,
    /// Location.
    pub loc: SrcLoc,
}

/// Function or task.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum FuncKind {
    Function,
    /// May contain suspension terminators.
    Task,
}

/// Function or task.
#[derive(Clone, PartialEq, Debug)]
pub struct Func {
    /// Name.
    pub name: Symbol,
    /// Function or task.
    pub kind: FuncKind,
    /// Return type (`Void` for tasks / void functions).
    pub ret: TypeId,
    /// Lifetime.
    pub lifetime: Lifetime,
    /// Body; `Body::params` lists the argument locals.
    pub body: BodyId,
    /// Location.
    pub loc: SrcLoc,
}

/// An elaborated instance.
#[derive(Clone, Debug)]
pub struct Instance {
    /// Instance name.
    pub name: Symbol,
    /// Definition.
    pub def: DefId,
    /// Parent.
    pub parent: Option<InstId>,
    /// Children in declaration order.
    pub children: Vec<InstId>,
    /// One per port of the definition, in port order.
    pub ports: Vec<PortBinding>,
    /// Location.
    pub loc: SrcLoc,
}

/// How a port connects.
#[derive(Clone, PartialEq, Debug)]
pub enum PortBinding {
    /// Input or output: a continuous connection. `conn` is a body of the *parent's* definition,
    /// run as an implicitly-sensitive continuous-assign process in the parent instance; it reads
    /// and writes the child port through `Place::Hier(HierPath::child(i), port)`.
    Connect { port: VarId, conn: BodyId },
    /// inout / ref / interface: the child port aliases parent storage.
    Alias { port: VarId, target: HierPlace },
    /// Not connected.
    Unconnected { port: VarId },
}
