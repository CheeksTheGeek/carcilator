// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design internal header
// See Vctrl.h for the primary calling header

#ifndef VERILATED_VCTRL___024ROOT_H_
#define VERILATED_VCTRL___024ROOT_H_  // guard

#include "verilated.h"
class Vctrl___024unit;
class Vctrl_t;


class Vctrl__Syms;

class alignas(VL_CACHE_LINE_BYTES) Vctrl___024root final {
  public:
    // CELLS
    Vctrl_t* __PVT__t;
    Vctrl___024unit* __PVT____024unit;

    // TOP LEVEL PORTS
    union {
        struct {
            VL_IN8(clk,0,0);
            VL_IN8(sel,1,0);
            VL_IN8(a,7,0);
            VL_IN8(b,7,0);
            VL_OUT8(y,7,0);
            VL_OUT8(z,7,0);
            VL_OUT8(w,7,0);
        } __VprimaryPorts;
    };

    // TRIVIALLY CONSTRUCTIBLE STATE
    ::CData/*0:0*/ __VstlFirstIteration;
    ::CData/*0:0*/ __VstlExecute;
    ::CData/*0:0*/ __Vtrigprevexpr___TOP__clk__0;
    ::CData/*1:0*/ __Vtrigprevexpr___TOP__sel__0;
    ::CData/*7:0*/ __Vtrigprevexpr___TOP__a__0;
    ::CData/*7:0*/ __Vtrigprevexpr___TOP__b__0;
    ::CData/*0:0*/ __VicoDidInit;
    ::CData/*0:0*/ __VicoExecute;
    ::CData/*0:0*/ __Vtrigprevexpr___TOP__clk__1;
    ::CData/*0:0*/ __VnbaExecute;
    ::VlUnpacked<::QData/*63:0*/, 1> __VstlTriggered;
    ::VlUnpacked<::QData/*63:0*/, 2> __VicoTriggered;
    ::VlUnpacked<::QData/*63:0*/, 1> __VactTriggered;
    ::VlUnpacked<::QData/*63:0*/, 1> __VnbaTriggered;

    // INTERNAL VARIABLES
    Vctrl__Syms* vlSymsp;
    const char* vlNamep;

    // CONSTRUCTORS
    Vctrl___024root(Vctrl__Syms* symsp, const char* namep);
    ~Vctrl___024root();
    VL_UNCOPYABLE(Vctrl___024root);
    VL_UNMOVABLE(Vctrl___024root);

    // INTERNAL METHODS
};


#endif  // guard
