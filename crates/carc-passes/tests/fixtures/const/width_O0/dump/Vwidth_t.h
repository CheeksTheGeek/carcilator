// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design internal header
// See Vwidth.h for the primary calling header

#ifndef VERILATED_VWIDTH_T_H_
#define VERILATED_VWIDTH_T_H_  // guard

#include "verilated.h"


class Vwidth__Syms;

class alignas(VL_CACHE_LINE_BYTES) Vwidth_t final {
  public:

    // TRIVIALLY CONSTRUCTIBLE STATE
    ::CData/*0:0*/ __PVT__a1;
    ::CData/*0:0*/ __PVT__b1;
    ::CData/*0:0*/ __PVT__y1;
    ::IData/*31:0*/ __PVT__a32;
    ::IData/*31:0*/ __PVT__b32;
    ::VlWide<3>/*64:0*/ __PVT__a65;
    ::VlWide<4>/*127:0*/ __PVT__a128;
    ::VlWide<4>/*127:0*/ __PVT__b128;
    ::IData/*31:0*/ __PVT__s32;
    ::IData/*31:0*/ __PVT__y32;
    ::VlWide<3>/*64:0*/ __PVT__y65;
    ::VlWide<4>/*127:0*/ __PVT__y128;
    ::IData/*31:0*/ __PVT__ys32;
    ::QData/*32:0*/ __PVT__a33;
    ::QData/*63:0*/ __PVT__a64;
    ::QData/*63:0*/ __PVT__b64;
    ::QData/*63:0*/ __PVT__s64;
    ::QData/*32:0*/ __PVT__y33;
    ::QData/*63:0*/ __PVT__y64;
    ::QData/*63:0*/ __PVT__ys64;

    // INTERNAL VARIABLES
    Vwidth__Syms* vlSymsp;
    const char* vlNamep;

    // CONSTRUCTORS
    Vwidth_t(Vwidth__Syms* symsp, const char* namep);
    ~Vwidth_t();
    VL_UNCOPYABLE(Vwidth_t);
    VL_UNMOVABLE(Vwidth_t);

    // INTERNAL METHODS
};


#endif  // guard
