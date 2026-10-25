// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design implementation internals
// See Vconcat.h for the primary calling header

#include "Vconcat__pch.h"

void Vconcat___024root___ctor_var_reset(Vconcat___024root* vlSelf);

void Vconcat___024root__ctor(Vconcat___024root* vlSelf, Vconcat__Syms* symsp, const char* namep) {
    vlSelf->vlSymsp = symsp;
    vlSelf->vlNamep = strdup(namep);
    // Construct members
    // Reset structure values
    Vconcat___024root___ctor_var_reset(vlSelf);
}

Vconcat___024root::Vconcat___024root(Vconcat__Syms* symsp, const char* namep) {
    Vconcat___024root__ctor(this, symsp, namep);
}

void Vconcat___024root__dtor(Vconcat___024root* vlSelf) {
    // Destroy members
    VL_DO_DANGLING(std::free(const_cast<char*>(vlSelf->vlNamep)), vlSelf->vlNamep);
}

Vconcat___024root::~Vconcat___024root() {
    Vconcat___024root__dtor(this);
}
