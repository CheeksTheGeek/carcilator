// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design implementation internals
// See Vwidth.h for the primary calling header

#include "Vwidth__pch.h"

void Vwidth_t___ctor_var_reset(Vwidth_t* vlSelf);

void Vwidth_t__ctor(Vwidth_t* vlSelf, Vwidth__Syms* symsp, const char* namep) {
    vlSelf->vlSymsp = symsp;
    vlSelf->vlNamep = strdup(namep);
    // Construct members
    // Reset structure values
    Vwidth_t___ctor_var_reset(vlSelf);
}

Vwidth_t::Vwidth_t(Vwidth__Syms* symsp, const char* namep) {
    Vwidth_t__ctor(this, symsp, namep);
}

void Vwidth_t__dtor(Vwidth_t* vlSelf) {
    // Destroy members
    VL_DO_DANGLING(std::free(const_cast<char*>(vlSelf->vlNamep)), vlSelf->vlNamep);
}

Vwidth_t::~Vwidth_t() {
    Vwidth_t__dtor(this);
}
