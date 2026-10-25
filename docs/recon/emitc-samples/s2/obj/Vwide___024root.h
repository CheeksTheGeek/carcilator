// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design internal header
// See Vwide.h for the primary calling header

#ifndef VERILATED_VWIDE___024ROOT_H_
#define VERILATED_VWIDE___024ROOT_H_  // guard

#include "verilated.h"


class Vwide__Syms;

class alignas(VL_CACHE_LINE_BYTES) Vwide___024root final : public VerilatedModule {
  public:

    // DESIGN SPECIFIC STATE
    VL_IN8(clk,0,0);
    CData/*0:0*/ __VstlFirstIteration;
    CData/*0:0*/ __Vtrigprevexpr___TOP__clk__0;
    CData/*0:0*/ __VactContinue;
    VL_INW(a,127,0,4);
    VL_INW(b,127,0,4);
    VL_OUTW(s,127,0,4);
    VL_OUTW(m,199,0,7);
    VlWide<4>/*127:0*/ wide__DOT__r;
    IData/*31:0*/ __VactIterCount;
    VlTriggerVec<1> __VstlTriggered;
    VlTriggerVec<1> __VactTriggered;
    VlTriggerVec<1> __VnbaTriggered;

    // INTERNAL VARIABLES
    Vwide__Syms* const vlSymsp;

    // CONSTRUCTORS
    Vwide___024root(Vwide__Syms* symsp, const char* v__name);
    ~Vwide___024root();
    VL_UNCOPYABLE(Vwide___024root);

    // INTERNAL METHODS
    void __Vconfigure(bool first);
};


#endif  // guard
