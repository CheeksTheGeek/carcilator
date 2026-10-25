// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design internal header
// See Vtim.h for the primary calling header

#ifndef VERILATED_VTIM___024ROOT_H_
#define VERILATED_VTIM___024ROOT_H_  // guard

#include "verilated.h"
#include "verilated_timing.h"


class Vtim__Syms;

class alignas(VL_CACHE_LINE_BYTES) Vtim___024root final : public VerilatedModule {
  public:

    // DESIGN SPECIFIC STATE
    CData/*0:0*/ tim__DOT__clk;
    VL_OUT8(cnt,3,0);
    CData/*0:0*/ __Vtrigprevexpr___TOP__tim__DOT__clk__0;
    CData/*0:0*/ __VactContinue;
    IData/*31:0*/ __VactIterCount;
    VlEvent tim__DOT__ev;
    VlDelayScheduler __VdlySched;
    VlTriggerScheduler __VtrigSched_h182901ce__0;
    VlTriggerScheduler __VtrigSched_h9f458fd3__0;
    VlTriggerVec<3> __VactTriggered;
    VlTriggerVec<3> __VnbaTriggered;

    // INTERNAL VARIABLES
    Vtim__Syms* const vlSymsp;

    // CONSTRUCTORS
    Vtim___024root(Vtim__Syms* symsp, const char* v__name);
    ~Vtim___024root();
    VL_UNCOPYABLE(Vtim___024root);

    // INTERNAL METHODS
    void __Vconfigure(bool first);
};


#endif  // guard
