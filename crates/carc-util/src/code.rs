// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Warning/error code table.
//!
//! Ported from Verilator `V3Error.h` (`class V3ErrorCode`, lines 43-378) and
//! `V3Error.cpp:44-65` (name lookup, `url()`). Variant names are Verilator's own
//! spellings (`WIDTHTRUNC`, `E_UNSUPPORTED`, ...) so they can be grepped against the C++.

#[allow(non_camel_case_types, clippy::upper_case_acronyms)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum Code {
    EC_MIN,             // V3Error.h:47
    EC_INFO,            // V3Error.h:49
    EC_FATAL,           // V3Error.h:50
    EC_FATALMANY,       // V3Error.h:51
    EC_FATALSRC,        // V3Error.h:52
    EC_ERROR,           // V3Error.h:53
    EC_FIRST_NAMED,     // V3Error.h:54
    I_CELLDEFINE,       // V3Error.h:56
    I_COVERAGE,         // V3Error.h:57
    I_ERRORING,         // V3Error.h:58
    I_DEF_NETTYPE_WIRE, // V3Error.h:59
    I_LINT,             // V3Error.h:60
    I_STYLE,            // V3Error.h:61
    I_TIMING,           // V3Error.h:62
    I_TRACING,          // V3Error.h:63
    E_CONTASSINIT,      // V3Error.h:65
    E_CONSTWRITTEN,     // V3Error.h:66
    E_LIFETIME,         // V3Error.h:67
    E_NEEDTIMINGOPT,    // V3Error.h:68
    E_NOTIMING,         // V3Error.h:69
    E_PORTSHORT,        // V3Error.h:70
    E_TASKNSVAR,        // V3Error.h:71
    E_UNSUPPORTED,      // V3Error.h:72
    EC_FIRST_WARN,      // V3Error.h:75
    ALWCOMBORDER,       // V3Error.h:77
    ALWNEVER,           // V3Error.h:78
    ASCRANGE,           // V3Error.h:79
    ASSIGNDLY,          // V3Error.h:80
    ASSIGNEQEXPR,       // V3Error.h:81
    ASSIGNIN,           // V3Error.h:82
    BADSTDPRAGMA,       // V3Error.h:83
    BADVLTPRAGMA,       // V3Error.h:84
    BLKANDNBLK,         // V3Error.h:85
    BLKLOOPINIT,        // V3Error.h:86
    BLKSEQ,             // V3Error.h:87
    BSSPACE,            // V3Error.h:88
    CASEINCOMPLETE,     // V3Error.h:89
    CASEOVERLAP,        // V3Error.h:90
    CASEWITHX,          // V3Error.h:91
    CASEX,              // V3Error.h:92
    CASTCONST,          // V3Error.h:93
    CDCRSTLOGIC,        // V3Error.h:94
    CLKDATA,            // V3Error.h:95
    CMPCONST,           // V3Error.h:96
    COLONPLUS,          // V3Error.h:97
    COMBDLY,            // V3Error.h:98
    CONSTRAINTIGN,      // V3Error.h:99
    CONTASSREG,         // V3Error.h:100
    COVERIGN,           // V3Error.h:101
    DECLFILENAME,       // V3Error.h:102
    DEFOVERRIDE,        // V3Error.h:103
    DEFPARAM,           // V3Error.h:104
    DEPRECATED,         // V3Error.h:105
    ENCAPSULATED,       // V3Error.h:106
    ENDLABEL,           // V3Error.h:107
    ENUMITEMWIDTH,      // V3Error.h:108
    ENUMVALUE,          // V3Error.h:109
    EOFNEWLINE,         // V3Error.h:110
    FINALDLY,           // V3Error.h:111
    FSMMULTI,           // V3Error.h:112
    FUNCTIMECTL,        // V3Error.h:113
    FUTURE,             // V3Error.h:114
    GENCLK,             // V3Error.h:115
    GENUNNAMED,         // V3Error.h:116
    HIERBLOCK,          // V3Error.h:117
    HIERPARAM,          // V3Error.h:118
    IEEEMAYDEPRECATE,   // V3Error.h:119
    IFDEPTH,            // V3Error.h:120
    IGNOREDRETURN,      // V3Error.h:121
    IMPERFECTSCH,       // V3Error.h:122
    IMPLICIT,           // V3Error.h:123
    IMPLICITSTATIC,     // V3Error.h:124
    IMPORTSTAR,         // V3Error.h:125
    IMPURE,             // V3Error.h:126
    INCABSPATH,         // V3Error.h:127
    INFINITELOOP,       // V3Error.h:128
    INITIALDLY,         // V3Error.h:129
    INSECURE,           // V3Error.h:130
    INSIDETRUE,         // V3Error.h:131
    LATCH,              // V3Error.h:132
    LITENDIAN,          // V3Error.h:133
    MINTYPMAXDLY,       // V3Error.h:134
    MISINDENT,          // V3Error.h:135
    MODDUP,             // V3Error.h:136
    MODMISSING,         // V3Error.h:137
    MULTIDRIVEN,        // V3Error.h:138
    MULTIDRIVENPROC,    // V3Error.h:139
    MULTITOP,           // V3Error.h:140
    NEVERMATCH,         // V3Error.h:141
    NEWERSTD,           // V3Error.h:142
    NOEFFECT,           // V3Error.h:143
    NOLATCH,            // V3Error.h:144
    NONSTD,             // V3Error.h:145
    NORETURN,           // V3Error.h:146
    NOTREDOP,           // V3Error.h:147
    NULLPORT,           // V3Error.h:148
    PARAMNODEFAULT,     // V3Error.h:149
    PINCONNECTEMPTY,    // V3Error.h:150
    PINMISSING,         // V3Error.h:151
    PINNOCONNECT,       // V3Error.h:152
    PINNOTFOUND,        // V3Error.h:153
    PKGNODECL,          // V3Error.h:154
    PREPROCZERO,        // V3Error.h:155
    PROCASSINIT,        // V3Error.h:156
    PROCASSWIRE,        // V3Error.h:157
    PROFOUTOFDATE,      // V3Error.h:158
    PROTECTED,          // V3Error.h:159
    PROTOTYPEMIS,       // V3Error.h:160
    RANDC,              // V3Error.h:161
    REALCVT,            // V3Error.h:162
    REDEFMACRO,         // V3Error.h:163
    RISEFALLDLY,        // V3Error.h:164
    SELRANGE,           // V3Error.h:165
    SHORTREAL,          // V3Error.h:166
    SIDEEFFECT,         // V3Error.h:167
    SIMILARNAME,        // V3Error.h:168
    SPECIFYIGN,         // V3Error.h:169
    SPLITVAR,           // V3Error.h:170
    STATICVAR,          // V3Error.h:171
    STMTDLY,            // V3Error.h:172
    SUPERNFIRST,        // V3Error.h:173
    SYMRSVDWORD,        // V3Error.h:174
    SYNCASYNCNET,       // V3Error.h:175
    TICKCOUNT,          // V3Error.h:176
    TIMESCALEMOD,       // V3Error.h:177
    UNDRIVEN,           // V3Error.h:178
    UNOPT,              // V3Error.h:179
    UNOPTFLAT,          // V3Error.h:180
    UNOPTPUBLIC,        // V3Error.h:181
    UNOPTTHREADS,       // V3Error.h:182
    UNPACKED,           // V3Error.h:183
    UNSATCONSTR,        // V3Error.h:184
    UNSIGNED,           // V3Error.h:185
    UNUSED,             // V3Error.h:186
    UNUSEDGENVAR,       // V3Error.h:187
    UNUSEDLOOP,         // V3Error.h:188
    UNUSEDPARAM,        // V3Error.h:189
    UNUSEDSIGNAL,       // V3Error.h:190
    USERERROR,          // V3Error.h:191
    USERFATAL,          // V3Error.h:192
    USERINFO,           // V3Error.h:193
    USERWARN,           // V3Error.h:194
    VARHIDDEN,          // V3Error.h:195
    WAITCONST,          // V3Error.h:196
    WIDTH,              // V3Error.h:197
    WIDTHCONCAT,        // V3Error.h:198
    WIDTHDIGITS,        // V3Error.h:199
    WIDTHEXPAND,        // V3Error.h:200
    WIDTHTRUNC,         // V3Error.h:201
    WIDTHXZEXPAND,      // V3Error.h:202
    ZERODLY,            // V3Error.h:203
    ZEROREPL,           // V3Error.h:204
}

/// Verilator's `names[]` table (V3Error.h:222-253), index = discriminant.
/// A leading space marks a code that cannot be disabled.
pub(crate) const NAMES: [&str; 153] = [
    " MIN",
    " INFO",
    " FATAL",
    " FATALMANY",
    " FATALSRC",
    " ERROR",
    " FIRST_NAMED",
    " I_CELLDEFINE",
    " I_COVERAGE",
    " I_ERRORING",
    " I_DEF_NETTYPE_WIRE",
    " I_LINT",
    " I_STYLE",
    " I_TIMING",
    " I_TRACING",
    "CONTASSINIT",
    "CONSTWRITTEN",
    "LIFETIME",
    "NEEDTIMINGOPT",
    "NOTIMING",
    "PORTSHORT",
    "TASKNSVAR",
    "UNSUPPORTED",
    " EC_FIRST_WARN",
    "ALWCOMBORDER",
    "ALWNEVER",
    "ASCRANGE",
    "ASSIGNDLY",
    "ASSIGNEQEXPR",
    "ASSIGNIN",
    "BADSTDPRAGMA",
    "BADVLTPRAGMA",
    "BLKANDNBLK",
    "BLKLOOPINIT",
    "BLKSEQ",
    "BSSPACE",
    "CASEINCOMPLETE",
    "CASEOVERLAP",
    "CASEWITHX",
    "CASEX",
    "CASTCONST",
    "CDCRSTLOGIC",
    "CLKDATA",
    "CMPCONST",
    "COLONPLUS",
    "COMBDLY",
    "CONSTRAINTIGN",
    "CONTASSREG",
    "COVERIGN",
    "DECLFILENAME",
    "DEFOVERRIDE",
    "DEFPARAM",
    "DEPRECATED",
    "ENCAPSULATED",
    "ENDLABEL",
    "ENUMITEMWIDTH",
    "ENUMVALUE",
    "EOFNEWLINE",
    "FINALDLY",
    "FSMMULTI",
    "FUNCTIMECTL",
    "FUTURE",
    "GENCLK",
    "GENUNNAMED",
    "HIERBLOCK",
    "HIERPARAM",
    "IEEEMAYDEPRECATE",
    "IFDEPTH",
    "IGNOREDRETURN",
    "IMPERFECTSCH",
    "IMPLICIT",
    "IMPLICITSTATIC",
    "IMPORTSTAR",
    "IMPURE",
    "INCABSPATH",
    "INFINITELOOP",
    "INITIALDLY",
    "INSECURE",
    "INSIDETRUE",
    "LATCH",
    "LITENDIAN",
    "MINTYPMAXDLY",
    "MISINDENT",
    "MODDUP",
    "MODMISSING",
    "MULTIDRIVEN",
    "MULTIDRIVENPROC",
    "MULTITOP",
    "NEVERMATCH",
    "NEWERSTD",
    "NOEFFECT",
    "NOLATCH",
    "NONSTD",
    "NORETURN",
    "NOTREDOP",
    "NULLPORT",
    "PARAMNODEFAULT",
    "PINCONNECTEMPTY",
    "PINMISSING",
    "PINNOCONNECT",
    "PINNOTFOUND",
    "PKGNODECL",
    "PREPROCZERO",
    "PROCASSINIT",
    "PROCASSWIRE",
    "PROFOUTOFDATE",
    "PROTECTED",
    "PROTOTYPEMIS",
    "RANDC",
    "REALCVT",
    "REDEFMACRO",
    "RISEFALLDLY",
    "SELRANGE",
    "SHORTREAL",
    "SIDEEFFECT",
    "SIMILARNAME",
    "SPECIFYIGN",
    "SPLITVAR",
    "STATICVAR",
    "STMTDLY",
    "SUPERNFIRST",
    "SYMRSVDWORD",
    "SYNCASYNCNET",
    "TICKCOUNT",
    "TIMESCALEMOD",
    "UNDRIVEN",
    "UNOPT",
    "UNOPTFLAT",
    "UNOPTPUBLIC",
    "UNOPTTHREADS",
    "UNPACKED",
    "UNSATCONSTR",
    "UNSIGNED",
    "UNUSED",
    "UNUSEDGENVAR",
    "UNUSEDLOOP",
    "UNUSEDPARAM",
    "UNUSEDSIGNAL",
    "USERERROR",
    "USERFATAL",
    "USERINFO",
    "USERWARN",
    "VARHIDDEN",
    "WAITCONST",
    "WIDTH",
    "WIDTHCONCAT",
    "WIDTHDIGITS",
    "WIDTHEXPAND",
    "WIDTHTRUNC",
    "WIDTHXZEXPAND",
    "ZERODLY",
    "ZEROREPL",
    " MAX",
];

pub(crate) const ALL: [Code; 152] = [
    Code::EC_MIN,
    Code::EC_INFO,
    Code::EC_FATAL,
    Code::EC_FATALMANY,
    Code::EC_FATALSRC,
    Code::EC_ERROR,
    Code::EC_FIRST_NAMED,
    Code::I_CELLDEFINE,
    Code::I_COVERAGE,
    Code::I_ERRORING,
    Code::I_DEF_NETTYPE_WIRE,
    Code::I_LINT,
    Code::I_STYLE,
    Code::I_TIMING,
    Code::I_TRACING,
    Code::E_CONTASSINIT,
    Code::E_CONSTWRITTEN,
    Code::E_LIFETIME,
    Code::E_NEEDTIMINGOPT,
    Code::E_NOTIMING,
    Code::E_PORTSHORT,
    Code::E_TASKNSVAR,
    Code::E_UNSUPPORTED,
    Code::EC_FIRST_WARN,
    Code::ALWCOMBORDER,
    Code::ALWNEVER,
    Code::ASCRANGE,
    Code::ASSIGNDLY,
    Code::ASSIGNEQEXPR,
    Code::ASSIGNIN,
    Code::BADSTDPRAGMA,
    Code::BADVLTPRAGMA,
    Code::BLKANDNBLK,
    Code::BLKLOOPINIT,
    Code::BLKSEQ,
    Code::BSSPACE,
    Code::CASEINCOMPLETE,
    Code::CASEOVERLAP,
    Code::CASEWITHX,
    Code::CASEX,
    Code::CASTCONST,
    Code::CDCRSTLOGIC,
    Code::CLKDATA,
    Code::CMPCONST,
    Code::COLONPLUS,
    Code::COMBDLY,
    Code::CONSTRAINTIGN,
    Code::CONTASSREG,
    Code::COVERIGN,
    Code::DECLFILENAME,
    Code::DEFOVERRIDE,
    Code::DEFPARAM,
    Code::DEPRECATED,
    Code::ENCAPSULATED,
    Code::ENDLABEL,
    Code::ENUMITEMWIDTH,
    Code::ENUMVALUE,
    Code::EOFNEWLINE,
    Code::FINALDLY,
    Code::FSMMULTI,
    Code::FUNCTIMECTL,
    Code::FUTURE,
    Code::GENCLK,
    Code::GENUNNAMED,
    Code::HIERBLOCK,
    Code::HIERPARAM,
    Code::IEEEMAYDEPRECATE,
    Code::IFDEPTH,
    Code::IGNOREDRETURN,
    Code::IMPERFECTSCH,
    Code::IMPLICIT,
    Code::IMPLICITSTATIC,
    Code::IMPORTSTAR,
    Code::IMPURE,
    Code::INCABSPATH,
    Code::INFINITELOOP,
    Code::INITIALDLY,
    Code::INSECURE,
    Code::INSIDETRUE,
    Code::LATCH,
    Code::LITENDIAN,
    Code::MINTYPMAXDLY,
    Code::MISINDENT,
    Code::MODDUP,
    Code::MODMISSING,
    Code::MULTIDRIVEN,
    Code::MULTIDRIVENPROC,
    Code::MULTITOP,
    Code::NEVERMATCH,
    Code::NEWERSTD,
    Code::NOEFFECT,
    Code::NOLATCH,
    Code::NONSTD,
    Code::NORETURN,
    Code::NOTREDOP,
    Code::NULLPORT,
    Code::PARAMNODEFAULT,
    Code::PINCONNECTEMPTY,
    Code::PINMISSING,
    Code::PINNOCONNECT,
    Code::PINNOTFOUND,
    Code::PKGNODECL,
    Code::PREPROCZERO,
    Code::PROCASSINIT,
    Code::PROCASSWIRE,
    Code::PROFOUTOFDATE,
    Code::PROTECTED,
    Code::PROTOTYPEMIS,
    Code::RANDC,
    Code::REALCVT,
    Code::REDEFMACRO,
    Code::RISEFALLDLY,
    Code::SELRANGE,
    Code::SHORTREAL,
    Code::SIDEEFFECT,
    Code::SIMILARNAME,
    Code::SPECIFYIGN,
    Code::SPLITVAR,
    Code::STATICVAR,
    Code::STMTDLY,
    Code::SUPERNFIRST,
    Code::SYMRSVDWORD,
    Code::SYNCASYNCNET,
    Code::TICKCOUNT,
    Code::TIMESCALEMOD,
    Code::UNDRIVEN,
    Code::UNOPT,
    Code::UNOPTFLAT,
    Code::UNOPTPUBLIC,
    Code::UNOPTTHREADS,
    Code::UNPACKED,
    Code::UNSATCONSTR,
    Code::UNSIGNED,
    Code::UNUSED,
    Code::UNUSEDGENVAR,
    Code::UNUSEDLOOP,
    Code::UNUSEDPARAM,
    Code::UNUSEDSIGNAL,
    Code::USERERROR,
    Code::USERFATAL,
    Code::USERINFO,
    Code::USERWARN,
    Code::VARHIDDEN,
    Code::WAITCONST,
    Code::WIDTH,
    Code::WIDTHCONCAT,
    Code::WIDTHDIGITS,
    Code::WIDTHEXPAND,
    Code::WIDTHTRUNC,
    Code::WIDTHXZEXPAND,
    Code::ZERODLY,
    Code::ZEROREPL,
];

// Verilator: V3Error.h:43-378 V3ErrorCode predicates.
impl Code {
    /// Number of codes (`V3ErrorCode::_ENUM_MAX`).
    pub const COUNT: usize = ALL.len();

    /// Serves as the spec's `Code::Unsupported`.
    #[allow(non_upper_case_globals)]
    pub const Unsupported: Code = Code::E_UNSUPPORTED;

    /// Every code in declaration order (`EC_MIN` .. `ZEROREPL`).
    pub fn all() -> &'static [Code] {
        &ALL
    }

    /// Verilator: V3Error.h:221 `ascii()`. Leading space = cannot be disabled.
    pub fn ascii(self) -> &'static str {
        NAMES[self as usize]
    }

    /// The user-visible spelling (`ascii()` without the can't-disable marker).
    pub fn name(self) -> &'static str {
        self.ascii().trim_start()
    }

    /// Verilator: V3Error.cpp:44 `V3ErrorCode(const char*)`: case-insensitive match against
    /// `ascii()` (so `EC_*` internals, which have a leading space, never match), then
    /// renames; unknown text gives `EC_ERROR`.
    pub fn from_name(msg: &str) -> Code {
        for &code in ALL.iter() {
            if msg.eq_ignore_ascii_case(code.ascii()) {
                return code.renamed_to().unwrap_or(code);
            }
        }
        Code::EC_ERROR
    }

    /// Verilator: V3Error.h:315 `renamedTo()`.
    fn renamed_to(self) -> Option<Code> {
        if self == Code::LITENDIAN {
            Some(Code::ASCRANGE)
        } else {
            None
        }
    }

    /// Verilator: V3Error.h:257 `defaultsOff()`. Warnings that default to off.
    pub fn defaults_off(self) -> bool {
        matches!(
            self,
            Code::IMPERFECTSCH | Code::I_CELLDEFINE | Code::I_ERRORING
        ) || self.style_error()
    }

    /// Verilator: V3Error.h:261 `dangerous()`.
    pub fn dangerous(self) -> bool {
        self == Code::COMBDLY
    }

    /// Verilator: V3Error.h:263 `hardError()`. Insuppressible; always stops elaboration.
    pub fn hard_error(self) -> bool {
        self != Code::EC_INFO && (self as u8) < (Code::EC_FIRST_WARN as u8)
    }

    /// Verilator: V3Error.h:267 `severityFatal()`.
    pub fn severity_fatal(self) -> bool {
        matches!(
            self,
            Code::EC_FATAL | Code::EC_FATALMANY | Code::EC_FATALSRC
        )
    }

    /// Verilator: V3Error.h:272 `severityInfo()`.
    pub fn severity_info(self) -> bool {
        matches!(self, Code::USERINFO | Code::EC_INFO)
    }

    /// Verilator: V3Error.h:277 `pretendError()`. Warnings presented as errors by default.
    pub fn pretend_error(self) -> bool {
        matches!(
            self,
            Code::ASSIGNIN
                | Code::BADSTDPRAGMA
                | Code::BADVLTPRAGMA
                | Code::BLKANDNBLK
                | Code::BLKLOOPINIT
                | Code::CONTASSREG
                | Code::ENCAPSULATED
                | Code::ENDLABEL
                | Code::ENUMITEMWIDTH
                | Code::ENUMVALUE
                | Code::FINALDLY
                | Code::HIERPARAM
                | Code::FUNCTIMECTL
                | Code::IMPURE
                | Code::MODMISSING
                | Code::NOTREDOP
                | Code::PARAMNODEFAULT
                | Code::PINNOTFOUND
                | Code::PKGNODECL
                | Code::PROCASSWIRE
                | Code::PROTOTYPEMIS
                | Code::SUPERNFIRST
                | Code::ZEROREPL
        )
    }

    /// Verilator: V3Error.h:287 `mentionManual()`.
    pub fn mention_manual(self) -> bool {
        self.pretend_error()
            || matches!(
                self,
                Code::EC_FATALSRC | Code::SIDEEFFECT | Code::SYMRSVDWORD | Code::ZERODLY
            )
    }

    /// Verilator: V3Error.h:292 `lintError()`. Includes all style warnings.
    pub fn lint_error(self) -> bool {
        self.style_error()
            || matches!(
                self,
                Code::ALWCOMBORDER
                    | Code::ASCRANGE
                    | Code::ASSIGNEQEXPR
                    | Code::BSSPACE
                    | Code::CASEINCOMPLETE
                    | Code::CASEOVERLAP
                    | Code::CASEWITHX
                    | Code::CASEX
                    | Code::CASTCONST
                    | Code::CMPCONST
                    | Code::COLONPLUS
                    | Code::IMPLICIT
                    | Code::IMPLICITSTATIC
                    | Code::LATCH
                    | Code::MISINDENT
                    | Code::NEWERSTD
                    | Code::PREPROCZERO
                    | Code::PINMISSING
                    | Code::REALCVT
                    | Code::STATICVAR
                    | Code::UNSIGNED
                    | Code::WIDTH
                    | Code::WIDTHDIGITS
                    | Code::WIDTHEXPAND
                    | Code::WIDTHTRUNC
                    | Code::WIDTHXZEXPAND
            )
    }

    /// Verilator: V3Error.h:303 `styleError()`.
    pub fn style_error(self) -> bool {
        matches!(
            self,
            Code::ASSIGNDLY
                | Code::BLKSEQ
                | Code::DECLFILENAME
                | Code::DEFPARAM
                | Code::EOFNEWLINE
                | Code::GENUNNAMED
                | Code::IMPORTSTAR
                | Code::INCABSPATH
                | Code::MULTIDRIVENPROC
                | Code::PINCONNECTEMPTY
                | Code::PINNOCONNECT
                | Code::PROCASSINIT
                | Code::SIMILARNAME
                | Code::SYNCASYNCNET
                | Code::UNDRIVEN
                | Code::UNUSEDGENVAR
                | Code::UNUSEDLOOP
                | Code::UNUSEDPARAM
                | Code::UNUSEDSIGNAL
                | Code::VARHIDDEN
        )
    }

    /// Verilator: V3Error.h:312 `isNamed()`.
    pub fn is_named(self) -> bool {
        (self as u8) >= (Code::EC_FIRST_NAMED as u8)
    }

    /// Verilator: V3Error.h:325 `forDelegateCodes()`. Codes that imply several others.
    pub fn for_delegate_codes(self, mut action: impl FnMut(Code)) {
        match self {
            Code::E_UNSUPPORTED => {
                action(Code::E_UNSUPPORTED);
                action(Code::COVERIGN);
                action(Code::SPECIFYIGN);
            }
            Code::I_LINT => {
                for &c in ALL.iter().filter(|c| c.lint_error()) {
                    action(c);
                }
            }
            Code::I_STYLE => {
                for &c in ALL.iter().filter(|c| c.style_error()) {
                    action(c);
                }
            }
            Code::UNUSED => {
                action(Code::UNUSEDGENVAR);
                action(Code::UNUSEDLOOP);
                action(Code::UNUSEDPARAM);
                action(Code::UNUSEDSIGNAL);
            }
            Code::WIDTH => {
                action(Code::WIDTHDIGITS);
                action(Code::WIDTHEXPAND);
                action(Code::WIDTHTRUNC);
                action(Code::WIDTHXZEXPAND);
            }
            _ => action(self),
        }
    }

    /// Verilator: V3Error.h:360 `isUnder()`.
    pub fn is_under(self, other: Code) -> bool {
        if other == self {
            return true;
        }
        match other {
            Code::E_UNSUPPORTED => matches!(self, Code::COVERIGN | Code::SPECIFYIGN),
            Code::I_LINT => self.lint_error(),
            Code::I_STYLE => self.style_error(),
            Code::UNUSED => matches!(
                self,
                Code::UNUSEDGENVAR | Code::UNUSEDLOOP | Code::UNUSEDPARAM | Code::UNUSEDSIGNAL
            ),
            Code::WIDTH => matches!(
                self,
                Code::WIDTHDIGITS | Code::WIDTHEXPAND | Code::WIDTHTRUNC | Code::WIDTHXZEXPAND
            ),
            _ => false,
        }
    }

    /// Verilator: V3Error.cpp:58 `url()`. `version` is `PACKAGE_VERSION_NUMBER_STRING`.
    pub fn url(self, version: &str) -> String {
        if !self.is_named() {
            format!("https://verilator.org/verilator_doc.html?v={version}")
        } else {
            format!("https://verilator.org/warn/{}?v={version}", self.ascii())
        }
    }
}

impl std::fmt::Display for Code {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.ascii())
    }
}
