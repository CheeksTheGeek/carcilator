// Verilated -*- C++ -*-
// DESCRIPTION: Verilator output: Design implementation internals
// See Vparams.h for the primary calling header

#include "Vparams__pch.h"

void Vparams___024root___eval_sample(Vparams___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vparams___024root___eval_sample\n"); );
    Vparams__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

#ifdef VL_DEBUG
VL_ATTR_COLD void Vparams___024root___dump_triggers__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &triggers, const ::std::string &tag);
#endif  // VL_DEBUG
bool Vparams___024root___trigger_anySet__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &in);

bool Vparams___024root___eval_ico(Vparams___024root* vlSelf, ::CData/*0:0*/ firstIteration) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vparams___024root___eval_ico\n"); );
    Vparams__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Locals
    ::CData/*0:0*/ __VicoExecute;
    // Body
    vlSelfRef.__VicoTriggered[1U] = ((0xfffffffffffffffeULL 
                                      & vlSelfRef.__VicoTriggered[1U]) 
                                     | (::IData)((::IData)(firstIteration)));
    {
        // Inlined CFunc: _eval_triggers_vec__ico
        vlSelfRef.__VicoTriggered[0U] = (::QData)((::IData)(
                                                            ((::IData)(vlSelfRef.__VprimaryPorts.a) 
                                                             != (::IData)(vlSelfRef.__Vtrigprevexpr___TOP__a__0))));
        vlSelfRef.__Vtrigprevexpr___TOP__a__0 = vlSelfRef.__VprimaryPorts.a;
        if (VL_UNLIKELY(((1U & (~ (::IData)(vlSelfRef.__VicoDidInit)))))) {
            vlSelfRef.__VicoDidInit = 1U;
            vlSelfRef.__VicoTriggered[0U] = (1ULL | vlSelfRef.__VicoTriggered[0U]);
        }
    }
#ifdef VL_DEBUG
    if (VL_UNLIKELY(vlSymsp->_vm_contextp__->debug())) {
        Vparams___024root___dump_triggers__ico(vlSelfRef.__VicoTriggered, "ico"s);
    }
#endif
    __VicoExecute = Vparams___024root___trigger_anySet__ico(vlSelfRef.__VicoTriggered);
    if (__VicoExecute) {
        {
            // Inlined CFunc: _eval_body__ico
            if ((((1ULL & vlSelfRef.__VicoTriggered[0U])) != 0ULL)) {
                {
                    // Inlined CFunc: _ico_comb__TOP__0
                    vlSelfRef.__VprimaryPorts.y = vlSelfRef.__VprimaryPorts.a;
                }
            }
        }
    }
    return (__VicoExecute);
}

bool Vparams___024root___eval_act(Vparams___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vparams___024root___eval_act\n"); );
    Vparams__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    return (0U);
}

bool Vparams___024root___eval_inact(Vparams___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vparams___024root___eval_inact\n"); );
    Vparams__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    return (0U);
}

bool Vparams___024root___eval_nba(Vparams___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vparams___024root___eval_nba\n"); );
    Vparams__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    return (0U);
}

bool Vparams___024root___eval_obs(Vparams___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vparams___024root___eval_obs\n"); );
    Vparams__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    return (0U);
}

bool Vparams___024root___eval_react(Vparams___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vparams___024root___eval_react\n"); );
    Vparams__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    return (0U);
}

void Vparams___024root___eval_postponed(Vparams___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vparams___024root___eval_postponed\n"); );
    Vparams__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
}

bool Vparams___024root___trigger_anySet__ico(const ::VlUnpacked<::QData/*63:0*/, 2> &in) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vparams___024root___trigger_anySet__ico\n"); );
    // Locals
    ::IData/*31:0*/ n;
    // Body
    n = 0U;
    do {
        if (in[n]) {
            return (1U);
        }
        n = ((::IData)(1U) + n);
    } while ((2U > n));
    return (0U);
}

#ifdef VL_DEBUG
void Vparams___024root___eval_debug_assertions(Vparams___024root* vlSelf) {
    VL_DEBUG_IF(VL_DBG_MSGF("+    Vparams___024root___eval_debug_assertions\n"); );
    Vparams__Syms* const __restrict vlSymsp VL_ATTR_UNUSED = vlSelf->vlSymsp;
    auto& vlSelfRef = std::ref(*vlSelf).get();
    // Body
    if (VL_UNLIKELY(((vlSelfRef.__VprimaryPorts.a & 0xf0U)))) {
        Verilated::overWidthError("a");
    }
}
#endif  // VL_DEBUG
