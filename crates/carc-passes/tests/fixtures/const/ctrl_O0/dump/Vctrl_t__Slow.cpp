// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design implementation internals
// See Vctrl.h for the primary calling header

#include "Vctrl__pch.h"

void Vctrl_t___ctor_var_reset(Vctrl_t* vlSelf);

void Vctrl_t__ctor(Vctrl_t* vlSelf, Vctrl__Syms* symsp, const char* namep) {
    vlSelf->vlSymsp = symsp;
    vlSelf->vlNamep = strdup(namep);
    // Construct members
    // Reset structure values
    Vctrl_t___ctor_var_reset(vlSelf);
}

Vctrl_t::Vctrl_t(Vctrl__Syms* symsp, const char* namep) {
    Vctrl_t__ctor(this, symsp, namep);
}

void Vctrl_t__dtor(Vctrl_t* vlSelf) {
    // Destroy members
    VL_DO_DANGLING(std::free(const_cast<char*>(vlSelf->vlNamep)), vlSelf->vlNamep);
}

Vctrl_t::~Vctrl_t() {
    Vctrl_t__dtor(this);
}
