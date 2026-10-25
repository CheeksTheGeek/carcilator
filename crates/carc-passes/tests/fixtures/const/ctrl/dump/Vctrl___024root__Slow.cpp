// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design implementation internals
// See Vctrl.h for the primary calling header

#include "Vctrl__pch.h"

void Vctrl___024root___ctor_var_reset(Vctrl___024root* vlSelf);

void Vctrl___024root__ctor(Vctrl___024root* vlSelf, Vctrl__Syms* symsp, const char* namep) {
    vlSelf->vlSymsp = symsp;
    vlSelf->vlNamep = strdup(namep);
    // Construct members
    // Reset structure values
    Vctrl___024root___ctor_var_reset(vlSelf);
}

Vctrl___024root::Vctrl___024root(Vctrl__Syms* symsp, const char* namep) {
    Vctrl___024root__ctor(this, symsp, namep);
}

void Vctrl___024root__dtor(Vctrl___024root* vlSelf) {
    // Destroy members
    VL_DO_DANGLING(std::free(const_cast<char*>(vlSelf->vlNamep)), vlSelf->vlNamep);
}

Vctrl___024root::~Vctrl___024root() {
    Vctrl___024root__dtor(this);
}
