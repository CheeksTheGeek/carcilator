// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design implementation internals
// See Vwide.h for the primary calling header

#include "Vwide__pch.h"
#include "Vwide___024root.h"

void Vwide___024root___eval_act(Vwide___024root* vlSelf) {
    (void)vlSelf;  // Prevent unused variable warning
    Vwide__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwide___024root___eval_act\n"); );
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

void Vwide___024root___nba_sequent__TOP__0(Vwide___024root* vlSelf);

void Vwide___024root___eval_nba(Vwide___024root* vlSelf) {
    (void)vlSelf;  // Prevent unused variable warning
    Vwide__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwide___024root___eval_nba\n"); );
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    if ((1ULL & vlSelfRef.__VnbaTriggered.word(0U))) {
        Vwide___024root___nba_sequent__TOP__0(vlSelf);
    }
}

VL_INLINE_OPT void Vwide___024root___nba_sequent__TOP__0(Vwide___024root* vlSelf) {
    (void)vlSelf;  // Prevent unused variable warning
    Vwide__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwide___024root___nba_sequent__TOP__0\n"); );
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Init
    VlWide<4>/*127:0*/ __Vfunc_wide__DOT__mix__0__Vfuncout;
    VL_ZERO_W(128, __Vfunc_wide__DOT__mix__0__Vfuncout);
    VlWide<4>/*127:0*/ __Vfunc_wide__DOT__mix__0__x;
    VL_ZERO_W(128, __Vfunc_wide__DOT__mix__0__x);
    VlWide<4>/*127:0*/ __Vfunc_wide__DOT__mix__0__y;
    VL_ZERO_W(128, __Vfunc_wide__DOT__mix__0__y);
    VlWide<7>/*223:0*/ __Vtemp_2;
    VlWide<7>/*223:0*/ __Vtemp_6;
    VlWide<7>/*223:0*/ __Vtemp_7;
    VlWide<4>/*127:0*/ __Vtemp_9;
    VlWide<4>/*127:0*/ __Vtemp_10;
    // Body
    __Vtemp_2[0U] = 3U;
    __Vtemp_2[1U] = 0U;
    __Vtemp_2[2U] = 0U;
    __Vtemp_2[3U] = 0U;
    __Vtemp_2[4U] = 0U;
    __Vtemp_2[5U] = 0U;
    __Vtemp_2[6U] = 0U;
    __Vtemp_6[0U] = vlSelfRef.a[0U];
    __Vtemp_6[1U] = vlSelfRef.a[1U];
    __Vtemp_6[2U] = ((vlSelfRef.wide__DOT__r[0U] << 8U) 
                     | (0xffU & vlSelfRef.a[2U]));
    __Vtemp_6[3U] = ((vlSelfRef.wide__DOT__r[0U] >> 0x18U) 
                     | (vlSelfRef.wide__DOT__r[1U] 
                        << 8U));
    __Vtemp_6[4U] = ((vlSelfRef.wide__DOT__r[1U] >> 0x18U) 
                     | (vlSelfRef.wide__DOT__r[2U] 
                        << 8U));
    __Vtemp_6[5U] = ((vlSelfRef.wide__DOT__r[2U] >> 0x18U) 
                     | (vlSelfRef.wide__DOT__r[3U] 
                        << 8U));
    __Vtemp_6[6U] = (vlSelfRef.wide__DOT__r[3U] >> 0x18U);
    VL_MUL_W(7, __Vtemp_7, __Vtemp_2, __Vtemp_6);
    vlSelfRef.m[0U] = __Vtemp_7[0U];
    vlSelfRef.m[1U] = __Vtemp_7[1U];
    vlSelfRef.m[2U] = __Vtemp_7[2U];
    vlSelfRef.m[3U] = __Vtemp_7[3U];
    vlSelfRef.m[4U] = __Vtemp_7[4U];
    vlSelfRef.m[5U] = __Vtemp_7[5U];
    vlSelfRef.m[6U] = (0xffU & __Vtemp_7[6U]);
    __Vfunc_wide__DOT__mix__0__y[0U] = vlSelfRef.b[0U];
    __Vfunc_wide__DOT__mix__0__y[1U] = vlSelfRef.b[1U];
    __Vfunc_wide__DOT__mix__0__y[2U] = vlSelfRef.b[2U];
    __Vfunc_wide__DOT__mix__0__y[3U] = vlSelfRef.b[3U];
    __Vfunc_wide__DOT__mix__0__x[0U] = vlSelfRef.a[0U];
    __Vfunc_wide__DOT__mix__0__x[1U] = vlSelfRef.a[1U];
    __Vfunc_wide__DOT__mix__0__x[2U] = vlSelfRef.a[2U];
    __Vfunc_wide__DOT__mix__0__x[3U] = vlSelfRef.a[3U];
    __Vtemp_9[0U] = (__Vfunc_wide__DOT__mix__0__x[0U] 
                     ^ (IData)((((QData)((IData)(__Vfunc_wide__DOT__mix__0__y[3U])) 
                                 << 0x20U) | (QData)((IData)(
                                                             __Vfunc_wide__DOT__mix__0__y[2U])))));
    __Vtemp_9[1U] = (__Vfunc_wide__DOT__mix__0__x[1U] 
                     ^ (IData)(((((QData)((IData)(__Vfunc_wide__DOT__mix__0__y[3U])) 
                                  << 0x20U) | (QData)((IData)(
                                                              __Vfunc_wide__DOT__mix__0__y[2U]))) 
                                >> 0x20U)));
    __Vtemp_9[2U] = (__Vfunc_wide__DOT__mix__0__x[2U] 
                     ^ (IData)((((QData)((IData)(__Vfunc_wide__DOT__mix__0__y[1U])) 
                                 << 0x20U) | (QData)((IData)(
                                                             __Vfunc_wide__DOT__mix__0__y[0U])))));
    __Vtemp_9[3U] = (__Vfunc_wide__DOT__mix__0__x[3U] 
                     ^ (IData)(((((QData)((IData)(__Vfunc_wide__DOT__mix__0__y[1U])) 
                                  << 0x20U) | (QData)((IData)(
                                                              __Vfunc_wide__DOT__mix__0__y[0U]))) 
                                >> 0x20U)));
    VL_SHIFTR_WWI(128,128,32, __Vtemp_10, __Vfunc_wide__DOT__mix__0__x, 3U);
    VL_ADD_W(4, __Vfunc_wide__DOT__mix__0__Vfuncout, __Vtemp_9, __Vtemp_10);
    vlSelfRef.wide__DOT__r[0U] = __Vfunc_wide__DOT__mix__0__Vfuncout[0U];
    vlSelfRef.wide__DOT__r[1U] = __Vfunc_wide__DOT__mix__0__Vfuncout[1U];
    vlSelfRef.wide__DOT__r[2U] = __Vfunc_wide__DOT__mix__0__Vfuncout[2U];
    vlSelfRef.wide__DOT__r[3U] = __Vfunc_wide__DOT__mix__0__Vfuncout[3U];
    vlSelfRef.s[0U] = vlSelfRef.wide__DOT__r[0U];
    vlSelfRef.s[1U] = vlSelfRef.wide__DOT__r[1U];
    vlSelfRef.s[2U] = vlSelfRef.wide__DOT__r[2U];
    vlSelfRef.s[3U] = vlSelfRef.wide__DOT__r[3U];
}

void Vwide___024root___eval_triggers__act(Vwide___024root* vlSelf);

bool Vwide___024root___eval_phase__act(Vwide___024root* vlSelf) {
    (void)vlSelf;  // Prevent unused variable warning
    Vwide__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwide___024root___eval_phase__act\n"); );
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Init
    VlTriggerVec<1> __VpreTriggered;
    CData/*0:0*/ __VactExecute;
    // Body
    Vwide___024root___eval_triggers__act(vlSelf);
    __VactExecute = vlSelfRef.__VactTriggered.any();
    if (__VactExecute) {
        __VpreTriggered.andNot(vlSelfRef.__VactTriggered, vlSelfRef.__VnbaTriggered);
        vlSelfRef.__VnbaTriggered.thisOr(vlSelfRef.__VactTriggered);
        Vwide___024root___eval_act(vlSelf);
    }
    return (__VactExecute);
}

bool Vwide___024root___eval_phase__nba(Vwide___024root* vlSelf) {
    (void)vlSelf;  // Prevent unused variable warning
    Vwide__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwide___024root___eval_phase__nba\n"); );
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Init
    CData/*0:0*/ __VnbaExecute;
    // Body
    __VnbaExecute = vlSelfRef.__VnbaTriggered.any();
    if (__VnbaExecute) {
        Vwide___024root___eval_nba(vlSelf);
        vlSelfRef.__VnbaTriggered.clear();
    }
    return (__VnbaExecute);
}

#ifdef VL_DEBUG
VL_ATTR_COLD void Vwide___024root___dump_triggers__nba(Vwide___024root* vlSelf);
#endif  // VL_DEBUG
#ifdef VL_DEBUG
VL_ATTR_COLD void Vwide___024root___dump_triggers__act(Vwide___024root* vlSelf);
#endif  // VL_DEBUG

void Vwide___024root___eval(Vwide___024root* vlSelf) {
    (void)vlSelf;  // Prevent unused variable warning
    Vwide__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwide___024root___eval\n"); );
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
            Vwide___024root___dump_triggers__nba(vlSelf);
#endif
            VL_FATAL_MT("s2/wide.sv", 1, "", "NBA region did not converge.");
        }
        __VnbaIterCount = ((IData)(1U) + __VnbaIterCount);
        __VnbaContinue = 0U;
        vlSelfRef.__VactIterCount = 0U;
        vlSelfRef.__VactContinue = 1U;
        while (vlSelfRef.__VactContinue) {
            if (VL_UNLIKELY((0x64U < vlSelfRef.__VactIterCount))) {
#ifdef VL_DEBUG
                Vwide___024root___dump_triggers__act(vlSelf);
#endif
                VL_FATAL_MT("s2/wide.sv", 1, "", "Active region did not converge.");
            }
            vlSelfRef.__VactIterCount = ((IData)(1U) 
                                         + vlSelfRef.__VactIterCount);
            vlSelfRef.__VactContinue = 0U;
            if (Vwide___024root___eval_phase__act(vlSelf)) {
                vlSelfRef.__VactContinue = 1U;
            }
        }
        if (Vwide___024root___eval_phase__nba(vlSelf)) {
            __VnbaContinue = 1U;
        }
    }
}

#ifdef VL_DEBUG
void Vwide___024root___eval_debug_assertions(Vwide___024root* vlSelf) {
    (void)vlSelf;  // Prevent unused variable warning
    Vwide__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vwide___024root___eval_debug_assertions\n"); );
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    if (VL_UNLIKELY((vlSelfRef.clk & 0xfeU))) {
        Verilated::overWidthError("clk");}
}
#endif  // VL_DEBUG
