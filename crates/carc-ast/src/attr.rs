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
    VAccess, VAlwaysKwd, VBranchPred, VCaseType, VDirection, VEdgeType, VLifetime, VRandAttr,
    VSigning, VVarType,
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
}
// V3AstAttr.h:1602
ordinals!(VEdgeType {
    CHANGED = 0 => "CHANGED", BOTHEDGE = 1 => "BOTH", POSEDGE = 2 => "POS", NEGEDGE = 3 => "NEG",
    EVENT = 4 => "EVENT", TRUE = 5 => "TRUE", INITIAL_NBA = 6 => "ET_INITIAL_NBA",
    COMBO = 7 => "COMBO", COMBO_STAR = 8 => "COMBO_STAR", HYBRID = 9 => "HYBRID",
    STATIC = 10 => "STATIC", INITIAL = 11 => "INITIAL", FINAL = 12 => "FINAL", NEVER = 13 => "NEVER"
});
// V3AstAttr.h:1898
ordinals!(VLifetime {
    NONE = 0 => "NONE", AUTOMATIC_EXPLICIT = 1 => "VAUTOM", AUTOMATIC_IMPLICIT = 2 => "VAUTOMI",
    STATIC_EXPLICIT = 3 => "VSTATIC", STATIC_IMPLICIT = 4 => "VSTATICI"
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
// V3AstAttr.h:2379
ordinals!(VVarType {
    UNKNOWN = 0 => "?", GPARAM = 1 => "GPARAM", LPARAM = 2 => "LPARAM", SPECPARAM = 3 => "SPECPARAM",
    GENVAR = 4 => "GENVAR", VAR = 5 => "VAR", SUPPLY0 = 6 => "SUPPLY0", SUPPLY1 = 7 => "SUPPLY1",
    WIRE = 8 => "WIRE", WREAL = 9 => "WREAL", TRIAND = 10 => "TRIAND", TRIOR = 11 => "TRIOR",
    TRIWIRE = 12 => "TRIWIRE", TRI0 = 13 => "TRI0", TRI1 = 14 => "TRI1", PORT = 15 => "PORT",
    BLOCKTEMP = 16 => "BLOCKTEMP", MODULETEMP = 17 => "MODULETEMP", STMTTEMP = 18 => "STMTTEMP",
    XTEMP = 19 => "XTEMP", IFACEREF = 20 => "IFACEREF", MEMBER = 21 => "MEMBER"
});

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
            $(pub const $name: VBasicDTypeKwd = VBasicDTypeKwd($v);)+
            /// Number of enumerators (`_ENUM_MAX`).
            pub const ENUM_MAX: usize = 32;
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
