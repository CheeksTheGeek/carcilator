// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design implementation internals
// See Vops.h for the primary calling header

#include "Vops__pch.h"

void Vops___024unit__ctor(Vops___024unit* vlSelf, Vops__Syms* symsp, const char* namep) {
    vlSelf->vlSymsp = symsp;
    vlSelf->vlNamep = strdup(namep);
    // Construct members
    // Reset structure values
}

Vops___024unit::Vops___024unit(Vops__Syms* symsp, const char* namep) {
    Vops___024unit__ctor(this, symsp, namep);
}

void Vops___024unit__dtor(Vops___024unit* vlSelf) {
    // Destroy members
    VL_DO_DANGLING(std::free(const_cast<char*>(vlSelf->vlNamep)), vlSelf->vlNamep);
}

Vops___024unit::~Vops___024unit() {
    Vops___024unit__dtor(this);
}
