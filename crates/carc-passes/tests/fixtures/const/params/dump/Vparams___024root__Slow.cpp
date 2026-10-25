// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design implementation internals
// See Vparams.h for the primary calling header

#include "Vparams__pch.h"

void Vparams___024root___ctor_var_reset(Vparams___024root* vlSelf);

void Vparams___024root__ctor(Vparams___024root* vlSelf, Vparams__Syms* symsp, const char* namep) {
    vlSelf->vlSymsp = symsp;
    vlSelf->vlNamep = strdup(namep);
    // Construct members
    // Reset structure values
    Vparams___024root___ctor_var_reset(vlSelf);
}

Vparams___024root::Vparams___024root(Vparams__Syms* symsp, const char* namep) {
    Vparams___024root__ctor(this, symsp, namep);
}

void Vparams___024root__dtor(Vparams___024root* vlSelf) {
    // Destroy members
    VL_DO_DANGLING(std::free(const_cast<char*>(vlSelf->vlNamep)), vlSelf->vlNamep);
}

Vparams___024root::~Vparams___024root() {
    Vparams___024root__dtor(this);
}
