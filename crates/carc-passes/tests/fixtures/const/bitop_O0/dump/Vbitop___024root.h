// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design internal header
// See Vbitop.h for the primary calling header

#ifndef VERILATED_VBITOP___024ROOT_H_
#define VERILATED_VBITOP___024ROOT_H_  // guard

#include "verilated.h"
class Vbitop___024unit;
class Vbitop_t;


class Vbitop__Syms;

class alignas(VL_CACHE_LINE_BYTES) Vbitop___024root final {
  public:
    // CELLS
    Vbitop_t* __PVT__t;
    Vbitop___024unit* __PVT____024unit;

    // TOP LEVEL PORTS
    union {
        struct {
            VL_IN8(a,7,0);
            VL_IN8(b,7,0);
            VL_IN8(c,7,0);
            VL_IN64(w,63,0);
            VL_IN8(p,0,0);
            VL_IN8(q,0,0);
            VL_IN8(r,0,0);
            VL_OUT8(o1,0,0);
            VL_OUT8(o2,0,0);
            VL_OUT8(o3,0,0);
            VL_OUT8(o4,0,0);
            VL_OUT8(o5,0,0);
            VL_OUT8(o6,0,0);
            VL_OUT8(o7,0,0);
        } __VprimaryPorts;
    };

    // TRIVIALLY CONSTRUCTIBLE STATE
    ::CData/*0:0*/ __VstlFirstIteration;
    ::CData/*0:0*/ __VstlExecute;
    ::CData/*7:0*/ __Vtrigprevexpr___TOP__a__0;
    ::CData/*7:0*/ __Vtrigprevexpr___TOP__b__0;
    ::CData/*7:0*/ __Vtrigprevexpr___TOP__c__0;
    ::CData/*0:0*/ __Vtrigprevexpr___TOP__p__0;
    ::CData/*0:0*/ __Vtrigprevexpr___TOP__q__0;
    ::CData/*0:0*/ __Vtrigprevexpr___TOP__r__0;
    ::CData/*0:0*/ __VicoDidInit;
    ::CData/*0:0*/ __VicoExecute;
    ::QData/*63:0*/ __Vtrigprevexpr___TOP__w__0;
    ::VlUnpacked<::QData/*63:0*/, 1> __VstlTriggered;
    ::VlUnpacked<::QData/*63:0*/, 2> __VicoTriggered;

    // INTERNAL VARIABLES
    Vbitop__Syms* vlSymsp;
    const char* vlNamep;

    // CONSTRUCTORS
    Vbitop___024root(Vbitop__Syms* symsp, const char* namep);
    ~Vbitop___024root();
    VL_UNCOPYABLE(Vbitop___024root);
    VL_UNMOVABLE(Vbitop___024root);

    // INTERNAL METHODS
};


#endif  // guard
