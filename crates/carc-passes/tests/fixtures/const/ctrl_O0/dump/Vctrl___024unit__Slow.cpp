// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design implementation internals
// See Vctrl.h for the primary calling header

#include "Vctrl__pch.h"

void Vctrl___024unit__ctor(Vctrl___024unit* vlSelf, Vctrl__Syms* symsp, const char* namep) {
    vlSelf->vlSymsp = symsp;
    vlSelf->vlNamep = strdup(namep);
    // Construct members
    // Reset structure values
}

Vctrl___024unit::Vctrl___024unit(Vctrl__Syms* symsp, const char* namep) {
    Vctrl___024unit__ctor(this, symsp, namep);
}

void Vctrl___024unit__dtor(Vctrl___024unit* vlSelf) {
    // Destroy members
    VL_DO_DANGLING(std::free(const_cast<char*>(vlSelf->vlNamep)), vlSelf->vlNamep);
}

Vctrl___024unit::~Vctrl___024unit() {
    Vctrl___024unit__dtor(this);
}
