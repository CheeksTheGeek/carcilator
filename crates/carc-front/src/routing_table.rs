// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! slang diagnostic -> Verilator code routing table.
//!
//! One row per slang `DiagCode`, derived from `docs/recon/06-cli-warnings-features.md`
//! Part 2 (the "MAP" and "SLANGERR" plan rows of table 2.2 and the mapping table 2.3).
//! The slang side is written as `sv_lang::kinds::diag::<Name>` constants, so a name
//! that does not exist in the pinned slang fails to compile; the option name used for
//! `-W<option>` is read from `DiagCode::option_name()`, never typed by hand.
//!
//! A row is [`Status::Confirmed`] when recon names the slang diagnostic and the code
//! semantics line up, and [`Status::Unconfirmed`] when recon flags it as approximate,
//! "check", or partial, or when the slang name had to be inferred. Rows that recon
//! lists as MAP/SLANGERR but for which no slang diagnostic could be found are in
//! [`NO_SLANG_EQUIVALENT`]. Everything not in [`ROUTES`] keeps slang's own text and
//! carries no Verilator code.

use carc_util::{Code, Severity};
use sv_lang::kinds::{DiagCode, diag};

/// How sure the mapping is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Confirmed,
    Unconfirmed,
}

/// One slang -> Verilator mapping.
#[derive(Clone, Copy, Debug)]
pub struct Route {
    /// The slang diagnostic.
    pub slang: DiagCode,
    /// Verilator's code (decides `%Warning-X` vs `%Error-X`).
    pub code: Code,
    /// Severity passed to `Diag::emit`.
    pub severity: Severity,
    pub status: Status,
    /// Caveat from the recon table; empty when there is none.
    pub note: &'static str,
}

const fn row(
    slang: DiagCode,
    code: Code,
    severity: Severity,
    status: Status,
    note: &'static str,
) -> Route {
    Route {
        slang,
        code,
        severity,
        status,
        note,
    }
}

/// Verilator codes recon/06 plans as MAP/SLANGERR for which no slang diagnostic exists
/// (or none could be identified in `scripts/diagnostics.txt`), so nothing is routed.
pub const NO_SLANG_EQUIVALENT: &[(&str, &str)] = &[
    (
        "PORTSHORT",
        "recon guesses ConstantOutPort; no such slang diagnostic",
    ),
    (
        "HIERPARAM",
        "recon names ConstEvalHierarchical; no such slang diagnostic",
    ),
    ("CONTASSREG", "Verilog-2001 only; no slang diagnostic"),
    (
        "CONTASSINIT",
        "recon guesses PortInitializer; not identified",
    ),
    (
        "PROCASSWIRE",
        "only the nearest match AssignToNet is routed (unconfirmed)",
    ),
    (
        "NEWERSTD",
        "slang WrongLanguageVersion is an error and stays one",
    ),
];

/// slang warnings deliberately NOT routed although they sound like a Verilator code.
/// They fall to the unmapped path (silent unless `-Wall`, never fatal).
pub const DELIBERATELY_UNMAPPED: &[(&str, &str)] = &[
    (
        "ImplicitConvert / SignConversion / ConstantConversion",
        "Verilator's WIDTH family (V3Width.cpp widthCheckSized/widthCheckSimple) only compares bit widths: \
         it never warns on signedness changes or value-changing constants of equal width (goldens: \
         t_alias_simple, t_case_write1, t_class_param all compile clean). Width mismatches are \
         already routed through WidthTruncate/WidthExpand.",
    ),
    (
        "SeqNoMatch",
        "Verilator's NEVERMATCH comes only from V3AssertNfa.cpp:1288 (`intersect` of sequences that \
         cannot overlap); slang's generic 'sequence can never be matched' fired on 10 plain \
         assertion tests Verilator accepts (t_assert_iff, t_assert_disable_iff).",
    ),
    (
        "IncompleteReturn",
        "Verilator's NORETURN (V3Width.cpp:7878-7883) fires only when the function body never \
         references the return variable at all; it does no control-flow analysis, so a path that \
         misses the assignment is accepted (t_func_const, t_func_sel, t_opt_ifjumpgo, t_queue_struct).",
    ),
    (
        "NonStandardGenBlock",
        "Verilator accepts a standalone generate block without loop or condition with no NONSTD \
         warning (verilog.y generateBlock; 18 tests e.g. t_gen_genblk, t_interface_gen5).",
    ),
];

/// The routing table: one row per slang `DiagCode`.
pub static ROUTES: &[Route] = &[
    row(
        diag::WidthTruncate,
        Code::WIDTHTRUNC,
        Severity::Warning,
        Status::Confirmed,
        "",
    ),
    row(
        diag::PortWidthTruncate,
        Code::WIDTHTRUNC,
        Severity::Warning,
        Status::Confirmed,
        "",
    ),
    row(
        diag::WidthExpand,
        Code::WIDTHEXPAND,
        Severity::Warning,
        Status::Confirmed,
        "",
    ),
    row(
        diag::PortWidthExpand,
        Code::WIDTHEXPAND,
        Severity::Warning,
        Status::Confirmed,
        "",
    ),
    row(
        diag::FloatIntConv,
        Code::REALCVT,
        Severity::Warning,
        Status::Confirmed,
        "",
    ),
    row(
        diag::UnusedNet,
        Code::UNUSEDSIGNAL,
        Severity::Warning,
        Status::Confirmed,
        "--unused-regexp and public/array-element suppression must be re-applied by a later stage",
    ),
    row(
        diag::UnusedVariable,
        Code::UNUSEDSIGNAL,
        Severity::Warning,
        Status::Confirmed,
        "--unused-regexp and public/array-element suppression must be re-applied by a later stage",
    ),
    row(
        diag::UnusedPort,
        Code::UNUSEDSIGNAL,
        Severity::Warning,
        Status::Confirmed,
        "--unused-regexp and public/array-element suppression must be re-applied by a later stage",
    ),
    row(
        diag::UnusedButSetNet,
        Code::UNUSEDSIGNAL,
        Severity::Warning,
        Status::Confirmed,
        "--unused-regexp and public/array-element suppression must be re-applied by a later stage",
    ),
    row(
        diag::UnusedButSetVariable,
        Code::UNUSEDSIGNAL,
        Severity::Warning,
        Status::Confirmed,
        "--unused-regexp and public/array-element suppression must be re-applied by a later stage",
    ),
    row(
        diag::UnusedButSetPort,
        Code::UNUSEDSIGNAL,
        Severity::Warning,
        Status::Confirmed,
        "--unused-regexp and public/array-element suppression must be re-applied by a later stage",
    ),
    row(
        diag::UnusedParameter,
        Code::UNUSEDPARAM,
        Severity::Warning,
        Status::Confirmed,
        "",
    ),
    row(
        diag::UnusedTypeParameter,
        Code::UNUSEDPARAM,
        Severity::Warning,
        Status::Confirmed,
        "",
    ),
    row(
        diag::UnusedGenvar,
        Code::UNUSEDGENVAR,
        Severity::Warning,
        Status::Confirmed,
        "",
    ),
    row(
        diag::UndrivenNet,
        Code::UNDRIVEN,
        Severity::Warning,
        Status::Confirmed,
        "",
    ),
    row(
        diag::UnassignedVariable,
        Code::UNDRIVEN,
        Severity::Warning,
        Status::Confirmed,
        "",
    ),
    row(
        diag::UndrivenPort,
        Code::UNDRIVEN,
        Severity::Warning,
        Status::Confirmed,
        "",
    ),
    row(
        diag::UnconnectedInputPort,
        Code::PINMISSING,
        Severity::Warning,
        Status::Confirmed,
        "",
    ),
    row(
        diag::UnconnectedOutputPort,
        Code::PINMISSING,
        Severity::Warning,
        Status::Confirmed,
        "",
    ),
    row(
        diag::UnconnectedInOutPort,
        Code::PINMISSING,
        Severity::Warning,
        Status::Confirmed,
        "",
    ),
    row(
        diag::UnconnectedUnnamedPort,
        Code::PINMISSING,
        Severity::Warning,
        Status::Confirmed,
        "",
    ),
    row(
        diag::EmptyInputPortConn,
        Code::PINCONNECTEMPTY,
        Severity::Warning,
        Status::Confirmed,
        "",
    ),
    row(
        diag::EmptyOutputPortConn,
        Code::PINCONNECTEMPTY,
        Severity::Warning,
        Status::Confirmed,
        "",
    ),
    row(
        diag::EmptyInOutPortConn,
        Code::PINCONNECTEMPTY,
        Severity::Warning,
        Status::Confirmed,
        "",
    ),
    row(
        diag::ShadowValue,
        Code::VARHIDDEN,
        Severity::Warning,
        Status::Confirmed,
        "",
    ),
    row(
        diag::ShadowHierarchy,
        Code::VARHIDDEN,
        Severity::Warning,
        Status::Confirmed,
        "",
    ),
    row(
        diag::CaseIncomplete,
        Code::CASEINCOMPLETE,
        Severity::Warning,
        Status::Unconfirmed,
        "recon: needs --assert-case / full_case pragma interplay",
    ),
    row(
        diag::CaseEnum,
        Code::CASEINCOMPLETE,
        Severity::Warning,
        Status::Unconfirmed,
        "recon: needs --assert-case / full_case pragma interplay",
    ),
    row(
        diag::CaseOverlap,
        Code::CASEOVERLAP,
        Severity::Warning,
        Status::Confirmed,
        "",
    ),
    row(
        diag::CaseDup,
        Code::CASEOVERLAP,
        Severity::Warning,
        Status::Confirmed,
        "",
    ),
    row(
        diag::CaseUnreachable,
        Code::CASEOVERLAP,
        Severity::Warning,
        Status::Confirmed,
        "",
    ),
    row(
        diag::CaseNotWildcard,
        Code::CASEWITHX,
        Severity::Warning,
        Status::Confirmed,
        "",
    ),
    row(
        diag::CaseZWithX,
        Code::CASEWITHX,
        Severity::Warning,
        Status::Confirmed,
        "",
    ),
    row(
        diag::InferredLatch,
        Code::LATCH,
        Severity::Warning,
        Status::Confirmed,
        "",
    ),
    row(
        diag::InferredComb,
        Code::NOLATCH,
        Severity::Warning,
        Status::Confirmed,
        "",
    ),
    row(
        diag::MissingReturn,
        Code::NORETURN,
        Severity::Warning,
        Status::Confirmed,
        "",
    ),
    row(
        diag::OutOfRangeCompare,
        Code::CMPCONST,
        Severity::Warning,
        Status::Unconfirmed,
        "recon: route to UNSIGNED instead when the constant is 0 and the operand unsigned; not yet split",
    ),
    row(
        diag::LimitCompare,
        Code::CMPCONST,
        Severity::Warning,
        Status::Unconfirmed,
        "recon: route to UNSIGNED instead when the constant is 0 and the operand unsigned; not yet split",
    ),
    row(
        diag::SelfCompare,
        Code::CMPCONST,
        Severity::Warning,
        Status::Unconfirmed,
        "recon: route to UNSIGNED instead when the constant is 0 and the operand unsigned; not yet split",
    ),
    row(
        diag::BitwiseCompare,
        Code::CMPCONST,
        Severity::Warning,
        Status::Unconfirmed,
        "recon: route to UNSIGNED instead when the constant is 0 and the operand unsigned; not yet split",
    ),
    row(
        diag::ColonPlusRange,
        Code::COLONPLUS,
        Severity::Warning,
        Status::Confirmed,
        "",
    ),
    row(
        diag::MisleadingIndentation,
        Code::MISINDENT,
        Severity::Warning,
        Status::Confirmed,
        "",
    ),
    row(
        diag::RedefiningMacro,
        Code::REDEFMACRO,
        Severity::Warning,
        Status::Confirmed,
        "",
    ),
    row(
        diag::NullPort,
        Code::NULLPORT,
        Severity::Warning,
        Status::Confirmed,
        "",
    ),
    row(
        diag::NonblockingInFinal,
        Code::FINALDLY,
        Severity::Warning,
        Status::Confirmed,
        "",
    ),
    row(
        diag::UnusedResult,
        Code::IGNOREDRETURN,
        Severity::Warning,
        Status::Unconfirmed,
        "recon: check the void'() cast logic",
    ),
    // Verilator V3Width.cpp:3173/3185 `$cast will always return one/zero`; the slang
    // diagnostic is DynamicCastConst (scripts/diagnostics.txt "dynamic-cast-const"). slang's
    // UselessCast (`(int)(int_expr)`) has no Verilator equivalent and stays unmapped.
    row(
        diag::DynamicCastConst,
        Code::CASTCONST,
        Severity::Warning,
        Status::Confirmed,
        "",
    ),
    row(
        diag::IndexOOB,
        Code::SELRANGE,
        Severity::Warning,
        Status::Confirmed,
        "",
    ),
    row(
        diag::RangeOOB,
        Code::SELRANGE,
        Severity::Warning,
        Status::Confirmed,
        "",
    ),
    row(
        diag::RangeWidthOOB,
        Code::SELRANGE,
        Severity::Warning,
        Status::Confirmed,
        "",
    ),
    row(
        diag::ConstEvalIndexInvalid,
        Code::SELRANGE,
        Severity::Warning,
        Status::Confirmed,
        "",
    ),
    row(
        diag::ConstEvalRangeInvalid,
        Code::SELRANGE,
        Severity::Warning,
        Status::Confirmed,
        "",
    ),
    row(
        diag::MultipleContAssigns,
        Code::MULTIDRIVEN,
        Severity::Warning,
        Status::Unconfirmed,
        "recon: partial (clocking-block output variant is OWN)",
    ),
    row(
        diag::MultipleAlwaysAssigns,
        Code::MULTIDRIVEN,
        Severity::Warning,
        Status::Unconfirmed,
        "recon: partial (clocking-block output variant is OWN)",
    ),
    row(
        diag::MixedVarAssigns,
        Code::MULTIDRIVEN,
        Severity::Warning,
        Status::Unconfirmed,
        "recon: partial (clocking-block output variant is OWN)",
    ),
    row(
        diag::MissingTimeScale,
        Code::TIMESCALEMOD,
        Severity::Warning,
        Status::Unconfirmed,
        "V3LinkLevel.cpp:127-143: warns on a module without a timescale after one that has one",
    ),
    row(
        diag::ValueRangeUnbounded,
        Code::INSIDETRUE,
        Severity::Warning,
        Status::Confirmed,
        "V3AstNodes.cpp:1990 AstInsideRange::newAndFromInside",
    ),
    row(
        diag::UnknownPragma,
        Code::BADSTDPRAGMA,
        Severity::Warning,
        Status::Confirmed,
        "",
    ),
    row(
        diag::ExtraPragmaArgs,
        Code::BADSTDPRAGMA,
        Severity::Warning,
        Status::Confirmed,
        "",
    ),
    row(
        diag::ProtectedEnvelope,
        Code::PROTECTED,
        Severity::Warning,
        Status::Confirmed,
        "",
    ),
    row(
        diag::DuplicateDefinition,
        Code::MODDUP,
        Severity::Warning,
        Status::Unconfirmed,
        "slang's duplicate-definition is generic; Redefinition not routed",
    ),
    row(
        diag::UnknownModule,
        Code::MODMISSING,
        Severity::Error,
        Status::Confirmed,
        "",
    ),
    row(
        diag::TooManyParamAssignments,
        Code::PINNOTFOUND,
        Severity::Error,
        Status::Unconfirmed,
        "V3LinkDot.cpp pin-not-found for #() overrides",
    ),
    row(
        diag::NotAGenericClass,
        Code::PINNOTFOUND,
        Severity::Error,
        Status::Unconfirmed,
        "V3LinkDot.cpp: #() on a class without parameters",
    ),
    row(
        diag::GenericClassScopeResolution,
        Code::NONSTD,
        Severity::Warning,
        Status::Unconfirmed,
        "Reference to parameterized class without #() (IEEE 1800-2023 8.25.1)",
    ),
    row(
        diag::SeqOnlyEmpty,
        Code::E_UNSUPPORTED,
        Severity::Error,
        Status::Unconfirmed,
        "Verilator rejects the construct as Unsupported; every corpus occurrence agrees",
    ),
    row(
        diag::SeqEmptyMatch,
        Code::E_UNSUPPORTED,
        Severity::Error,
        Status::Unconfirmed,
        "Verilator rejects the construct as Unsupported; every corpus occurrence agrees",
    ),
    row(
        diag::EmptyConcatNotAllowed,
        Code::E_UNSUPPORTED,
        Severity::Error,
        Status::Unconfirmed,
        "Verilator rejects the construct as Unsupported; every corpus occurrence agrees",
    ),
    row(
        diag::BadStreamExprType,
        Code::E_UNSUPPORTED,
        Severity::Error,
        Status::Unconfirmed,
        "Verilator rejects the construct as Unsupported; every corpus occurrence agrees",
    ),
    row(
        diag::InputPortAssign,
        Code::ASSIGNIN,
        Severity::Error,
        Status::Confirmed,
        "SLANGERR rendered as the Verilator code (a few tests give a plain error; the code is disableable, which t_sched_ico_change_detect_input_assigned relies on)",
    ),
    row(
        diag::ModportMemberParent,
        Code::E_UNSUPPORTED,
        Severity::Error,
        Status::Unconfirmed,
        "Verilator rejects the construct as Unsupported; every corpus occurrence agrees",
    ),
    row(
        diag::ExpectedClassPropertyName,
        Code::E_UNSUPPORTED,
        Severity::Error,
        Status::Unconfirmed,
        "Verilator rejects the construct as Unsupported; every corpus occurrence agrees",
    ),
    row(
        diag::AssignmentPatternDynamicType,
        Code::E_UNSUPPORTED,
        Severity::Error,
        Status::Unconfirmed,
        "Verilator rejects the construct as Unsupported; every corpus occurrence agrees",
    ),
    row(
        diag::PortDoesNotExist,
        Code::PINNOTFOUND,
        Severity::Error,
        Status::Confirmed,
        "Verilator also errors in non-instantiated generate branches; slang skips them (gap)",
    ),
    row(
        diag::ParameterDoesNotExist,
        Code::PINNOTFOUND,
        Severity::Error,
        Status::Confirmed,
        "Verilator also errors in non-instantiated generate branches; slang skips them (gap)",
    ),
    row(
        diag::NonstandardEscapeCode,
        Code::NONSTD,
        Severity::Warning,
        Status::Unconfirmed,
        "recon: choose the subset matching Verilator's NONSTD set",
    ),
    row(
        diag::BareAssociativePattern,
        Code::NONSTD,
        Severity::Warning,
        Status::Unconfirmed,
        "recon: choose the subset matching Verilator's NONSTD set",
    ),
    row(
        diag::NonstandardForeach,
        Code::NONSTD,
        Severity::Warning,
        Status::Unconfirmed,
        "recon: choose the subset matching Verilator's NONSTD set",
    ),
    row(
        diag::NonstandardHierarchicalCross,
        Code::NONSTD,
        Severity::Warning,
        Status::Unconfirmed,
        "recon: choose the subset matching Verilator's NONSTD set",
    ),
    row(
        diag::NonstandardDist,
        Code::NONSTD,
        Severity::Warning,
        Status::Unconfirmed,
        "recon: choose the subset matching Verilator's NONSTD set",
    ),
    row(
        diag::NonstandardInside,
        Code::NONSTD,
        Severity::Warning,
        Status::Unconfirmed,
        "recon: choose the subset matching Verilator's NONSTD set",
    ),
    row(
        diag::NonstandardConstraintBlock,
        Code::NONSTD,
        Severity::Warning,
        Status::Unconfirmed,
        "recon: choose the subset matching Verilator's NONSTD set",
    ),
    row(
        diag::NonstandardStringConcat,
        Code::NONSTD,
        Severity::Warning,
        Status::Unconfirmed,
        "recon: choose the subset matching Verilator's NONSTD set",
    ),
    row(
        diag::NonstandardScopeRandomize,
        Code::NONSTD,
        Severity::Warning,
        Status::Unconfirmed,
        "recon: choose the subset matching Verilator's NONSTD set",
    ),
    row(
        diag::NonstandardSysFunc,
        Code::NONSTD,
        Severity::Warning,
        Status::Unconfirmed,
        "recon: choose the subset matching Verilator's NONSTD set",
    ),
    row(
        diag::InvalidMacroName,
        Code::DEFOVERRIDE,
        Severity::Warning,
        Status::Unconfirmed,
        "slang reports this as an error; Verilator's DEFOVERRIDE is a warning",
    ),
    row(
        diag::EndNameMismatch,
        Code::ENDLABEL,
        Severity::Error,
        Status::Confirmed,
        "SLANGERR rendered",
    ),
    row(
        diag::EnumValueOutOfRange,
        Code::ENUMITEMWIDTH,
        Severity::Error,
        Status::Confirmed,
        "SLANGERR rendered",
    ),
    row(
        diag::LocalMemberAccess,
        Code::ENCAPSULATED,
        Severity::Error,
        Status::Confirmed,
        "SLANGERR rendered",
    ),
    row(
        diag::ProtectedMemberAccess,
        Code::ENCAPSULATED,
        Severity::Error,
        Status::Confirmed,
        "SLANGERR rendered",
    ),
    row(
        diag::MethodReturnMismatch,
        Code::PROTOTYPEMIS,
        Severity::Error,
        Status::Confirmed,
        "SLANGERR rendered",
    ),
    row(
        diag::VirtualReturnMismatch,
        Code::PROTOTYPEMIS,
        Severity::Error,
        Status::Confirmed,
        "SLANGERR rendered",
    ),
    row(
        diag::BodyParamNoInitializer,
        Code::PARAMNODEFAULT,
        Severity::Error,
        Status::Confirmed,
        "SLANGERR rendered",
    ),
    row(
        diag::TimingInFuncNotAllowed,
        Code::FUNCTIMECTL,
        Severity::Error,
        Status::Unconfirmed,
        "recon: SLANGERR/MAP; slang's rule is wider than Verilator's",
    ),
    row(
        diag::ReplicationZeroOutsideConcat,
        Code::ZEROREPL,
        Severity::Error,
        Status::Confirmed,
        "SLANGERR rendered",
    ),
    row(
        diag::AssignToNet,
        Code::PROCASSWIRE,
        Severity::Error,
        Status::Unconfirmed,
        "recon names AssignmentToNet, which does not exist; AssignToNet is the nearest match",
    ),
    row(
        diag::AssignmentToConstVar,
        Code::E_CONSTWRITTEN,
        Severity::Error,
        Status::Unconfirmed,
        "recon: slang AssignToConst-family",
    ),
    row(
        diag::ErrorTask,
        Code::USERERROR,
        Severity::Error,
        Status::Confirmed,
        "elaboration $error",
    ),
    row(
        diag::FatalTask,
        Code::USERFATAL,
        Severity::Fatal,
        Status::Confirmed,
        "elaboration $fatal",
    ),
    row(
        diag::WarningTask,
        Code::USERWARN,
        Severity::Warning,
        Status::Confirmed,
        "elaboration $warning",
    ),
    row(
        diag::InfoTask,
        Code::USERINFO,
        Severity::Info,
        Status::Confirmed,
        "elaboration $info (a slang note)",
    ),
];

/// slang errors that Verilator accepts: the diagnostic is dropped (design still compiles).
/// Each entry cites the Verilator behaviour that makes the construct legal.
pub static ACCEPTED_ERRORS: &[(DiagCode, &str)] = &[
    (
        diag::TypeHierarchical,
        "empirical: reference Verilator accepts dotted type references that slang rejects; no matching rule in V3LinkDot.cpp or verilog.y",
    ),
    (
        diag::MixingOrderedAndNamedParams,
        "empirical: reference Verilator accepts mixed ordered/named parameter lists; verilog.y has no such check",
    ),
    (
        diag::AlwaysWithoutTimingControl,
        "Verilator has no 'procedure does not advance time' check (t_strength_*, t_tri_*eqcase*)",
    ),
    (
        diag::DPIRefArg,
        "Verilator accepts 'ref' DPI arguments (t_compiler_include_dpi)",
    ),
    (
        diag::DPIPureReturn,
        "Verilator accepts 'pure' void DPI imports (t_flag_ldflags)",
    ),
    (
        diag::InOutVarPortConn,
        "Verilator accepts a variable on an inout port (t_opt_const)",
    ),
    (
        diag::FormatSpecifierWidthNotAllowed,
        "Verilator's $display ignores a width on %C/%p (t_display)",
    ),
    (
        diag::FormatUnspecifiedType,
        "Verilator formats unpacked arrays without a specifier (t_sys_sformat, t_mem)",
    ),
    (
        diag::EmptyArgNotAllowed,
        "Verilator accepts empty $display arguments (t_display_time, t_past)",
    ),
    (
        diag::SampledValueFuncClock,
        "Verilator infers no clocking event for $past outside assertions (t_flag_csplit)",
    ),
    (
        diag::MacroOpsOutsideDefinition,
        "Verilator passes backtick macro operators through outside a definition (t_pp_display)",
    ),
    (
        diag::DisallowedPortDefault,
        "Verilator accepts an initializer on a non-variable output port (t_math_pow6)",
    ),
    (
        diag::ConstEvalFunctionIdentifiersMustBeLocal,
        "Verilator's constant-function evaluator allows non-local names (t_foreach_const)",
    ),
    (
        diag::UnrecognizedKeywordVersion,
        "empirical: reference Verilator accepts what slang rejects here (t_vams_basic)",
    ),
    (
        diag::CoverOptionImmutable,
        "empirical: reference Verilator accepts what slang rejects here (t_covergroup_option)",
    ),
    (
        diag::DPIPureArg,
        "empirical: reference Verilator accepts what slang rejects here (t_dpi_import)",
    ),
    (
        diag::ConstVarNoInitializer,
        "empirical: reference Verilator accepts what slang rejects here (t_var_const2)",
    ),
    (
        diag::TimeScaleFirstInScope,
        "empirical: reference Verilator accepts what slang rejects here (t_timescale_unit)",
    ),
    (
        diag::MethodKindMismatch,
        "empirical: reference Verilator accepts what slang rejects here (t_class_extern_args)",
    ),
    (
        diag::TaskFromFinal,
        "empirical: reference Verilator accepts what slang rejects here (t_timescale_parse)",
    ),
    (
        diag::CheckerHierarchical,
        "empirical: reference Verilator accepts what slang rejects here (t_timescale_nobackwards)",
    ),
    (
        diag::GlobalClockEventExpr,
        "empirical: reference Verilator accepts what slang rejects here (t_past_funcs)",
    ),
    (
        diag::ImmediateAssertNotInProc,
        "empirical: reference Verilator accepts what slang rejects here (t_assert_assert)",
    ),
    (
        diag::InferredValDefArg,
        "empirical: reference Verilator accepts what slang rejects here (t_assert_disable_count)",
    ),
    (
        diag::CompilationUnitFromPackage,
        "empirical: reference Verilator accepts what slang rejects here (t_package_using_dollar_unit)",
    ),
    (
        diag::ChainedMethodParens,
        "empirical: reference Verilator accepts what slang rejects here (t_enum_const_methods)",
    ),
    (
        diag::EnumValueSizeMismatch,
        "empirical: reference Verilator accepts what slang rejects here (t_enum_size)",
    ),
    (
        diag::TypeRefDeclVar,
        "empirical: reference Verilator accepts what slang rejects here (t_param_type_bit)",
    ),
    (
        diag::ObjectTooLarge,
        "empirical: reference Verilator accepts what slang rejects here (t_public_flat_rw_large_offset)",
    ),
    (
        diag::SelectAfterRangeSelect,
        "empirical: reference Verilator accepts what slang rejects here (t_slice_display)",
    ),
    (
        diag::BadIntegerCast,
        "empirical: reference Verilator accepts what slang rejects here (t_stream)",
    ),
    (
        diag::Delay3NotAllowed,
        "empirical: reference Verilator accepts what slang rejects here (t_gate_basic)",
    ),
    (
        diag::IfaceMethodNotVirtual,
        "empirical: reference Verilator accepts what slang rejects here (t_implements_typed)",
    ),
    (
        diag::InvalidRandomizeOverride,
        "empirical: reference Verilator accepts what slang rejects here (t_infinite_recursion)",
    ),
    (
        diag::VirtualIfaceHierRef,
        "empirical: reference Verilator accepts what slang rejects here (t_interface_ndup_member)",
    ),
    (
        diag::OverridingExtends,
        "empirical: reference Verilator accepts what slang rejects here (t_class_override)",
    ),
    (
        diag::MethodArgTypeMismatch,
        "empirical: reference Verilator accepts what slang rejects here (t_typedef_fwd_class)",
    ),
    (
        diag::RecursiveClassSpecialization,
        "empirical: reference Verilator accepts what slang rejects here (t_typename_class_debug)",
    ),
    (
        diag::IfaceImportExportTarget,
        "empirical: reference Verilator accepts what slang rejects here (t_modport_export_task)",
    ),
    (
        diag::AssignmentPatternNoMember,
        "empirical: reference Verilator accepts what slang rejects here (t_struct_unpacked_init_param)",
    ),
];

/// Verilator's own wording for routed diagnostics whose slang text differs.
pub static MESSAGE_OVERRIDES: &[(DiagCode, &str)] = &[
    (
        diag::MissingTimeScale,
        "Timescale missing on this module as other modules have it (IEEE 1800-2023 3.14.2.3)",
    ),
    (
        diag::ValueRangeUnbounded,
        "Unbounded on both sides of inside range [$:$] is always true",
    ),
];

/// The reason `code` is accepted although slang rejects it, if it is in [`ACCEPTED_ERRORS`].
pub fn accepted_error(code: DiagCode) -> Option<&'static str> {
    ACCEPTED_ERRORS
        .iter()
        .find(|(c, _)| *c == code)
        .map(|(_, why)| *why)
}

/// Look up the route for a slang diagnostic code.
pub fn lookup(code: DiagCode) -> Option<&'static Route> {
    use std::collections::HashMap;
    use std::sync::OnceLock;
    static INDEX: OnceLock<HashMap<DiagCode, &'static Route>> = OnceLock::new();
    INDEX
        .get_or_init(|| ROUTES.iter().map(|r| (r.slang, r)).collect())
        .get(&code)
        .copied()
}
