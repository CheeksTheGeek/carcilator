// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design internal header
// See Vops.h for the primary calling header

#ifndef VERILATED_VOPS_T_H_
#define VERILATED_VOPS_T_H_  // guard

#include "verilated.h"


class Vops__Syms;

class alignas(VL_CACHE_LINE_BYTES) Vops_t final {
  public:

    // TRIVIALLY CONSTRUCTIBLE STATE
    ::CData/*7:0*/ __PVT__a;
    ::CData/*7:0*/ __PVT__b;
    ::CData/*7:0*/ __PVT__sa;
    ::CData/*7:0*/ __PVT__sb;
    ::CData/*0:0*/ __PVT__c;
    ::CData/*0:0*/ __PVT__d;
    ::CData/*7:0*/ __PVT__y0;
    ::CData/*7:0*/ __PVT__y1;
    ::CData/*7:0*/ __PVT__y2;
    ::CData/*7:0*/ __PVT__y3;
    ::CData/*7:0*/ __PVT__y4;
    ::CData/*7:0*/ __PVT__y5;
    ::CData/*7:0*/ __PVT__y6;
    ::CData/*7:0*/ __PVT__y7;
    ::CData/*0:0*/ __PVT__o0;
    ::CData/*0:0*/ __PVT__o1;
    ::CData/*0:0*/ __PVT__o2;
    ::CData/*0:0*/ __PVT__o3;
    ::CData/*0:0*/ __PVT__o4;
    ::CData/*0:0*/ __PVT__o5;
    ::CData/*0:0*/ __PVT__o6;
    ::CData/*0:0*/ __PVT__o7;
    ::CData/*0:0*/ __PVT__o8;
    ::CData/*0:0*/ __PVT__o9;
    ::SData/*15:0*/ __PVT__y8;
    ::SData/*15:0*/ __PVT__ys0;
    ::IData/*31:0*/ __PVT__w;
    ::VlWide<3>/*64:0*/ __PVT__x65;
    ::VlWide<3>/*64:0*/ __PVT__y65;

    // INTERNAL VARIABLES
    Vops__Syms* vlSymsp;
    const char* vlNamep;

    // CONSTRUCTORS
    Vops_t(Vops__Syms* symsp, const char* namep);
    ~Vops_t();
    VL_UNCOPYABLE(Vops_t);
    VL_UNMOVABLE(Vops_t);

    // INTERNAL METHODS
};


#endif  // guard
