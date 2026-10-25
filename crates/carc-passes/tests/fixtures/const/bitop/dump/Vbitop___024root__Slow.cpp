// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design implementation internals
// See Vbitop.h for the primary calling header

#include "Vbitop__pch.h"

void Vbitop___024root___ctor_var_reset(Vbitop___024root* vlSelf);

void Vbitop___024root__ctor(Vbitop___024root* vlSelf, Vbitop__Syms* symsp, const char* namep) {
    vlSelf->vlSymsp = symsp;
    vlSelf->vlNamep = strdup(namep);
    // Construct members
    // Reset structure values
    Vbitop___024root___ctor_var_reset(vlSelf);
}

Vbitop___024root::Vbitop___024root(Vbitop__Syms* symsp, const char* namep) {
    Vbitop___024root__ctor(this, symsp, namep);
}

void Vbitop___024root__dtor(Vbitop___024root* vlSelf) {
    // Destroy members
    VL_DO_DANGLING(std::free(const_cast<char*>(vlSelf->vlNamep)), vlSelf->vlNamep);
}

Vbitop___024root::~Vbitop___024root() {
    Vbitop___024root__dtor(this);
}
