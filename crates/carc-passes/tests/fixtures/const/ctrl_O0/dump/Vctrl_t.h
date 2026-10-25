// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design internal header
// See Vctrl.h for the primary calling header

#ifndef VERILATED_VCTRL_T_H_
#define VERILATED_VCTRL_T_H_  // guard

#include "verilated.h"


class Vctrl__Syms;

class alignas(VL_CACHE_LINE_BYTES) Vctrl_t final {
  public:

    // TRIVIALLY CONSTRUCTIBLE STATE
    ::CData/*0:0*/ __PVT__clk;
    ::CData/*1:0*/ __PVT__sel;
    ::CData/*7:0*/ __PVT__a;
    ::CData/*7:0*/ __PVT__b;
    ::CData/*7:0*/ __PVT__y;
    ::CData/*7:0*/ __PVT__z;
    ::CData/*7:0*/ __PVT__w;
    ::CData/*7:0*/ __PVT__r;
    ::CData/*0:0*/ __PVT__c;
    ::CData/*0:0*/ __PVT__d;
    ::CData/*0:0*/ __PVT__e;
    ::CData/*0:0*/ __PVT__f;
    ::CData/*0:0*/ __PVT__g;
    ::CData/*7:0*/ __Vdly__r_0;

    // INTERNAL VARIABLES
    Vctrl__Syms* vlSymsp;
    const char* vlNamep;

    // CONSTRUCTORS
    Vctrl_t(Vctrl__Syms* symsp, const char* namep);
    ~Vctrl_t();
    VL_UNCOPYABLE(Vctrl_t);
    VL_UNMOVABLE(Vctrl_t);

    // INTERNAL METHODS
};


#endif  // guard
