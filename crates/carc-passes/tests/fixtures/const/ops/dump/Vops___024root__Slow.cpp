// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design implementation internals
// See Vops.h for the primary calling header

#include "Vops__pch.h"

void Vops___024root___ctor_var_reset(Vops___024root* vlSelf);

void Vops___024root__ctor(Vops___024root* vlSelf, Vops__Syms* symsp, const char* namep) {
    vlSelf->vlSymsp = symsp;
    vlSelf->vlNamep = strdup(namep);
    // Construct members
    // Reset structure values
    Vops___024root___ctor_var_reset(vlSelf);
}

Vops___024root::Vops___024root(Vops__Syms* symsp, const char* namep) {
    Vops___024root__ctor(this, symsp, namep);
}

void Vops___024root__dtor(Vops___024root* vlSelf) {
    // Destroy members
    VL_DO_DANGLING(std::free(const_cast<char*>(vlSelf->vlNamep)), vlSelf->vlNamep);
}

Vops___024root::~Vops___024root() {
    Vops___024root__dtor(this);
}
