// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design implementation internals
// See Vtim.h for the primary calling header

#include "Vtim__pch.h"
#include "Vtim__Syms.h"
#include "Vtim___024root.h"

void Vtim___024root___ctor_var_reset(Vtim___024root* vlSelf);

Vtim___024root::Vtim___024root(Vtim__Syms* symsp, const char* v__name)
    : VerilatedModule{v__name}
    , __VdlySched{*symsp->_vm_contextp__}
    , vlSymsp{symsp}
 {
    // Reset structure values
    Vtim___024root___ctor_var_reset(this);
}

void Vtim___024root::__Vconfigure(bool first) {
    (void)first;  // Prevent unused variable warning
}

Vtim___024root::~Vtim___024root() {
}
