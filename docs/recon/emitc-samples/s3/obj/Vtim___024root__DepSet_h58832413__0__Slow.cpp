// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design implementation internals
// See Vtim.h for the primary calling header

#include "Vtim__pch.h"
#include "Vtim___024root.h"

VL_ATTR_COLD void Vtim___024root___eval_static__TOP(Vtim___024root* vlSelf);

VL_ATTR_COLD void Vtim___024root___eval_static(Vtim___024root* vlSelf) {
    (void)vlSelf;  // Prevent unused variable warning
    Vtim__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vtim___024root___eval_static\n"); );
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    Vtim___024root___eval_static__TOP(vlSelf);
}

VL_ATTR_COLD void Vtim___024root___eval_static__TOP(Vtim___024root* vlSelf) {
    (void)vlSelf;  // Prevent unused variable warning
    Vtim__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vtim___024root___eval_static__TOP\n"); );
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelfRef.tim__DOT__clk = 0U;
}

VL_ATTR_COLD void Vtim___024root___eval_final(Vtim___024root* vlSelf) {
    (void)vlSelf;  // Prevent unused variable warning
    Vtim__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vtim___024root___eval_final\n"); );
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

VL_ATTR_COLD void Vtim___024root___eval_settle(Vtim___024root* vlSelf) {
    (void)vlSelf;  // Prevent unused variable warning
    Vtim__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vtim___024root___eval_settle\n"); );
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

#ifdef VL_DEBUG
VL_ATTR_COLD void Vtim___024root___dump_triggers__act(Vtim___024root* vlSelf) {
    (void)vlSelf;  // Prevent unused variable warning
    Vtim__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vtim___024root___dump_triggers__act\n"); );
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    if ((1U & (~ vlSelfRef.__VactTriggered.any()))) {
        VL_DBG_MSGF("         No triggers active\n");
    }
    if ((1ULL & vlSelfRef.__VactTriggered.word(0U))) {
        VL_DBG_MSGF("         'act' region trigger index 0 is active: @([true] __VdlySched.awaitingCurrentTime())\n");
    }
    if ((2ULL & vlSelfRef.__VactTriggered.word(0U))) {
        VL_DBG_MSGF("         'act' region trigger index 1 is active: @(posedge tim.clk)\n");
    }
    if ((4ULL & vlSelfRef.__VactTriggered.word(0U))) {
        VL_DBG_MSGF("         'act' region trigger index 2 is active: @([event] tim.ev)\n");
    }
}
#endif  // VL_DEBUG

#ifdef VL_DEBUG
VL_ATTR_COLD void Vtim___024root___dump_triggers__nba(Vtim___024root* vlSelf) {
    (void)vlSelf;  // Prevent unused variable warning
    Vtim__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vtim___024root___dump_triggers__nba\n"); );
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    if ((1U & (~ vlSelfRef.__VnbaTriggered.any()))) {
        VL_DBG_MSGF("         No triggers active\n");
    }
    if ((1ULL & vlSelfRef.__VnbaTriggered.word(0U))) {
        VL_DBG_MSGF("         'nba' region trigger index 0 is active: @([true] __VdlySched.awaitingCurrentTime())\n");
    }
    if ((2ULL & vlSelfRef.__VnbaTriggered.word(0U))) {
        VL_DBG_MSGF("         'nba' region trigger index 1 is active: @(posedge tim.clk)\n");
    }
    if ((4ULL & vlSelfRef.__VnbaTriggered.word(0U))) {
        VL_DBG_MSGF("         'nba' region trigger index 2 is active: @([event] tim.ev)\n");
    }
}
#endif  // VL_DEBUG

VL_ATTR_COLD void Vtim___024root___ctor_var_reset(Vtim___024root* vlSelf) {
    (void)vlSelf;  // Prevent unused variable warning
    Vtim__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vtim___024root___ctor_var_reset\n"); );
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    vlSelf->cnt = VL_RAND_RESET_I(4);
    vlSelf->tim__DOT__clk = VL_RAND_RESET_I(1);
    vlSelf->__Vtrigprevexpr___TOP__tim__DOT__clk__0 = VL_RAND_RESET_I(1);
}
