// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design implementation internals
// See Vtim.h for the primary calling header

#include "Vtim__pch.h"
#include "Vtim___024root.h"

VlCoroutine Vtim___024root___eval_initial__TOP__Vtiming__0(Vtim___024root* vlSelf);
VlCoroutine Vtim___024root___eval_initial__TOP__Vtiming__1(Vtim___024root* vlSelf);
VlCoroutine Vtim___024root___eval_initial__TOP__Vtiming__2(Vtim___024root* vlSelf);
VlCoroutine Vtim___024root___eval_initial__TOP__Vtiming__3(Vtim___024root* vlSelf);

void Vtim___024root___eval_initial(Vtim___024root* vlSelf) {
    (void)vlSelf;  // Prevent unused variable warning
    Vtim__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vtim___024root___eval_initial\n"); );
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    Vtim___024root___eval_initial__TOP__Vtiming__0(vlSelf);
    Vtim___024root___eval_initial__TOP__Vtiming__1(vlSelf);
    Vtim___024root___eval_initial__TOP__Vtiming__2(vlSelf);
    Vtim___024root___eval_initial__TOP__Vtiming__3(vlSelf);
    vlSelfRef.__Vtrigprevexpr___TOP__tim__DOT__clk__0 
        = vlSelfRef.tim__DOT__clk;
}

VL_INLINE_OPT VlCoroutine Vtim___024root___eval_initial__TOP__Vtiming__0(Vtim___024root* vlSelf) {
    (void)vlSelf;  // Prevent unused variable warning
    Vtim__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vtim___024root___eval_initial__TOP__Vtiming__0\n"); );
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    while (1U) {
        co_await vlSelfRef.__VdlySched.delay(5ULL, 
                                             nullptr, 
                                             "s3/tim.sv", 
                                             3);
        vlSelfRef.tim__DOT__clk = (1U & (~ (IData)(vlSelfRef.tim__DOT__clk)));
    }
}

VL_INLINE_OPT VlCoroutine Vtim___024root___eval_initial__TOP__Vtiming__2(Vtim___024root* vlSelf) {
    (void)vlSelf;  // Prevent unused variable warning
    Vtim__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vtim___024root___eval_initial__TOP__Vtiming__2\n"); );
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    while (1U) {
        co_await vlSelfRef.__VtrigSched_h9f458fd3__0.trigger(0U, 
                                                             nullptr, 
                                                             "@([event] tim.ev)", 
                                                             "s3/tim.sv", 
                                                             5);
        co_await vlSelfRef.__VdlySched.delay(2ULL, 
                                             nullptr, 
                                             "s3/tim.sv", 
                                             5);
        VL_WRITEF_NX("ev %0#\n",0,4,vlSelfRef.cnt);
    }
}

VL_INLINE_OPT VlCoroutine Vtim___024root___eval_initial__TOP__Vtiming__3(Vtim___024root* vlSelf) {
    (void)vlSelf;  // Prevent unused variable warning
    Vtim__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vtim___024root___eval_initial__TOP__Vtiming__3\n"); );
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    co_await vlSelfRef.__VdlySched.delay(0x64ULL, nullptr, 
                                         "s3/tim.sv", 
                                         6);
    VL_FINISH_MT("s3/tim.sv", 6, "");
}

void Vtim___024root___eval_act(Vtim___024root* vlSelf) {
    (void)vlSelf;  // Prevent unused variable warning
    Vtim__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vtim___024root___eval_act\n"); );
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

void Vtim___024root___eval_nba(Vtim___024root* vlSelf) {
    (void)vlSelf;  // Prevent unused variable warning
    Vtim__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vtim___024root___eval_nba\n"); );
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

void Vtim___024root___timing_resume(Vtim___024root* vlSelf) {
    (void)vlSelf;  // Prevent unused variable warning
    Vtim__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vtim___024root___timing_resume\n"); );
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    if ((2ULL & vlSelfRef.__VactTriggered.word(0U))) {
        vlSelfRef.__VtrigSched_h182901ce__0.resume(
                                                   "@(posedge tim.clk)");
    }
    if ((4ULL & vlSelfRef.__VactTriggered.word(0U))) {
        vlSelfRef.__VtrigSched_h9f458fd3__0.resume(
                                                   "@([event] tim.ev)");
    }
    if ((1ULL & vlSelfRef.__VactTriggered.word(0U))) {
        vlSelfRef.__VdlySched.resume();
    }
}

void Vtim___024root___timing_commit(Vtim___024root* vlSelf) {
    (void)vlSelf;  // Prevent unused variable warning
    Vtim__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vtim___024root___timing_commit\n"); );
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    if ((! (2ULL & vlSelfRef.__VactTriggered.word(0U)))) {
        vlSelfRef.__VtrigSched_h182901ce__0.commit(
                                                   "@(posedge tim.clk)");
    }
    if ((! (4ULL & vlSelfRef.__VactTriggered.word(0U)))) {
        vlSelfRef.__VtrigSched_h9f458fd3__0.commit(
                                                   "@([event] tim.ev)");
    }
}

void Vtim___024root___eval_triggers__act(Vtim___024root* vlSelf);

bool Vtim___024root___eval_phase__act(Vtim___024root* vlSelf) {
    (void)vlSelf;  // Prevent unused variable warning
    Vtim__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vtim___024root___eval_phase__act\n"); );
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Init
    VlTriggerVec<3> __VpreTriggered;
    CData/*0:0*/ __VactExecute;
    // Body
    Vtim___024root___eval_triggers__act(vlSelf);
    Vtim___024root___timing_commit(vlSelf);
    __VactExecute = vlSelfRef.__VactTriggered.any();
    if (__VactExecute) {
        __VpreTriggered.andNot(vlSelfRef.__VactTriggered, vlSelfRef.__VnbaTriggered);
        vlSelfRef.__VnbaTriggered.thisOr(vlSelfRef.__VactTriggered);
        Vtim___024root___timing_resume(vlSelf);
        Vtim___024root___eval_act(vlSelf);
    }
    return (__VactExecute);
}

bool Vtim___024root___eval_phase__nba(Vtim___024root* vlSelf) {
    (void)vlSelf;  // Prevent unused variable warning
    Vtim__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vtim___024root___eval_phase__nba\n"); );
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Init
    CData/*0:0*/ __VnbaExecute;
    // Body
    __VnbaExecute = vlSelfRef.__VnbaTriggered.any();
    if (__VnbaExecute) {
        Vtim___024root___eval_nba(vlSelf);
        vlSelfRef.__VnbaTriggered.clear();
    }
    return (__VnbaExecute);
}

#ifdef VL_DEBUG
VL_ATTR_COLD void Vtim___024root___dump_triggers__nba(Vtim___024root* vlSelf);
#endif  // VL_DEBUG
#ifdef VL_DEBUG
VL_ATTR_COLD void Vtim___024root___dump_triggers__act(Vtim___024root* vlSelf);
#endif  // VL_DEBUG

void Vtim___024root___eval(Vtim___024root* vlSelf) {
    (void)vlSelf;  // Prevent unused variable warning
    Vtim__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vtim___024root___eval\n"); );
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Init
    IData/*31:0*/ __VnbaIterCount;
    CData/*0:0*/ __VnbaContinue;
    // Body
    __VnbaIterCount = 0U;
    __VnbaContinue = 1U;
    while (__VnbaContinue) {
        if (VL_UNLIKELY((0x64U < __VnbaIterCount))) {
#ifdef VL_DEBUG
            Vtim___024root___dump_triggers__nba(vlSelf);
#endif
            VL_FATAL_MT("s3/tim.sv", 1, "", "NBA region did not converge.");
        }
        __VnbaIterCount = ((IData)(1U) + __VnbaIterCount);
        __VnbaContinue = 0U;
        vlSelfRef.__VactIterCount = 0U;
        vlSelfRef.__VactContinue = 1U;
        while (vlSelfRef.__VactContinue) {
            if (VL_UNLIKELY((0x64U < vlSelfRef.__VactIterCount))) {
#ifdef VL_DEBUG
                Vtim___024root___dump_triggers__act(vlSelf);
#endif
                VL_FATAL_MT("s3/tim.sv", 1, "", "Active region did not converge.");
            }
            vlSelfRef.__VactIterCount = ((IData)(1U) 
                                         + vlSelfRef.__VactIterCount);
            vlSelfRef.__VactContinue = 0U;
            if (Vtim___024root___eval_phase__act(vlSelf)) {
                vlSelfRef.__VactContinue = 1U;
            }
        }
        if (Vtim___024root___eval_phase__nba(vlSelf)) {
            __VnbaContinue = 1U;
        }
    }
}

#ifdef VL_DEBUG
void Vtim___024root___eval_debug_assertions(Vtim___024root* vlSelf) {
    (void)vlSelf;  // Prevent unused variable warning
    Vtim__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vtim___024root___eval_debug_assertions\n"); );
    auto& vlSelfRef = std::ref(*vlSelf).get();
}
#endif  // VL_DEBUG
