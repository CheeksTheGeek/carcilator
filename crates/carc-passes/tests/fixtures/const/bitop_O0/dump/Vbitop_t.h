// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design internal header
// See Vbitop.h for the primary calling header

#ifndef VERILATED_VBITOP_T_H_
#define VERILATED_VBITOP_T_H_  // guard

#include "verilated.h"


class Vbitop__Syms;

class alignas(VL_CACHE_LINE_BYTES) Vbitop_t final {
  public:

    // TRIVIALLY CONSTRUCTIBLE STATE
    ::CData/*7:0*/ __PVT__a;
    ::CData/*7:0*/ __PVT__b;
    ::CData/*7:0*/ __PVT__c;
    ::CData/*0:0*/ __PVT__p;
    ::CData/*0:0*/ __PVT__q;
    ::CData/*0:0*/ __PVT__r;
    ::CData/*0:0*/ __PVT__o1;
    ::CData/*0:0*/ __PVT__o2;
    ::CData/*0:0*/ __PVT__o3;
    ::CData/*0:0*/ __PVT__o4;
    ::CData/*0:0*/ __PVT__o5;
    ::CData/*0:0*/ __PVT__o6;
    ::CData/*0:0*/ __PVT__o7;
    ::QData/*63:0*/ __PVT__w;

    // INTERNAL VARIABLES
    Vbitop__Syms* vlSymsp;
    const char* vlNamep;

    // CONSTRUCTORS
    Vbitop_t(Vbitop__Syms* symsp, const char* namep);
    ~Vbitop_t();
    VL_UNCOPYABLE(Vbitop_t);
    VL_UNMOVABLE(Vbitop_t);

    // INTERNAL METHODS
};


#endif  // guard
