// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Predicates of the small value enums and of `AstVar`, mirroring V3AstAttr.h
//! (`VDirection`, `VVarType`) and V3AstNodeOther.h:2441-2760 (`AstVar`).

use crate::{VAccess, VDirection, VLifetime, VVarType, VarData};

impl VDirection {
    /// V3AstAttr.h:1490 `isInout()`.
    pub fn is_inout(self) -> bool {
        self == VDirection::INOUT
    }
    /// V3AstAttr.h:1491 `isInoutOrRef()`.
    pub fn is_inout_or_ref(self) -> bool {
        matches!(
            self,
            VDirection::INOUT | VDirection::REF | VDirection::CONSTREF
        )
    }
    /// V3AstAttr.h:1492 `isInput()`.
    pub fn is_input(self) -> bool {
        self == VDirection::INPUT
    }
    /// V3AstAttr.h:1493 `isNonOutput()`.
    pub fn is_non_output(self) -> bool {
        matches!(
            self,
            VDirection::INPUT | VDirection::INOUT | VDirection::REF | VDirection::CONSTREF
        )
    }
    /// V3AstAttr.h:1496 `isOutput()`.
    pub fn is_output(self) -> bool {
        self == VDirection::OUTPUT
    }
    /// V3AstAttr.h:1497 `isReadOnly()`.
    pub fn is_read_only(self) -> bool {
        matches!(self, VDirection::INPUT | VDirection::CONSTREF)
    }
    /// V3AstAttr.h:1498 `isWritable()`.
    pub fn is_writable(self) -> bool {
        matches!(
            self,
            VDirection::OUTPUT | VDirection::INOUT | VDirection::REF
        )
    }
    /// V3AstAttr.h:1499 `isRef()`.
    pub fn is_ref(self) -> bool {
        self == VDirection::REF
    }
    /// V3AstAttr.h:1500 `isConstRef()`.
    pub fn is_const_ref(self) -> bool {
        self == VDirection::CONSTREF
    }
    /// V3AstAttr.h:1511 `pinAccess()`.
    pub fn pin_access(self) -> VAccess {
        match self {
            VDirection::NONE => VAccess::NOCHANGE,
            VDirection::INPUT | VDirection::CONSTREF => VAccess::READ,
            VDirection::OUTPUT => VAccess::WRITE,
            _ => VAccess::READWRITE,
        }
    }
}

impl VLifetime {
    /// V3AstAttr.h:1922 `isAutomatic()`.
    pub fn is_automatic(self) -> bool {
        matches!(
            self,
            VLifetime::AUTOMATIC_EXPLICIT | VLifetime::AUTOMATIC_IMPLICIT
        )
    }
    /// V3AstAttr.h:1923 `isStatic()`.
    pub fn is_static(self) -> bool {
        matches!(
            self,
            VLifetime::STATIC_EXPLICIT | VLifetime::STATIC_IMPLICIT
        )
    }
    /// V3AstAttr.h:1924 `isStaticExplicit()`.
    pub fn is_static_explicit(self) -> bool {
        self == VLifetime::STATIC_EXPLICIT
    }
}

impl VVarType {
    /// V3AstAttr.h:2420 `isParam()`.
    pub fn is_param(self) -> bool {
        matches!(self, VVarType::GPARAM | VVarType::LPARAM)
    }
    /// V3AstAttr.h:2421 `isSignal()`.
    pub fn is_signal(self) -> bool {
        matches!(
            self,
            VVarType::WIRE
                | VVarType::WREAL
                | VVarType::TRIWIRE
                | VVarType::TRI0
                | VVarType::TRI1
                | VVarType::PORT
                | VVarType::SUPPLY0
                | VVarType::SUPPLY1
                | VVarType::VAR
                | VVarType::TRIOR
                | VVarType::TRIAND
        )
    }
    /// V3AstAttr.h:2426 `isNet()`.
    pub fn is_net(self) -> bool {
        matches!(
            self,
            VVarType::WIRE
                | VVarType::TRIWIRE
                | VVarType::TRI0
                | VVarType::TRI1
                | VVarType::SUPPLY0
                | VVarType::SUPPLY1
                | VVarType::TRIOR
                | VVarType::TRIAND
        )
    }
    /// V3AstAttr.h:2430 `isWor()`.
    pub fn is_wor(self) -> bool {
        self == VVarType::TRIOR
    }
    /// V3AstAttr.h:2431 `isWiredNet()`.
    pub fn is_wired_net(self) -> bool {
        matches!(self, VVarType::TRIOR | VVarType::TRIAND)
    }
    /// V3AstAttr.h:2442 `isTemp()`.
    pub fn is_temp(self) -> bool {
        matches!(
            self,
            VVarType::BLOCKTEMP | VVarType::MODULETEMP | VVarType::STMTTEMP | VVarType::XTEMP
        )
    }
}

impl VarData {
    /// `AstVar::isIO()`.
    pub fn is_io(&self) -> bool {
        self.direction != VDirection::NONE
    }
    /// `AstVar::isInout()`.
    pub fn is_inout(&self) -> bool {
        self.direction.is_inout()
    }
    /// `AstVar::isInput()`.
    pub fn is_input(&self) -> bool {
        self.direction.is_input()
    }
    /// `AstVar::isNonOutput()`.
    pub fn is_non_output(&self) -> bool {
        self.direction.is_non_output()
    }
    /// `AstVar::isReadOnly()`.
    pub fn is_read_only(&self) -> bool {
        self.direction.is_read_only()
    }
    /// `AstVar::isWritable()`.
    pub fn is_writable(&self) -> bool {
        self.direction.is_writable()
    }
    /// `AstVar::isRef()`.
    pub fn is_ref(&self) -> bool {
        self.direction.is_ref()
    }
    /// `AstVar::isConstRef()`.
    pub fn is_const_ref(&self) -> bool {
        self.direction.is_const_ref()
    }
    /// `AstVar::isIfaceRef()`.
    pub fn is_iface_ref(&self) -> bool {
        self.var_type == VVarType::IFACEREF
    }
    /// `AstVar::isParam()`.
    pub fn is_param(&self) -> bool {
        self.var_type.is_param()
    }
    /// `AstVar::isGParam()`.
    pub fn is_g_param(&self) -> bool {
        self.var_type == VVarType::GPARAM
    }
    /// `AstVar::isGenVar()`.
    pub fn is_gen_var(&self) -> bool {
        self.var_type == VVarType::GENVAR
    }
    /// `AstVar::isSignal()`.
    pub fn is_signal(&self) -> bool {
        self.var_type.is_signal()
    }
    /// `AstVar::isNet()`.
    pub fn is_net(&self) -> bool {
        self.var_type.is_net()
    }
    /// `AstVar::isTemp()`.
    pub fn is_temp(&self) -> bool {
        self.var_type.is_temp()
    }
    /// `AstVar::isClassMember()`.
    pub fn is_class_member(&self) -> bool {
        self.var_type == VVarType::MEMBER
    }
    /// `AstVar::direction(flag)`: INOUT also marks the variable tristate.
    pub fn set_direction(&mut self, flag: VDirection) {
        self.direction = flag;
        if flag == VDirection::INOUT {
            self.tristate = true;
        }
    }
    /// `AstVar::combineType(VVarType)` (V3AstNodes.cpp:4387).
    pub fn combine_type(&mut self, ty: VVarType) {
        self.var_type = ty;
        if matches!(ty, VVarType::TRIWIRE | VVarType::TRI0 | VVarType::TRI1) {
            self.tristate = true;
        }
        if ty == VVarType::TRI0 {
            self.is_pulldown = true;
        }
        if ty == VVarType::TRI1 {
            self.is_pullup = true;
        }
        if ty.is_param() {
            self.is_const = true;
        }
    }
}
