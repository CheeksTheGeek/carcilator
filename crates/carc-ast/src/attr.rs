// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Value types of V3AstAttr.h / V3Options.h that the arena and the dump need.
//!
//! Enums that nothing in this crate inspects stay the generated `struct X(pub u32)`
//! placeholders (the `u32` is the C++ enumerator ordinal); the ones used by the
//! dump get associated constants and `ascii()` here, and the three composite types
//! the node payloads embed (`VNumRange`, `VBasicTypeKey`, `VBasicDTypeKwd`) plus
//! `VTimescale` (default `NONE`, not 0) are real definitions.
#![allow(missing_docs)]

use crate::data::{
    VAccess, VAlwaysKwd, VBaseOverride, VBoolOrUnknown, VBranchPred, VCStmtType, VCaseType,
    VDirection, VDisplayType, VEdgeType, VFwdType, VJoinType, VLifetime, VOptionBool, VPragmaType,
    VRandAttr, VSigning, VSystemCSectionType, VVarType,
};

macro_rules! ordinals {
    ($ty:ident { $($name:ident = $v:expr => $ascii:expr),+ $(,)? }) => {
        impl $ty {
            $(pub const $name: $ty = $ty($v);)+
            /// C++ `ascii()`.
            pub fn ascii(self) -> &'static str {
                match self.0 {
                    $($v => $ascii,)+
                    _ => "%E-bad",
                }
            }
            /// Inverse of `ascii()` (first enumerator with that text).
            pub fn from_ascii(s: &str) -> Option<$ty> {
                $(if s == $ascii { return Some($ty($v)); })+
                None
            }
        }
    };
}

// V3AstAttr.h:66
ordinals!(VAccess { READ = 0 => "RD", WRITE = 1 => "WR", READWRITE = 2 => "RW", NOCHANGE = 3 => "--" });
impl VAccess {
    /// V3AstAttr.h:74 `VAccess::arrow()`.
    pub fn arrow(self) -> &'static str {
        ["[RV] <-", "[LV] =>", "[LRV] <=>", "--"][self.0 as usize]
    }
    /// V3AstAttr.h:66 `VAccess::isReadOnly()`.
    pub fn is_read_only(self) -> bool {
        self == VAccess::READ
    }
    /// `isReadOrRW()`.
    pub fn is_read_or_rw(self) -> bool {
        self == VAccess::READ || self == VAccess::READWRITE
    }
    /// `isWriteOrRW()`.
    pub fn is_write_or_rw(self) -> bool {
        self == VAccess::WRITE || self == VAccess::READWRITE
    }
    /// `isRW()`.
    pub fn is_rw(self) -> bool {
        self == VAccess::READWRITE
    }
}
// V3AstAttr.h:110
ordinals!(VAlwaysKwd {
    ALWAYS = 0 => "always", ALWAYS_FF = 1 => "always_ff", ALWAYS_LATCH = 2 => "always_latch",
    ALWAYS_COMB = 3 => "always_comb", CONT_ASSIGN = 4 => "cont_assign"
});
// V3AstAttr.h:827 (ascii() is the long form; see `ascii_short`)
ordinals!(VBranchPred { UNKNOWN = 0 => "", LIKELY = 1 => "VL_LIKELY", UNLIKELY = 2 => "VL_UNLIKELY" });
impl VBranchPred {
    /// V3AstAttr.h:846 `asciiShort()`.
    pub fn ascii_short(self) -> &'static str {
        ["", "L", "!L"][self.0 as usize]
    }
}
// V3AstAttr.h:1254
ordinals!(VCaseType {
    CASE = 0 => "CASE", CASEX = 1 => "CASEX", CASEZ = 2 => "CASEZ", CASEINSIDE = 3 => "CASEINSIDE",
    CASEMATCHES = 4 => "CASEMATCHES", RANDSEQUENCE = 5 => "RANDSEQUENCE"
});
// V3AstAttr.h:1466
ordinals!(VDirection {
    NONE = 0 => "NONE", INPUT = 1 => "INPUT", OUTPUT = 2 => "OUTPUT", INOUT = 3 => "INOUT",
    REF = 4 => "REF", CONSTREF = 5 => "CONSTREF"
});
impl VDirection {
    /// `isAny()`.
    pub fn is_any(self) -> bool {
        self.0 != 0
    }
    // `pinAccess()` / `isNonOutput()` live in `value_methods.rs` with the other
    // `VDirection` predicates.
}
// V3AstAttr.h:1602
ordinals!(VEdgeType {
    CHANGED = 0 => "CHANGED", BOTHEDGE = 1 => "BOTH", POSEDGE = 2 => "POS", NEGEDGE = 3 => "NEG",
    EVENT = 4 => "EVENT", TRUE = 5 => "TRUE", INITIAL_NBA = 6 => "ET_INITIAL_NBA",
    COMBO = 7 => "COMBO", COMBO_STAR = 8 => "COMBO_STAR", HYBRID = 9 => "HYBRID",
    STATIC = 10 => "STATIC", INITIAL = 11 => "INITIAL", FINAL = 12 => "FINAL", NEVER = 13 => "NEVER"
});
// V3AstAttr.h:1862
ordinals!(VJoinType { JOIN = 0 => "JOIN", JOIN_ANY = 1 => "JOIN_ANY", JOIN_NONE = 2 => "JOIN_NONE" });
// V3AstAttr.h:1898
ordinals!(VLifetime {
    NONE = 0 => "NONE", AUTOMATIC_EXPLICIT = 1 => "VAUTOM", AUTOMATIC_IMPLICIT = 2 => "VAUTOMI",
    STATIC_EXPLICIT = 3 => "VSTATIC", STATIC_IMPLICIT = 4 => "VSTATICI"
});
// V3AstAttr.h:2045
ordinals!(VPragmaType {
    COVERAGE_BLOCK_OFF = 0 => "COVERAGE_BLOCK_OFF", HIER_BLOCK = 1 => "HIER_BLOCK",
    HIER_PARAMS = 2 => "HIER_PARAMS", INLINE_MODULE = 3 => "INLINE_MODULE",
    NO_INLINE_MODULE = 4 => "NO_INLINE_MODULE", NO_INLINE_TASK = 5 => "NO_INLINE_TASK",
    PUBLIC_MODULE = 6 => "PUBLIC_MODULE", PUBLIC_TASK = 7 => "PUBLIC_TASK",
    TIMEUNIT_SET = 8 => "TIMEUNIT_SET", UNROLL_DISABLE = 9 => "UNROLL_DISABLE",
    UNROLL_FULL = 10 => "UNROLL_FULL", FULL_CASE = 11 => "FULL_CASE",
    PARALLEL_CASE = 12 => "PARALLEL_CASE", VERILATOR_LIB = 13 => "VERILATOR_LIB"
});
// V3AstAttr.h:2104
ordinals!(VRandAttr { NONE = 0 => "NONE", RAND = 1 => "RAND", RAND_CYCLIC = 2 => "RANDC", RAND_INLINE = 3 => "RAND_INLINE" });
// V3AstAttr.h:2171
ordinals!(VSigning { UNSIGNED = 0 => "UNSIGNED", SIGNED = 1 => "SIGNED", NOSIGN = 2 => "NOSIGN" });
impl VSigning {
    pub fn is_signed(self) -> bool {
        self.0 == 1
    }
    pub fn is_nosign(self) -> bool {
        self.0 == 2
    }
    pub fn from_bool(signed: bool) -> VSigning {
        if signed {
            VSigning::SIGNED
        } else {
            VSigning::UNSIGNED
        }
    }
}
// V3AstAttr.h:792 (default is UNKNOWN)
ordinals!(VBoolOrUnknown { FALSE = 0 => "FALSE", TRUE = 1 => "TRUE", UNKNOWN = 2 => "UNK" });
impl VBoolOrUnknown {
    pub fn is_known(self) -> bool {
        self.0 != 2
    }
    pub fn true_known(self) -> bool {
        self.0 == 1
    }
}
// V3Options.h:37
ordinals!(VOptionBool {
    DEFAULT_FALSE = 0 => "DEFAULT_FALSE", DEFAULT_TRUE = 1 => "DEFAULT_TRUE",
    TRUE = 2 => "OPT_TRUE", FALSE = 3 => "OPT_FALSE"
});
// V3AstAttr.h:1538
ordinals!(VDisplayType {
    DISPLAY = 0 => "display", WRITE = 1 => "write", MONITOR = 2 => "monitor", STROBE = 3 => "strobe",
    INFO = 4 => "info", ERROR = 5 => "error", WARNING = 6 => "warning", FATAL = 7 => "fatal"
});
// V3AstAttr.h:1801
ordinals!(VFwdType {
    NONE = 0 => "none", ENUM = 1 => "enum", STRUCT = 2 => "struct", UNION = 3 => "union",
    CLASS = 4 => "class", INTERFACE_CLASS = 5 => "interface class",
    GENERIC_INTERFACE = 6 => "generic interface"
});
// V3AstAttr.h:2237
ordinals!(VSystemCSectionType {
    CTOR = 0 => "`systemc_ctor", DTOR = 1 => "`systemc_dtor", HDR = 2 => "`systemc_header",
    HDR_POST = 3 => "`systemc_header_post", IMP = 4 => "`systemc_implementation",
    IMP_HDR = 5 => "`systemc_imp_header", INT = 6 => "`systemc_interface"
});
// V3AstAttr.h:1212
ordinals!(VCStmtType { NONE = 0 => "none", CTOR_VAR_RESET_CALL = 1 => "ctor_var_reset_call" });
// V3AstAttr.h:445: bit set, 1 = extends, 2 = final, 4 = initial
impl VBaseOverride {
    pub const EXTENDS: u32 = 1;
    pub const FINAL: u32 = 2;
    pub const INITIAL: u32 = 4;
    pub fn is_any(self) -> bool {
        self.0 != 0
    }
    /// `ascii()`: space-joined, `initial extends final` order.
    pub fn ascii(self) -> String {
        let mut v = Vec::new();
        if self.0 & Self::INITIAL != 0 {
            v.push("initial");
        }
        if self.0 & Self::EXTENDS != 0 {
            v.push("extends");
        }
        if self.0 & Self::FINAL != 0 {
            v.push("final");
        }
        v.join(" ")
    }
    pub fn from_ascii(s: &str) -> Option<VBaseOverride> {
        let mut b = 0;
        for w in s.split(' ') {
            b |= match w {
                "initial" => Self::INITIAL,
                "extends" => Self::EXTENDS,
                "final" => Self::FINAL,
                _ => return None,
            };
        }
        Some(VBaseOverride(b))
    }
}
// V3AstAttr.h:2379
ordinals!(VVarType {
    UNKNOWN = 0 => "?", GPARAM = 1 => "GPARAM", LPARAM = 2 => "LPARAM", SPECPARAM = 3 => "SPECPARAM",
    GENVAR = 4 => "GENVAR", VAR = 5 => "VAR", SUPPLY0 = 6 => "SUPPLY0", SUPPLY1 = 7 => "SUPPLY1",
    WIRE = 8 => "WIRE", WREAL = 9 => "WREAL", TRIAND = 10 => "TRIAND", TRIOR = 11 => "TRIOR",
    TRIWIRE = 12 => "TRIWIRE", TRI0 = 13 => "TRI0", TRI1 = 14 => "TRI1", PORT = 15 => "PORT",
    BLOCKTEMP = 16 => "BLOCKTEMP", MODULETEMP = 17 => "MODULETEMP", STMTTEMP = 18 => "STMTTEMP",
    XTEMP = 19 => "XTEMP", IFACEREF = 20 => "IFACEREF", MEMBER = 21 => "MEMBER"
});
// `VVarType::isParam()` / `isSignal()` / `isTemp()` live in `value_methods.rs`.

/// V3Options.h:96 `VTimescale`. The default is `NONE`, not the first enumerator.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VTimescale(pub u32);

impl Default for VTimescale {
    fn default() -> Self {
        VTimescale::NONE
    }
}

impl VTimescale {
    pub const TS_1PS: VTimescale = VTimescale(14);
    pub const NONE: VTimescale = VTimescale(18);
    /// V3Options.h:151 `ascii()`.
    pub fn ascii(self) -> &'static str {
        const NAMES: [&str; 19] = [
            "100s", "10s", "1s", "100ms", "10ms", "1ms", "100us", "10us", "1us", "100ns", "10ns",
            "1ns", "100ps", "10ps", "1ps", "100fs", "10fs", "1fs", "NONE",
        ];
        NAMES[self.0 as usize]
    }
    pub fn is_none(self) -> bool {
        self == VTimescale::NONE
    }
    /// Inverse of `ascii()`.
    pub fn from_ascii(s: &str) -> Option<VTimescale> {
        const NAMES: [&str; 19] = [
            "100s", "10s", "1s", "100ms", "10ms", "1ms", "100us", "10us", "1us", "100ns", "10ns",
            "1ns", "100ps", "10ps", "1ps", "100fs", "10fs", "1fs", "NONE",
        ];
        NAMES
            .iter()
            .position(|n| *n == s)
            .map(|i| VTimescale(i as u32))
    }
}

/// V3AstAttr.h:1946 `VNumRange`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct VNumRange {
    pub left: i32,
    pub right: i32,
    pub ranged: bool,
}

impl PartialOrd for VNumRange {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for VNumRange {
    /// V3AstAttr.h:1982 `operator<`: left, right, ranged.
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        (self.left, self.right, self.ranged).cmp(&(o.left, o.right, o.ranged))
    }
}

impl VNumRange {
    /// `VNumRange(left, right)`.
    pub fn new(left: i32, right: i32) -> VNumRange {
        VNumRange {
            left,
            right,
            ranged: true,
        }
    }
    /// `VNumRange(hi, lo, ascending)` / `init`. V3AstAttr.h:2000.
    pub fn with_hi_lo(hi: i32, lo: i32, ascending: bool) -> VNumRange {
        let (hi, lo) = if lo > hi { (lo, hi) } else { (hi, lo) };
        VNumRange {
            left: if ascending { lo } else { hi },
            right: if ascending { hi } else { lo },
            ranged: true,
        }
    }
    pub fn hi(&self) -> i32 {
        self.left.max(self.right)
    }
    pub fn lo(&self) -> i32 {
        self.left.min(self.right)
    }
    pub fn elements(&self) -> i32 {
        self.hi() - self.lo() + 1
    }
    pub fn ascending(&self) -> bool {
        self.left < self.right
    }
    /// V3AstAttr.h:2029 `ascii()`.
    pub fn ascii(&self) -> String {
        if self.ranged {
            format!("[{}:{}]", self.left, self.right)
        } else {
            "[norg]".to_string()
        }
    }
}

/// V3AstAttr.h:490 `VBasicDTypeKwd`; the payload is the C++ enumerator ordinal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VBasicDTypeKwd(pub u8);

macro_rules! kwds {
    ($($name:ident = $v:expr => $ascii:expr),+ $(,)?) => {
        impl VBasicDTypeKwd {
    /// V3AstAttr.h:571 `typeName()`: the two-state variants print as their four-state names.
    pub fn type_name(self) -> &'static str {
        match self {
            Self::LOGIC2STATE => Self::LOGIC.ascii(),
            Self::INTEGER2STATE => Self::INTEGER.ascii(),
            Self::TIME2STATE => Self::TIME.ascii(),
            _ => self.ascii(),
        }
    }
            $(pub const $name: VBasicDTypeKwd = VBasicDTypeKwd($v);)+
            /// Number of enumerators (`_ENUM_MAX`).
            pub const ENUM_MAX: usize = 32;
            /// Inverse of `ascii()`.
            pub fn from_ascii(s: &str) -> Option<VBasicDTypeKwd> {
                $(if s == $ascii { return Some(VBasicDTypeKwd($v)); })+
                None
            }
            /// V3AstAttr.h:550 `ascii()`.
            pub fn ascii(self) -> &'static str {
                match self.0 {
                    $($v => $ascii,)+
                    _ => " MAX",
                }
            }
        }
    };
}

kwds!(
    UNKNOWN = 0 => "%E-unk", BIT = 1 => "bit", BYTE = 2 => "byte", CHANDLE = 3 => "chandle",
    CVOID = 4 => "void", NULLTYPE = 5 => "null", EVENT = 6 => "event", INT = 7 => "int",
    INTEGER = 8 => "integer", INTEGER2STATE = 9 => "integer2state", LOGIC = 10 => "logic",
    LOGIC2STATE = 11 => "logic2state", LONGINT = 12 => "longint", DOUBLE = 13 => "real",
    SHORTINT = 14 => "shortint", TIME = 15 => "time", TIME2STATE = 16 => "time2state",
    STRING = 17 => "string", UNTYPED = 18 => "untyped", SCOPEPTR = 19 => "VerilatedScope*",
    CHARPTR = 20 => "char*", DELAY_SCHEDULER = 21 => "VlDelayScheduler",
    TRIGGER_SCHEDULER = 22 => "VlTriggerScheduler",
    DYNAMIC_TRIGGER_SCHEDULER = 23 => "VlDynamicTriggerScheduler", FORK_SYNC = 24 => "VlFork",
    PROCESS_REFERENCE = 25 => "VlProcessRef", RANDOM_GENERATOR = 26 => "VlRandomizer",
    RANDOM_STDGENERATOR = 27 => "VlStdRandomizer", COVERGROUP_INSTHANDLE = 28 => "VlCovInstHandle",
    UINT32 = 29 => "IData", UINT64 = 30 => "QData", LOGIC_IMPLICIT = 31 => "LOGIC_IMPLICIT",
);

impl VBasicDTypeKwd {
    /// V3AstAttr.h:677 `width()`.
    pub fn width(self) -> i32 {
        match self {
            Self::BIT | Self::NULLTYPE | Self::EVENT | Self::LOGIC | Self::LOGIC2STATE => 1,
            Self::BYTE => 8,
            Self::CHANDLE | Self::LONGINT | Self::DOUBLE | Self::TIME | Self::TIME2STATE => 64,
            Self::STRING | Self::UINT64 => 64,
            Self::INT | Self::INTEGER | Self::INTEGER2STATE | Self::UINT32 => 32,
            Self::SHORTINT => 16,
            _ => 0,
        }
    }
    pub fn is_signed(self) -> bool {
        matches!(
            self,
            Self::BYTE
                | Self::SHORTINT
                | Self::INT
                | Self::LONGINT
                | Self::INTEGER
                | Self::INTEGER2STATE
                | Self::DOUBLE
        )
    }
    pub fn is_unsigned(self) -> bool {
        matches!(
            self,
            Self::CHANDLE
                | Self::EVENT
                | Self::STRING
                | Self::SCOPEPTR
                | Self::CHARPTR
                | Self::UINT32
                | Self::UINT64
                | Self::BIT
                | Self::LOGIC
                | Self::LOGIC2STATE
                | Self::TIME
                | Self::TIME2STATE
        )
    }
    /// `VBasicDTypeKwd::isIntNumeric()`.
    pub fn is_int_numeric(self) -> bool {
        matches!(
            self,
            Self::BIT
                | Self::BYTE
                | Self::INT
                | Self::INTEGER
                | Self::INTEGER2STATE
                | Self::LOGIC
                | Self::LOGIC2STATE
                | Self::LONGINT
                | Self::SHORTINT
                | Self::UINT32
                | Self::UINT64
                | Self::TIME
                | Self::TIME2STATE
        )
    }
    pub fn is_fourstate(self) -> bool {
        matches!(
            self,
            Self::INTEGER | Self::LOGIC | Self::LOGIC_IMPLICIT | Self::TIME
        )
    }
    pub fn is_opaque(self) -> bool {
        matches!(
            self,
            Self::EVENT
                | Self::STRING
                | Self::SCOPEPTR
                | Self::CHARPTR
                | Self::DELAY_SCHEDULER
                | Self::TRIGGER_SCHEDULER
                | Self::DYNAMIC_TRIGGER_SCHEDULER
                | Self::FORK_SYNC
                | Self::PROCESS_REFERENCE
                | Self::RANDOM_GENERATOR
                | Self::RANDOM_STDGENERATOR
                | Self::COVERGROUP_INSTHANDLE
                | Self::DOUBLE
                | Self::UNTYPED
        )
    }
    pub fn is_double(self) -> bool {
        self == Self::DOUBLE
    }
    pub fn is_string(self) -> bool {
        self == Self::STRING
    }
}

/// V3AstAttr.h:2495 `VBasicTypeKey`, ordered like its `operator<`
/// (width, widthMin, numeric, keyword, nrange).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VBasicTypeKey {
    pub width: i32,
    pub width_min: i32,
    pub numeric: VSigning,
    pub keyword: VBasicDTypeKwd,
    pub nrange: VNumRange,
}
// V3AstAttr.h FOR_EACH_CMETHOD (ordinal order); ascii() is the method name, not unique
const CMETHOD_NAMES: &[&str] = &[
    "_none",
    "at",
    "atBack",
    "atWrite",
    "find",
    "find_first",
    "find_first_index",
    "find_index",
    "find_last",
    "find_last_index",
    "first",
    "inside",
    "last",
    "map",
    "max",
    "min",
    "next",
    "pop_back",
    "pop_front",
    "prev",
    "push_back",
    "push_front",
    "reverse",
    "rsort",
    "r_and",
    "r_or",
    "r_product",
    "r_sum",
    "r_xor",
    "shuffle",
    "slice",
    "sort",
    "unique",
    "unique_index",
    "clear",
    "erase",
    "exists",
    "first",
    "next",
    "size",
    "set_randmode",
    "addArrayNamer",
    "addBin",
    "addCoverpoint",
    "addCross",
    "addCrossDyn",
    "addNumberedNamer",
    "addSingleNamer",
    "attach",
    "clearHitList",
    "coverage",
    "withBegin",
    "withEnd",
    "withTest",
    "withValue",
    "withValueW",
    "finalizeBins",
    "incrementBin",
    "init",
    "p",
    "lendWeight",
    "recordHit",
    "registerBins",
    "sample",
    "sample",
    "selectAll",
    "selectAnd",
    "selectBin",
    "selectDim",
    "selectDimEnd",
    "selectOr",
    "selectRange",
    "selectRangeW",
    "sizedEnd",
    "sizedFinish",
    "sizedFirst",
    "sizedRange",
    "sizedRangeW",
    "sizedSample",
    "sizedSampleW",
    "typeCoverage",
    "typeWeight",
    "valueExcluded",
    "valueExcludedW",
    "valueFinalize",
    "valuePatterns",
    "valueRanges",
    "valueRelease",
    "valueRuns",
    "valueTransitions",
    "valueType",
    "weight",
    "withBegin",
    "withFinish",
    "withHi",
    "withHiW",
    "withLo",
    "withLoW",
    "withNext",
    "withRun",
    "withRunW",
    "atWriteAppend",
    "atWriteAppendBack",
    "clear",
    "erase",
    "insert",
    "pop",
    "pop_front",
    "push",
    "push_front",
    "renew",
    "renew_copy",
    "resize",
    "size",
    "slice",
    "sliceAssign",
    "sliceAssignBackBack",
    "sliceAssignFrontBack",
    "sliceBackBack",
    "sliceFrontBack",
    "clearFired",
    "clearTriggered",
    "fire",
    "isFired",
    "isTriggered",
    "addForce",
    "read",
    "readIndex",
    "readSel",
    "release",
    "touch",
    "done",
    "init",
    "join",
    "onKill",
    "commit",
    "enqueue",
    "basicStdRandomization",
    "clearConstraints",
    "clearAll",
    "disable_soft",
    "hard",
    "soft",
    "rand_unique",
    "markRandc",
    "solveBefore",
    "pin_var",
    "update_var",
    "write_var",
    "set_var_disabled",
    "clear_var_disabled",
    "mark_var_static",
    "set_static_randmode",
    "__Vm_rng.get_randstate",
    "__Vm_rng.set_randstate",
    "anyTriggered",
    "awaitingCurrentTime",
    "awaitingZeroDelay",
    "ready",
    "moveToResumeQueue",
    "delay",
    "doPostUpdates",
    "evaluate",
    "evaluation",
    "postUpdate",
    "resume",
    "resumeZeroDelay",
    "resumption",
    "trigger",
    "waitForever",
    "assign",
    "fill",
    "neq",
];

impl crate::data::VCMethod {
    /// V3AstAttr.h `VCMethod::ascii()`.
    pub fn ascii(self) -> &'static str {
        CMETHOD_NAMES
            .get(self.0 as usize)
            .copied()
            .unwrap_or("_ENUM_MAX")
    }
    /// First enumerator whose `ascii()` is `s` (several enumerators share a name; which of
    /// them a dump meant is not recoverable).
    pub fn from_ascii(s: &str) -> Option<crate::data::VCMethod> {
        CMETHOD_NAMES
            .iter()
            .position(|n| *n == s)
            .map(|i| crate::data::VCMethod(i as u32))
    }
}

/// V3AstAttr.h:2136 `VSelfPointerText`: how generated code reaches the object a variable or
/// function lives in (`""`, `"this"`, `"this->field"`, `"(&vlSymsp->vlInst.field)"`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct VSelfPointerText(pub String);

impl VSelfPointerText {
    /// `VSelfPointerText{Empty}`.
    pub fn empty() -> VSelfPointerText {
        VSelfPointerText(String::new())
    }
    /// `VSelfPointerText{This}`.
    pub fn this() -> VSelfPointerText {
        VSelfPointerText("this".to_string())
    }
    /// `VSelfPointerText{This, field}`.
    pub fn this_field(field: &str) -> VSelfPointerText {
        VSelfPointerText(format!("this->{field}"))
    }
    /// `VSelfPointerText{VlSyms, field}`.
    pub fn vl_syms(field: &str) -> VSelfPointerText {
        VSelfPointerText(format!("(&vlSymsp->vlInst.{field})"))
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn is_vl_sym(&self) -> bool {
        self.0.contains("vlSymsp")
    }
    pub fn has_this(&self) -> bool {
        self.0.starts_with("this")
    }
    pub fn as_string(&self) -> &str {
        &self.0
    }
}
