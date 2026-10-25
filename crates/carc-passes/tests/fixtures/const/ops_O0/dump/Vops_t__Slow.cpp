// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design implementation internals
// See Vops.h for the primary calling header

#include "Vops__pch.h"

void Vops_t___ctor_var_reset(Vops_t* vlSelf);

void Vops_t__ctor(Vops_t* vlSelf, Vops__Syms* symsp, const char* namep) {
    vlSelf->vlSymsp = symsp;
    vlSelf->vlNamep = strdup(namep);
    // Construct members
    // Reset structure values
    Vops_t___ctor_var_reset(vlSelf);
}

Vops_t::Vops_t(Vops__Syms* symsp, const char* namep) {
    Vops_t__ctor(this, symsp, namep);
}

void Vops_t__dtor(Vops_t* vlSelf) {
    // Destroy members
    VL_DO_DANGLING(std::free(const_cast<char*>(vlSelf->vlNamep)), vlSelf->vlNamep);
}

Vops_t::~Vops_t() {
    Vops_t__dtor(this);
}
