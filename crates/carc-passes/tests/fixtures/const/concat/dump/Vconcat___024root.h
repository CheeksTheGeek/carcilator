// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design internal header
// See Vconcat.h for the primary calling header

#ifndef VERILATED_VCONCAT___024ROOT_H_
#define VERILATED_VCONCAT___024ROOT_H_  // guard

#include "verilated.h"


class Vconcat__Syms;

class alignas(VL_CACHE_LINE_BYTES) Vconcat___024root final {
  public:

    // TOP LEVEL PORTS
    union {
        struct {
            VL_IN8(a,7,0);
            VL_IN8(b,7,0);
            VL_IN(w,31,0);
            VL_IN64(q,63,0);
            VL_OUT16(y1,15,0);
            VL_OUT(y2,31,0);
            VL_OUT8(y3,7,0);
            VL_OUT8(y4,0,0);
            VL_OUT64(y5,63,0);
            VL_OUT8(y6,3,0);
            VL_OUTW(y7,95,0,3);
        } __VprimaryPorts;
    };

    // TRIVIALLY CONSTRUCTIBLE STATE
    ::CData/*7:0*/ __Vtrigprevexpr___TOP__a__0;
    ::CData/*7:0*/ __Vtrigprevexpr___TOP__b__0;
    ::CData/*0:0*/ __VicoDidInit;
    ::IData/*31:0*/ __Vtrigprevexpr___TOP__w__0;
    ::QData/*63:0*/ __Vtrigprevexpr___TOP__q__0;
    ::VlUnpacked<::QData/*63:0*/, 1> __VstlTriggered;
    ::VlUnpacked<::QData/*63:0*/, 2> __VicoTriggered;

    // INTERNAL VARIABLES
    Vconcat__Syms* vlSymsp;
    const char* vlNamep;

    // CONSTRUCTORS
    Vconcat___024root(Vconcat__Syms* symsp, const char* namep);
    ~Vconcat___024root();
    VL_UNCOPYABLE(Vconcat___024root);
    VL_UNMOVABLE(Vconcat___024root);

    // INTERNAL METHODS
};


#endif  // guard
