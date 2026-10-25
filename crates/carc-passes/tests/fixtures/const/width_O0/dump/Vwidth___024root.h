// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design internal header
// See Vwidth.h for the primary calling header

#ifndef VERILATED_VWIDTH___024ROOT_H_
#define VERILATED_VWIDTH___024ROOT_H_  // guard

#include "verilated.h"
class Vwidth___024unit;
class Vwidth_t;


class Vwidth__Syms;

class alignas(VL_CACHE_LINE_BYTES) Vwidth___024root final {
  public:
    // CELLS
    Vwidth_t* __PVT__t;
    Vwidth___024unit* __PVT____024unit;

    // TOP LEVEL PORTS
    union {
        struct {
            VL_IN8(a1,0,0);
            VL_IN8(b1,0,0);
            VL_IN(a32,31,0);
            VL_IN(b32,31,0);
            VL_IN64(a33,32,0);
            VL_IN64(a64,63,0);
            VL_IN64(b64,63,0);
            VL_INW(a65,64,0,3);
            VL_INW(a128,127,0,4);
            VL_INW(b128,127,0,4);
            VL_IN(s32,31,0);
            VL_IN64(s64,63,0);
            VL_OUT8(y1,0,0);
            VL_OUT(y32,31,0);
            VL_OUT64(y33,32,0);
            VL_OUT64(y64,63,0);
            VL_OUTW(y65,64,0,3);
            VL_OUTW(y128,127,0,4);
            VL_OUT(ys32,31,0);
            VL_OUT64(ys64,63,0);
        } __VprimaryPorts;
    };

    // TRIVIALLY CONSTRUCTIBLE STATE
    ::CData/*0:0*/ __VstlFirstIteration;
    ::CData/*0:0*/ __VstlExecute;
    ::CData/*0:0*/ __Vtrigprevexpr___TOP__a1__0;
    ::CData/*0:0*/ __Vtrigprevexpr___TOP__b1__0;
    ::CData/*0:0*/ __VicoDidInit;
    ::CData/*0:0*/ __VicoExecute;
    ::IData/*31:0*/ __Vtrigprevexpr___TOP__a32__0;
    ::IData/*31:0*/ __Vtrigprevexpr___TOP__b32__0;
    ::VlWide<3>/*64:0*/ __Vtrigprevexpr___TOP__a65__0;
    ::VlWide<4>/*127:0*/ __Vtrigprevexpr___TOP__a128__0;
    ::VlWide<4>/*127:0*/ __Vtrigprevexpr___TOP__b128__0;
    ::IData/*31:0*/ __Vtrigprevexpr___TOP__s32__0;
    ::QData/*32:0*/ __Vtrigprevexpr___TOP__a33__0;
    ::QData/*63:0*/ __Vtrigprevexpr___TOP__a64__0;
    ::QData/*63:0*/ __Vtrigprevexpr___TOP__b64__0;
    ::QData/*63:0*/ __Vtrigprevexpr___TOP__s64__0;
    ::VlUnpacked<::QData/*63:0*/, 1> __VstlTriggered;
    ::VlUnpacked<::QData/*63:0*/, 2> __VicoTriggered;

    // INTERNAL VARIABLES
    Vwidth__Syms* vlSymsp;
    const char* vlNamep;

    // CONSTRUCTORS
    Vwidth___024root(Vwidth__Syms* symsp, const char* namep);
    ~Vwidth___024root();
    VL_UNCOPYABLE(Vwidth___024root);
    VL_UNMOVABLE(Vwidth___024root);

    // INTERNAL METHODS
};


#endif  // guard
