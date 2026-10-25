// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design implementation internals
// See Vwidth.h for the primary calling header

#include "Vwidth__pch.h"

void Vwidth___024unit__ctor(Vwidth___024unit* vlSelf, Vwidth__Syms* symsp, const char* namep) {
    vlSelf->vlSymsp = symsp;
    vlSelf->vlNamep = strdup(namep);
    // Construct members
    // Reset structure values
}

Vwidth___024unit::Vwidth___024unit(Vwidth__Syms* symsp, const char* namep) {
    Vwidth___024unit__ctor(this, symsp, namep);
}

void Vwidth___024unit__dtor(Vwidth___024unit* vlSelf) {
    // Destroy members
    VL_DO_DANGLING(std::free(const_cast<char*>(vlSelf->vlNamep)), vlSelf->vlNamep);
}

Vwidth___024unit::~Vwidth___024unit() {
    Vwidth___024unit__dtor(this);
}
