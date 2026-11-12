// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `vpi_user.h` / `sv_vpi_user.h` types and the constants the implementation uses. The values
//! are those of the vendored headers in `include/`.
#![allow(non_camel_case_types, non_upper_case_globals, dead_code)]

use std::ffi::{c_char, c_void};

/// `vpiHandle` (`PLI_UINT32*`).
pub type vpiHandle = *mut u32;

/// `s_vpi_time`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SVpiTime {
    pub type_: i32,
    pub high: u32,
    pub low: u32,
    pub real: f64,
}

/// `s_vpi_vecval`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SVpiVecval {
    pub aval: u32,
    pub bval: u32,
}

/// `s_vpi_value`'s union.
#[repr(C)]
#[derive(Clone, Copy)]
pub union VpiValueU {
    pub str_: *mut c_char,
    pub scalar: i32,
    pub integer: i32,
    pub real: f64,
    pub time: *mut SVpiTime,
    pub vector: *mut SVpiVecval,
    pub strength: *mut c_void,
    pub misc: *mut c_char,
}

/// `s_vpi_value`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SVpiValue {
    pub format: i32,
    pub value: VpiValueU,
}

/// `s_vpi_arrayvalue`'s union (every member is a pointer, so they share one slot).
#[repr(C)]
#[derive(Clone, Copy)]
pub union VpiArrayU {
    pub integers: *mut i32,
    pub shortints: *mut i16,
    pub longints: *mut i64,
    pub rawvals: *mut u8,
    pub vectors: *mut SVpiVecval,
    pub times: *mut SVpiTime,
    pub reals: *mut f64,
    pub shortreals: *mut f32,
}

/// `s_vpi_arrayvalue`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SVpiArrayValue {
    pub format: u32,
    pub flags: u32,
    pub value: VpiArrayU,
}

/// `s_cb_data`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SCbData {
    pub reason: i32,
    pub cb_rtn: Option<unsafe extern "C" fn(*mut SCbData) -> i32>,
    pub obj: vpiHandle,
    pub time: *mut SVpiTime,
    pub value: *mut SVpiValue,
    pub index: i32,
    pub user_data: *mut c_char,
}

/// `s_vpi_error_info`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SVpiErrorInfo {
    pub state: i32,
    pub level: i32,
    pub message: *mut c_char,
    pub product: *mut c_char,
    pub code: *mut c_char,
    pub file: *mut c_char,
    pub line: i32,
}

/// `s_vpi_vlog_info`.
#[repr(C)]
pub struct SVpiVlogInfo {
    pub argc: i32,
    pub argv: *mut *mut c_char,
    pub product: *mut c_char,
    pub version: *mut c_char,
}

/// `s_vpi_systf_data` (clause 38.37).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SVpiSystfData {
    pub type_: i32,
    pub sysfunctype: i32,
    pub tfname: *mut c_char,
    pub calltf: Option<unsafe extern "C" fn(*mut c_char) -> i32>,
    pub compiletf: Option<unsafe extern "C" fn(*mut c_char) -> i32>,
    pub sizetf: Option<unsafe extern "C" fn(*mut c_char) -> i32>,
    pub user_data: *mut c_char,
}

// Object types.
pub const vpiOperation: i32 = 39;
pub const vpiIODecl: i32 = 28;
pub const vpiPortType: i32 = 611;
pub const vpiConnByName: i32 = 21;
pub const vpiExplicitName: i32 = 19;
pub const vpiUnionVar: i32 = 619;
pub const vpiElement: i32 = 743;
pub const vpiSysFuncCall: i32 = 56;
pub const vpiSysTaskCall: i32 = 57;
pub const vpiUserSystf: i32 = 67;
pub const vpiSysTfCall: i32 = 85;
pub const vpiArgument: i32 = 89;
pub const vpiFuncType: i32 = 44;
pub const vpiSysTask: i32 = 1;
pub const vpiSysFunc: i32 = 2;
pub const vpiConstant: i32 = 7;
pub const vpiIntegerVar: i32 = 25;
pub const vpiModule: i32 = 32;
pub const vpiNet: i32 = 36;
pub const vpiParameter: i32 = 41;
pub const vpiPartSelect: i32 = 42;
pub const vpiRealVar: i32 = 47;
pub const vpiReg: i32 = 48;
pub const vpiBitSelect: i32 = 106;
pub const vpiCallback: i32 = 107;
pub const vpiRange: i32 = 115;
pub const vpiRegArray: i32 = 116;
pub const vpiGenScope: i32 = 134;
pub const vpiGenScopeArray: i32 = 133;
pub const vpiTimeVar: i32 = 63;
pub const vpiInterface: i32 = 601;
pub const vpiModport: i32 = 606;
pub const vpiLongIntVar: i32 = 610;
pub const vpiShortIntVar: i32 = 611;
pub const vpiIntVar: i32 = 612;
pub const vpiByteVar: i32 = 614;
pub const vpiStringVar: i32 = 616;
pub const vpiEnumVar: i32 = 617;
pub const vpiStructVar: i32 = 618;
pub const vpiBitVar: i32 = 620;
pub const vpiPackedArrayVar: i32 = 623;
// Methods and properties.
pub const vpiUndefined: i32 = -1;
pub const vpiType: i32 = 1;
pub const vpiName: i32 = 2;
pub const vpiFullName: i32 = 3;
pub const vpiSize: i32 = 4;
pub const vpiDefName: i32 = 9;
pub const vpiTimeUnit: i32 = 11;
pub const vpiTimePrecision: i32 = 12;
pub const vpiScalar: i32 = 17;
pub const vpiVector: i32 = 18;
pub const vpiDirection: i32 = 20;
pub const vpiInput: i32 = 1;
pub const vpiOutput: i32 = 2;
pub const vpiInout: i32 = 3;
pub const vpiNoDirection: i32 = 5;
pub const vpiConstType: i32 = 40;
pub const vpiSigned: i32 = 65;
pub const vpiStop: i32 = 66;
pub const vpiFinish: i32 = 67;
pub const vpiIndex: i32 = 78;
pub const vpiLeftRange: i32 = 79;
pub const vpiParent: i32 = 81;
pub const vpiRightRange: i32 = 83;
pub const vpiScope: i32 = 84;
pub const vpiInternalScope: i32 = 92;
pub const vpiVariables: i32 = 100;
pub const vpiPacked: i32 = 630;
pub const vpiMember: i32 = 742;
pub const vpiInstance: i32 = 745;
pub const vpiDecConst: i32 = 1;
// Value formats.
pub const vpiBinStrVal: i32 = 1;
pub const vpiOctStrVal: i32 = 2;
pub const vpiDecStrVal: i32 = 3;
pub const vpiHexStrVal: i32 = 4;
pub const vpiScalarVal: i32 = 5;
pub const vpiIntVal: i32 = 6;
pub const vpiRealVal: i32 = 7;
pub const vpiStringVal: i32 = 8;
pub const vpiVectorVal: i32 = 9;
pub const vpiTimeVal: i32 = 11;
pub const vpiObjTypeVal: i32 = 12;
pub const vpiSuppressVal: i32 = 13;
pub const vpiNoDelay: i32 = 1;
pub const vpiInertialDelay: i32 = 2;
pub const vpiForceFlag: i32 = 5;
pub const vpiReleaseFlag: i32 = 6;
pub const vpi0: i32 = 0;
pub const vpi1: i32 = 1;
pub const vpiZ: i32 = 2;
pub const vpiX: i32 = 3;
pub const vpiH: i32 = 4;
pub const vpiL: i32 = 5;
// Time types.
pub const vpiScaledRealTime: i32 = 1;
pub const vpiSimTime: i32 = 2;
pub const vpiSuppressTime: i32 = 3;
// Error levels.
pub const vpiNotice: i32 = 1;
pub const vpiWarning: i32 = 2;
pub const vpiError: i32 = 3;
pub const vpiSystem: i32 = 4;
pub const vpiInternal: i32 = 5;
// Callback reasons.
pub const cbValueChange: i32 = 1;
pub const cbAtStartOfSimTime: i32 = 5;
pub const cbReadWriteSynch: i32 = 6;
pub const cbReadOnlySynch: i32 = 7;
pub const cbNextSimTime: i32 = 8;
pub const cbAfterDelay: i32 = 9;
pub const cbEndOfCompile: i32 = 10;
pub const cbStartOfSimulation: i32 = 11;
pub const cbEndOfSimulation: i32 = 12;
pub const cbError: i32 = 13;
pub const cbNBASynch: i32 = 30;
pub const cbEnterInteractive: i32 = 21;
pub const cbExitInteractive: i32 = 22;
pub const cbInteractiveScopeChange: i32 = 23;
pub const cbPLIError: i32 = 28;
pub const cbAtEndOfSimTime: i32 = 31;
pub const vpiIterator: i32 = 27;
pub const vpiNetArray: i32 = 114;
pub const vpiPort: i32 = 44;
pub const vpiLowConn: i32 = 80;
pub const vpiHighConn: i32 = 76;
pub const vpiPortIndex: i32 = 29;
pub const vpiActual: i32 = 700;
pub const vpiTop: i32 = 600;
pub const vpiRealConst: i32 = 2;
pub const vpiStringConst: i32 = 6;

// Constants only the name tables (`names.rs`) need.
pub const vpiRawFourStateVal: i32 = 18;
pub const vpiUnionNet: i32 = 525;
pub const vpiAutomatics: i32 = 136;
pub const vpiPackage: i32 = 600;
pub const vpiPropFormalDecl: i32 = 699;
pub const vpiCondition: i32 = 71;
pub const vpiStmt: i32 = 104;
pub const vpiIsProtected: i32 = 74;
pub const vpiTimeConst: i32 = 8;
pub const vpiLocalParam: i32 = 70;
