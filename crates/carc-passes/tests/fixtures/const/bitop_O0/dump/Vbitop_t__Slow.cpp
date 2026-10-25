// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design implementation internals
// See Vbitop.h for the primary calling header

#include "Vbitop__pch.h"

void Vbitop_t___ctor_var_reset(Vbitop_t* vlSelf);

void Vbitop_t__ctor(Vbitop_t* vlSelf, Vbitop__Syms* symsp, const char* namep) {
    vlSelf->vlSymsp = symsp;
    vlSelf->vlNamep = strdup(namep);
    // Construct members
    // Reset structure values
    Vbitop_t___ctor_var_reset(vlSelf);
}

Vbitop_t::Vbitop_t(Vbitop__Syms* symsp, const char* namep) {
    Vbitop_t__ctor(this, symsp, namep);
}

void Vbitop_t__dtor(Vbitop_t* vlSelf) {
    // Destroy members
    VL_DO_DANGLING(std::free(const_cast<char*>(vlSelf->vlNamep)), vlSelf->vlNamep);
}

Vbitop_t::~Vbitop_t() {
    Vbitop_t__dtor(this);
}
