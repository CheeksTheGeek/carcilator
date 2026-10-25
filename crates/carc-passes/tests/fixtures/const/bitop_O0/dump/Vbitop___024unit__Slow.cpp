// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design implementation internals
// See Vbitop.h for the primary calling header

#include "Vbitop__pch.h"

void Vbitop___024unit__ctor(Vbitop___024unit* vlSelf, Vbitop__Syms* symsp, const char* namep) {
    vlSelf->vlSymsp = symsp;
    vlSelf->vlNamep = strdup(namep);
    // Construct members
    // Reset structure values
}

Vbitop___024unit::Vbitop___024unit(Vbitop__Syms* symsp, const char* namep) {
    Vbitop___024unit__ctor(this, symsp, namep);
}

void Vbitop___024unit__dtor(Vbitop___024unit* vlSelf) {
    // Destroy members
    VL_DO_DANGLING(std::free(const_cast<char*>(vlSelf->vlNamep)), vlSelf->vlNamep);
}

Vbitop___024unit::~Vbitop___024unit() {
    Vbitop___024unit__dtor(this);
}
