// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Names of VPI constants as `VerilatedVpiError::strFromVpi*` prints them in messages
//! (`verilated_vpi.cpp:1789-2262`); the tables are copied from there.
#![allow(non_upper_case_globals)]

use crate::ffi::*;

const VAL: &[&str] = &[
    "*undefined*",
    "vpiBinStrVal",
    "vpiOctStrVal",
    "vpiDecStrVal",
    "vpiHexStrVal",
    "vpiScalarVal",
    "vpiIntVal",
    "vpiRealVal",
    "vpiStringVal",
    "vpiVectorVal",
    "vpiStrengthVal",
    "vpiTimeVal",
    "vpiObjTypeVal",
    "vpiSuppressVal",
    "vpiShortIntVal",
    "vpiLongIntVal",
    "vpiShortRealVal",
    "vpiRawTwoStateVal",
    "vpiRawFourStateVal",
];
const OBJ: &[&str] = &[
    "*undefined*",
    "vpiAlways",
    "vpiAssignStmt",
    "vpiAssignment",
    "vpiBegin",
    "vpiCase",
    "vpiCaseItem",
    "vpiConstant",
    "vpiContAssign",
    "vpiDeassign",
    "vpiDefParam",
    "vpiDelayControl",
    "vpiDisable",
    "vpiEventControl",
    "vpiEventStmt",
    "vpiFor",
    "vpiForce",
    "vpiForever",
    "vpiFork",
    "vpiFuncCall",
    "vpiFunction",
    "vpiGate",
    "vpiIf",
    "vpiIfElse",
    "vpiInitial",
    "vpiIntegerVar",
    "vpiInterModPath",
    "vpiIterator",
    "vpiIODecl",
    "vpiMemory",
    "vpiMemoryWord",
    "vpiModPath",
    "vpiModule",
    "vpiNamedBegin",
    "vpiNamedEvent",
    "vpiNamedFork",
    "vpiNet",
    "vpiNetBit",
    "vpiNullStmt",
    "vpiOperation",
    "vpiParamAssign",
    "vpiParameter",
    "vpiPartSelect",
    "vpiPathTerm",
    "vpiPort",
    "vpiPortBit",
    "vpiPrimTerm",
    "vpiRealVar",
    "vpiReg",
    "vpiRegBit",
    "vpiRelease",
    "vpiRepeat",
    "vpiRepeatControl",
    "vpiSchedEvent",
    "vpiSpecParam",
    "vpiSwitch",
    "vpiSysFuncCall",
    "vpiSysTaskCall",
    "vpiTableEntry",
    "vpiTask",
    "vpiTaskCall",
    "vpiTchk",
    "vpiTchkTerm",
    "vpiTimeVar",
    "vpiTimeQueue",
    "vpiUdp",
    "vpiUdpDefn",
    "vpiUserSystf",
    "vpiVarSelect",
    "vpiWait",
    "vpiWhile",
    "vpiCondition",
    "vpiDelay",
    "vpiElseStmt",
    "vpiForIncStmt",
    "vpiForInitStmt",
    "vpiHighConn",
    "vpiLhs",
    "vpiIndex",
    "vpiLeftRange",
    "vpiLowConn",
    "vpiParent",
    "vpiRhs",
    "vpiRightRange",
    "vpiScope",
    "vpiSysTfCall",
    "vpiTchkDataTerm",
    "vpiTchkNotifier",
    "vpiTchkRefTerm",
    "vpiArgument",
    "vpiBit",
    "vpiDriver",
    "vpiInternalScope",
    "vpiLoad",
    "vpiModDataPathIn",
    "vpiModPathIn",
    "vpiModPathOut",
    "vpiOperand",
    "vpiPortInst",
    "vpiProcess",
    "vpiVariables",
    "vpiUse",
    "vpiExpr",
    "vpiPrimitive",
    "vpiStmt",
    "vpiAttribute",
    "vpiBitSelect",
    "vpiCallback",
    "vpiDelayTerm",
    "vpiDelayDevice",
    "vpiFrame",
    "vpiGateArray",
    "vpiModuleArray",
    "vpiPrimitiveArray",
    "vpiNetArray",
    "vpiRange",
    "vpiRegArray",
    "vpiSwitchArray",
    "vpiUdpArray",
    "vpiActiveTimeFormat",
    "vpiInTerm",
    "vpiInstanceArray",
    "vpiLocalDriver",
    "vpiLocalLoad",
    "vpiOutTerm",
    "vpiPorts",
    "vpiSimNet",
    "vpiTaskFunc",
    "vpiContAssignBit",
    "vpiNamedEventArray",
    "vpiIndexedPartSelect",
    "vpiBaseExpr",
    "vpiWidthExpr",
    "vpiGenScopeArray",
    "vpiGenScope",
    "vpiGenVar",
    "vpiAutomatics",
];
const OBJ_SV: &[&str] = &[
    "vpiPackage",
    "vpiInterface",
    "vpiProgram",
    "vpiInterfaceArray",
    "vpiProgramArray",
    "vpiTypespec",
    "vpiModport",
    "vpiInterfaceTfDecl",
    "vpiRefObj",
    "vpiTypeParameter",
    "vpiLongIntVar",
    "vpiShortIntVar",
    "vpiIntVar",
    "vpiShortRealVar",
    "vpiByteVar",
    "vpiClassVar",
    "vpiStringVar",
    "vpiEnumVar",
    "vpiStructVar",
    "vpiUnionVar",
    "vpiBitVar",
    "vpiClassObj",
    "vpiChandleVar",
    "vpiPackedArrayVar",
    "*undefined*",
    "vpiLongIntTypespec",
    "vpiShortRealTypespec",
    "vpiByteTypespec",
    "vpiShortIntTypespec",
    "vpiIntTypespec",
    "vpiClassTypespec",
    "vpiStringTypespec",
    "vpiChandleTypespec",
    "vpiEnumTypespec",
    "vpiEnumConst",
    "vpiIntegerTypespec",
    "vpiTimeTypespec",
    "vpiRealTypespec",
    "vpiStructTypespec",
    "vpiUnionTypespec",
    "vpiBitTypespec",
    "vpiLogicTypespec",
    "vpiArrayTypespec",
    "vpiVoidTypespec",
    "vpiTypespecMember",
    "vpiDistItem",
    "vpiAliasStmt",
    "vpiThread",
    "vpiMethodFuncCall",
    "vpiMethodTaskCall",
    "vpiClockingBlock",
    "vpiClockingIODecl",
    "vpiClassDefn",
    "vpiConstraint",
    "vpiConstraintOrdering",
    "vpiPropertyDecl",
    "vpiPropertySpec",
    "vpiPropertyExpr",
    "vpiMulticlockSequenceExpr",
    "vpiClockedSeq",
    "vpiPropertyInst",
    "vpiSequenceDecl",
    "vpiCaseProperty",
    "*undefined*",
    "vpiSequenceInst",
    "vpiImmediateAssert",
    "vpiReturn",
    "vpiAnyPattern",
    "vpiTaggedPattern",
    "vpiStructPattern",
    "vpiDoWhile",
    "vpiOrderedWait",
    "vpiWaitFork",
    "vpiDisableFork",
    "vpiExpectStmt",
    "vpiForeachStmt",
    "vpiFinal",
    "vpiExtends",
    "vpiDistribution",
    "vpiSeqFormalDecl",
    "vpiEnumNet",
    "vpiIntegerNet",
    "vpiTimeNet",
    "vpiStructNet",
    "vpiBreak",
    "vpiContinue",
    "vpiAssert",
    "vpiAssume",
    "vpiCover",
    "vpiDisableCondition",
    "vpiClockingEvent",
    "vpiReturnStmt",
    "vpiPackedArrayTypespec",
    "vpiPackedArrayNet",
    "vpiImmediateAssume",
    "vpiImmediateCover",
    "vpiSequenceTypespec",
    "vpiPropertyTypespec",
    "vpiEventTypespec",
    "vpiPropFormalDecl",
];
const METHOD: &[&str] = &[
    "vpiCondition",
    "vpiDelay",
    "vpiElseStmt",
    "vpiForIncStmt",
    "vpiForInitStmt",
    "vpiHighConn",
    "vpiLhs",
    "vpiIndex",
    "vpiLeftRange",
    "vpiLowConn",
    "vpiParent",
    "vpiRhs",
    "vpiRightRange",
    "vpiScope",
    "vpiSysTfCall",
    "vpiTchkDataTerm",
    "vpiTchkNotifier",
    "vpiTchkRefTerm",
    "vpiArgument",
    "vpiBit",
    "vpiDriver",
    "vpiInternalScope",
    "vpiLoad",
    "vpiModDataPathIn",
    "vpiModPathIn",
    "vpiModPathOut",
    "vpiOperand",
    "vpiPortInst",
    "vpiProcess",
    "vpiVariables",
    "vpiUse",
    "vpiExpr",
    "vpiPrimitive",
    "vpiStmt",
];
const CB: &[&str] = &[
    "*undefined*",
    "cbValueChange",
    "cbStmt",
    "cbForce",
    "cbRelease",
    "cbAtStartOfSimTime",
    "cbReadWriteSynch",
    "cbReadOnlySynch",
    "cbNextSimTime",
    "cbAfterDelay",
    "cbEndOfCompile",
    "cbStartOfSimulation",
    "cbEndOfSimulation",
    "cbError",
    "cbTchkViolation",
    "cbStartOfSave",
    "cbEndOfSave",
    "cbStartOfRestart",
    "cbEndOfRestart",
    "cbStartOfReset",
    "cbEndOfReset",
    "cbEnterInteractive",
    "cbExitInteractive",
    "cbInteractiveScopeChange",
    "cbUnresolvedSystf",
    "cbAssign",
    "cbDeassign",
    "cbDisable",
    "cbPLIError",
    "cbSignal",
    "cbNBASynch",
    "cbAtEndOfSimTime",
];
const PROP: &[&str] = &[
    "*undefined or other*",
    "vpiType",
    "vpiName",
    "vpiFullName",
    "vpiSize",
    "vpiFile",
    "vpiLineNo",
    "vpiTopModule",
    "vpiCellInstance",
    "vpiDefName",
    "vpiProtected",
    "vpiTimeUnit",
    "vpiTimePrecision",
    "vpiDefNetType",
    "vpiUnconnDrive",
    "vpiDefFile",
    "vpiDefLineNo",
    "vpiScalar",
    "vpiVector",
    "vpiExplicitName",
    "vpiDirection",
    "vpiConnByName",
    "vpiNetType",
    "vpiExplicitScalared",
    "vpiExplicitVectored",
    "vpiExpanded",
    "vpiImplicitDecl",
    "vpiChargeStrength",
    "vpiArray",
    "vpiPortIndex",
    "vpiTermIndex",
    "vpiStrength0",
    "vpiStrength1",
    "vpiPrimType",
    "vpiPolarity",
    "vpiDataPolarity",
    "vpiEdge",
    "vpiPathType",
    "vpiTchkType",
    "vpiOpType",
    "vpiConstType",
    "vpiBlocking",
    "vpiCaseType",
    "vpiFuncType",
    "vpiNetDeclAssign",
    "vpiUserDefn",
    "vpiScheduled",
    "*undefined*",
    "*undefined*",
    "vpiActive",
    "vpiAutomatic",
    "vpiCell",
    "vpiConfig",
    "vpiConstantSelect",
    "vpiDecompile",
    "vpiDefAttribute",
    "vpiDelayType",
    "vpiIteratorType",
    "vpiLibrary",
    "*undefined*",
    "vpiOffset",
    "vpiResolvedNetType",
    "vpiSaveRestartID",
    "vpiSaveRestartLocation",
    "vpiValid",
    "vpiSigned",
    "vpiStop",
    "vpiFinish",
    "vpiReset",
    "vpiSetInteractiveScope",
    "vpiLocalParam",
    "vpiModPathHasIfNone",
    "vpiIndexedPartSelectType",
    "vpiIsMemory",
    "vpiIsProtected",
];
const CONST: &[&str] = &[
    "*undefined*",
    "vpiDecConst",
    "vpiRealConst",
    "vpiBinaryConst",
    "vpiOctConst",
    "vpiHexConst",
    "vpiStringConst",
    "vpiIntConst",
    "vpiTimeConst",
];

fn at(t: &'static [&'static str], v: i32, max: i32) -> &'static str {
    if v < 0 {
        return t[0];
    }
    t[if v <= max { v as usize } else { 0 }]
}

/// `strFromVpiVal`.
pub fn val_name(v: i32) -> &'static str {
    at(VAL, v, vpiRawFourStateVal)
}

/// `strFromVpiObjType`.
pub fn obj_type_name(v: i32) -> &'static str {
    if v < 0 {
        return OBJ[0];
    }
    if v == vpiUnionNet {
        return "vpiUnionNet";
    }
    if v <= vpiAutomatics {
        return OBJ[v as usize];
    }
    if (vpiPackage..=vpiPropFormalDecl).contains(&v) {
        return OBJ_SV[(v - vpiPackage) as usize];
    }
    OBJ[0]
}

/// `strFromVpiMethod`.
pub fn method_name(v: i32) -> &'static str {
    if v == vpiActual {
        return "vpiActual";
    }
    if (vpiPackage..=vpiPropFormalDecl).contains(&v) {
        return obj_type_name(v);
    }
    if !(vpiCondition..=vpiStmt).contains(&v) {
        return "*undefined*";
    }
    METHOD[(v - vpiCondition) as usize]
}

/// `strFromVpiCallbackReason`.
pub fn cb_name(v: i32) -> &'static str {
    at(CB, v, cbAtEndOfSimTime)
}

/// `strFromVpiProp`.
pub fn prop_name(v: i32) -> &'static str {
    if v == vpiUndefined {
        return "vpiUndefined";
    }
    at(PROP, v, vpiIsProtected)
}

/// `strFromVpiConstType`.
pub fn const_type_name(v: i32) -> &'static str {
    at(CONST, v, vpiTimeConst)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_match_verilator() {
        // `SELF_CHECK_ENUM_STR` rows of `VerilatedVpi::selfTest` (verilated_vpi.cpp:2300-2540).
        assert_eq!(prop_name(vpiLocalParam), "vpiLocalParam");
        assert_eq!(prop_name(vpiUndefined), "vpiUndefined");
        assert_eq!(prop_name(vpiConstType), "vpiConstType");
        assert_eq!(const_type_name(vpiStringConst), "vpiStringConst");
        assert_eq!(const_type_name(-1), "*undefined*");
        assert_eq!(obj_type_name(vpiParameter), "vpiParameter");
        assert_eq!(obj_type_name(vpiUnionNet), "vpiUnionNet");
        assert_eq!(method_name(vpiActual), "vpiActual");
        assert_eq!(method_name(vpiCondition), "vpiCondition");
        assert_eq!(cb_name(cbAtEndOfSimTime), "cbAtEndOfSimTime");
        assert_eq!(val_name(vpiVectorVal), "vpiVectorVal");
        assert_eq!(val_name(1000), "*undefined*");
    }
}
