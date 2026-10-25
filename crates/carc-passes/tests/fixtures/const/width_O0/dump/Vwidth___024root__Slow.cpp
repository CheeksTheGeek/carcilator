// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design implementation internals
// See Vwidth.h for the primary calling header

#include "Vwidth__pch.h"

void Vwidth___024root___ctor_var_reset(Vwidth___024root* vlSelf);

void Vwidth___024root__ctor(Vwidth___024root* vlSelf, Vwidth__Syms* symsp, const char* namep) {
    vlSelf->vlSymsp = symsp;
    vlSelf->vlNamep = strdup(namep);
    // Construct members
    // Reset structure values
    Vwidth___024root___ctor_var_reset(vlSelf);
}

Vwidth___024root::Vwidth___024root(Vwidth__Syms* symsp, const char* namep) {
    Vwidth___024root__ctor(this, symsp, namep);
}

void Vwidth___024root__dtor(Vwidth___024root* vlSelf) {
    // Destroy members
    VL_DO_DANGLING(std::free(const_cast<char*>(vlSelf->vlNamep)), vlSelf->vlNamep);
}

Vwidth___024root::~Vwidth___024root() {
    Vwidth___024root__dtor(this);
}
