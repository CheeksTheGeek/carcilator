// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design internal header
// See Vparams.h for the primary calling header

#ifndef VERILATED_VPARAMS___024ROOT_H_
#define VERILATED_VPARAMS___024ROOT_H_  // guard

#include "verilated.h"


class Vparams__Syms;

class alignas(VL_CACHE_LINE_BYTES) Vparams___024root final {
  public:

    // TOP LEVEL PORTS
    union {
        struct {
            VL_IN8(a,3,0);
            VL_OUT8(y,3,0);
            VL_OUT8(x,3,0);
            VL_OUT8(z,3,0);
            VL_OUT8(o,0,0);
        } __VprimaryPorts;
    };

    // TRIVIALLY CONSTRUCTIBLE STATE
    ::CData/*3:0*/ __Vtrigprevexpr___TOP__a__0;
    ::CData/*0:0*/ __VicoDidInit;
    ::VlUnpacked<::QData/*63:0*/, 1> __VstlTriggered;
    ::VlUnpacked<::QData/*63:0*/, 2> __VicoTriggered;

    // INTERNAL VARIABLES
    Vparams__Syms* vlSymsp;
    const char* vlNamep;

    // CONSTRUCTORS
    Vparams___024root(Vparams__Syms* symsp, const char* namep);
    ~Vparams___024root();
    VL_UNCOPYABLE(Vparams___024root);
    VL_UNMOVABLE(Vparams___024root);

    // INTERNAL METHODS
};


#endif  // guard
