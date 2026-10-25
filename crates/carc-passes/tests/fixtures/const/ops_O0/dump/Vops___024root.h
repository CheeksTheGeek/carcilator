// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design internal header
// See Vops.h for the primary calling header

#ifndef VERILATED_VOPS___024ROOT_H_
#define VERILATED_VOPS___024ROOT_H_  // guard

#include "verilated.h"
class Vops___024unit;
class Vops_t;


class Vops__Syms;

class alignas(VL_CACHE_LINE_BYTES) Vops___024root final {
  public:
    // CELLS
    Vops_t* __PVT__t;
    Vops___024unit* __PVT____024unit;

    // TOP LEVEL PORTS
    union {
        struct {
            VL_IN8(a,7,0);
            VL_IN8(b,7,0);
            VL_IN8(sa,7,0);
            VL_IN8(sb,7,0);
            VL_IN(w,31,0);
            VL_IN8(c,0,0);
            VL_IN8(d,0,0);
            VL_INW(x65,64,0,3);
            VL_OUT8(y0,7,0);
            VL_OUT8(y1,7,0);
            VL_OUT8(y2,7,0);
            VL_OUT8(y3,7,0);
            VL_OUT8(y4,7,0);
            VL_OUT8(y5,7,0);
            VL_OUT8(y6,7,0);
            VL_OUT8(y7,7,0);
            VL_OUT16(y8,15,0);
            VL_OUT8(o0,0,0);
            VL_OUT8(o1,0,0);
            VL_OUT8(o2,0,0);
            VL_OUT8(o3,0,0);
            VL_OUT8(o4,0,0);
            VL_OUT8(o5,0,0);
            VL_OUT8(o6,0,0);
            VL_OUT8(o7,0,0);
            VL_OUT8(o8,0,0);
            VL_OUT8(o9,0,0);
            VL_OUT16(ys0,15,0);
            VL_OUTW(y65,64,0,3);
        } __VprimaryPorts;
    };

    // TRIVIALLY CONSTRUCTIBLE STATE
    ::CData/*0:0*/ __VstlFirstIteration;
    ::CData/*0:0*/ __VstlExecute;
    ::CData/*7:0*/ __Vtrigprevexpr___TOP__a__0;
    ::CData/*7:0*/ __Vtrigprevexpr___TOP__b__0;
    ::CData/*7:0*/ __Vtrigprevexpr___TOP__sa__0;
    ::CData/*7:0*/ __Vtrigprevexpr___TOP__sb__0;
    ::CData/*0:0*/ __Vtrigprevexpr___TOP__c__0;
    ::CData/*0:0*/ __Vtrigprevexpr___TOP__d__0;
    ::CData/*0:0*/ __VicoDidInit;
    ::CData/*0:0*/ __VicoExecute;
    ::IData/*31:0*/ __Vtrigprevexpr___TOP__w__0;
    ::VlWide<3>/*64:0*/ __Vtrigprevexpr___TOP__x65__0;
    ::VlUnpacked<::QData/*63:0*/, 1> __VstlTriggered;
    ::VlUnpacked<::QData/*63:0*/, 2> __VicoTriggered;

    // INTERNAL VARIABLES
    Vops__Syms* vlSymsp;
    const char* vlNamep;

    // CONSTRUCTORS
    Vops___024root(Vops__Syms* symsp, const char* namep);
    ~Vops___024root();
    VL_UNCOPYABLE(Vops___024root);
    VL_UNMOVABLE(Vops___024root);

    // INTERNAL METHODS
};


#endif  // guard
