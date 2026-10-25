// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design implementation internals
// See Vtim.h for the primary calling header

#include "Vtim__pch.h"
#include "Vtim__Syms.h"
#include "Vtim___024root.h"

VL_INLINE_OPT VlCoroutine Vtim___024root___eval_initial__TOP__Vtiming__1(Vtim___024root* vlSelf) {
    (void)vlSelf;  // Prevent unused variable warning
    Vtim__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vtim___024root___eval_initial__TOP__Vtiming__1\n"); );
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.cnt = 0U;
    while (1U) {
        co_await vlSelfRef.__VtrigSched_h182901ce__0.trigger(0U, 
                                                             nullptr, 
                                                             "@(posedge tim.clk)", 
                                                             "s3/tim.sv", 
                                                             4);
        vlSelfRef.cnt = (0xfU & ((IData)(1U) + (IData)(vlSelfRef.cnt)));
        if ((3U == (IData)(vlSelfRef.cnt))) {
            vlSymsp->fireEvent(vlSelfRef.tim__DOT__ev);
        }
    }
}

#ifdef VL_DEBUG
VL_ATTR_COLD void Vtim___024root___dump_triggers__act(Vtim___024root* vlSelf);
#endif  // VL_DEBUG

void Vtim___024root___eval_triggers__act(Vtim___024root* vlSelf) {
    (void)vlSelf;  // Prevent unused variable warning
    Vtim__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vtim___024root___eval_triggers__act\n"); );
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.__VactTriggered.set(0U, vlSelfRef.__VdlySched.awaitingCurrentTime());
    vlSelfRef.__VactTriggered.set(1U, ((IData)(vlSelfRef.tim__DOT__clk) 
                                       & (~ (IData)(vlSelfRef.__Vtrigprevexpr___TOP__tim__DOT__clk__0))));
    vlSelfRef.__VactTriggered.set(2U, vlSelfRef.tim__DOT__ev.isFired());
    vlSelfRef.__Vtrigprevexpr___TOP__tim__DOT__clk__0 
        = vlSelfRef.tim__DOT__clk;
    if (vlSelfRef.tim__DOT__ev.isFired()) {
        vlSelfRef.tim__DOT__ev.clearFired();
    }
#ifdef VL_DEBUG
    if (VL_UNLIKELY(vlSymsp->_vm_contextp__->debug())) {
        Vtim___024root___dump_triggers__act(vlSelf);
    }
#endif
}
